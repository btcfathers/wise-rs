//! Durable offline queue and transport-neutral sync envelope primitives.
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest,Sha256};
use std::{io::{Read,Write},net::{TcpListener,TcpStream,SocketAddr},time::Duration};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: i64 = 1;
pub const PUSH_MAX_DOCUMENTS: usize = 50;
pub const PUSH_MAX_BYTES: usize = 32 * 1024;
pub const PULL_MAX_ROWS: usize = 100;
pub const PULL_MAX_BYTES: usize = 48 * 1024;
pub const MIN_SUPPORTED_PROTOCOL_VERSION: i64 = PROTOCOL_VERSION - 1;

#[cfg(test)]
#[path = "sync_item4supp_tests.rs"]
mod item4supp_tests;

#[cfg(test)]
#[path = "noon_audit_tests.rs"]
mod noon_audit_tests;

#[cfg(test)]
#[path = "supplier_sync_tests.rs"]
mod supplier_sync_tests;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Envelope {
    pub protocol_version: i64,
    pub device_id: String,
    pub token: String,
    pub documents: Vec<QueuedDocument>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct QueuedDocument {
    pub global_id: String,
    pub printed_number: String,
    pub device_id: String,
    pub document_type: String,
    pub payload: serde_json::Value,
    pub document_time: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SyncStatus {
    pub pending: i64,
    pub conflicts: i64,
    pub rejected_documents: Vec<RejectedDocument>,
    pub last_success_at: Option<i64>,
    pub stock_snapshot_at: Option<i64>,
    pub role: String,
    pub payment_conflicts: Vec<SyncConflict>,
    pub supplier_balances: Vec<SupplierSyncBalance>,
    pub refunds: Vec<SyncRefund>,
    pub server: Option<crate::sync_server::ServerStatus>,
}

/// Rejected envelopes remain in the outbox with their original printable identity.
#[derive(Clone, Debug, Serialize)]
pub struct RejectedDocument {
    pub global_id: String,
    pub printed_number: String,
    pub document_type: String,
    pub document_time: i64,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NegativeStock { pub product_code: String, pub product_name: String, pub warehouse_code: String, pub warehouse_name: String, pub quantity_milli: i64, #[serde(default)] pub value: Option<i64> }

pub fn migrate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON;
    CREATE TABLE IF NOT EXISTS sync_outbox(global_id TEXT PRIMARY KEY,device_id TEXT NOT NULL,printed_number TEXT NOT NULL UNIQUE,document_type TEXT NOT NULL,payload_json TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN('pending','sent','acked','failed','conflict')),attempts INTEGER NOT NULL DEFAULT 0,last_error TEXT,created_at INTEGER NOT NULL,document_time INTEGER NOT NULL,warehouse_confirmation TEXT NOT NULL DEFAULT 'not_required' CHECK(warehouse_confirmation IN('not_required','awaiting','confirmed')));
    CREATE INDEX IF NOT EXISTS sync_outbox_pending_idx ON sync_outbox(status,created_at);
    CREATE TABLE IF NOT EXISTS sync_processed(global_id TEXT PRIMARY KEY,device_id TEXT NOT NULL,received_at INTEGER NOT NULL,result_json TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS sync_devices(device_id TEXT PRIMARY KEY,token_hash TEXT NOT NULL,revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN(0,1)),created_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS sync_pairing(code_hash TEXT PRIMARY KEY,expires_at INTEGER NOT NULL,used INTEGER NOT NULL DEFAULT 0 CHECK(used IN(0,1)));
    CREATE TABLE IF NOT EXISTS sync_state(key TEXT PRIMARY KEY,value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS sync_cost_adjustments(global_id TEXT NOT NULL,line_index INTEGER NOT NULL,cost_value INTEGER NOT NULL CHECK(cost_value>=0),PRIMARY KEY(global_id,line_index));
    CREATE TABLE IF NOT EXISTS sync_negative_stock(product_code TEXT NOT NULL,warehouse_code TEXT NOT NULL,quantity_milli INTEGER NOT NULL,product_name TEXT NOT NULL,warehouse_name TEXT NOT NULL,PRIMARY KEY(product_code,warehouse_code));
    CREATE TABLE IF NOT EXISTS sync_local_documents(local_type TEXT NOT NULL,local_id INTEGER NOT NULL,global_id TEXT NOT NULL UNIQUE,PRIMARY KEY(local_type,local_id));
    CREATE TABLE IF NOT EXISTS sync_cancellations(cancel_global_id TEXT PRIMARY KEY,original_global_id TEXT NOT NULL,document_type TEXT NOT NULL,document_time INTEGER NOT NULL,applied INTEGER NOT NULL DEFAULT 0 CHECK(applied IN(0,1)),UNIQUE(original_global_id,document_type));
    INSERT OR IGNORE INTO sync_state(key,value) SELECT 'device_id',upper(substr(hex(randomblob(4)),1,8));")?;
    migrate_item5(db)
}

pub(crate) fn next_identity(tx:&Connection,_time:i64)->rusqlite::Result<(String,String,String)> {
    let device:String=tx.query_row("SELECT value FROM sync_state WHERE key='device_id'",[],|r|r.get(0))?;
    let seq:i64=tx.query_row("SELECT CAST(COALESCE((SELECT value FROM sync_state WHERE key='local_sequence'),'0') AS INTEGER)+1",[],|r|r.get(0))?;
    tx.execute("INSERT INTO sync_state(key,value) VALUES('local_sequence',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[seq.to_string()])?;
    let random:String=tx.query_row("SELECT lower(hex(randomblob(16)))",[],|r|r.get(0))?;
    let printed=format!("BH-{device}-{seq:08}");
    Ok((format!("{device}:{seq}:{random}"),printed,device))
}

pub fn create_sale_and_enqueue(db:&Connection,customer_id:i64,tier:&str,time:i64,discount:i64,paid:i64,lines:Vec<crate::sales::SaleInputLine>)->rusqlite::Result<i64>{
    let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let id=crate::sales::create_sale_tx(&tx,customer_id,tier,time,discount,paid,lines)?;
    let (global,printed,device)=next_identity(&tx,time)?;
    let mut payload=sale_payload(&tx,id)?;
    let home:Option<String>=tx.query_row("SELECT value FROM sync_state WHERE key='home_warehouse_code'",[],|r|r.get(0)).optional()?;
    if let Some(code)=&home{payload["home_warehouse_code"]=serde_json::json!(code);}
    let awaiting=home.as_ref().is_some_and(|code|payload["lines"].as_array().is_some_and(|lines|lines.iter().any(|line|line["warehouse_code"].as_str()!=Some(code))));
    enqueue_tx(&tx,&QueuedDocument{global_id:global.clone(),printed_number:printed.clone(),device_id:device,document_type:"sale".into(),payload:payload.clone(),document_time:time},awaiting)?;
    crate::sales::save_invoice_snapshot(&tx,id,&global,&printed,&payload)?;
    tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('sale',?1,?2)",rusqlite::params![id, global])?;
    tx.commit()?;Ok(id)
}

pub fn create_purchase_and_enqueue(db:&Connection,supplier_id:i64,time:i64,basis:&str,freight:i64,discount:i64,paid:i64,lines:Vec<crate::purchasing::PurchaseInputLine>)->rusqlite::Result<i64>{
    let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let id=crate::purchasing::create_purchase_tx(&tx,supplier_id,time,basis,freight,discount,paid,lines)?;
    let (global,printed,device)=next_identity(&tx,time)?;
    let payload=purchase_payload(&tx,id)?;
    enqueue_tx(&tx,&QueuedDocument{global_id:global.clone(),printed_number:printed,device_id:device,document_type:"purchase".into(),payload,document_time:time},false)?;
    tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('purchase',?1,?2)",rusqlite::params![id, global])?;
    tx.commit()?;Ok(id)
}

pub fn create_customer_payment_and_enqueue(db:&Connection,sale_id:i64,time:i64,amount:i64)->rusqlite::Result<i64>{let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let(g,printed,device)=next_identity(&tx,time)?;let id=crate::ledgers::create_customer_payment_tx(&tx,&g,sale_id,time,amount)?;let (code,name):(String,String)=tx.query_row("SELECT c.code,c.name FROM sales s JOIN customers c ON c.id=s.customer_id WHERE s.id=?1",[sale_id],|r|Ok((r.get(0)?,r.get(1)?)))?;let original:Option<String>=tx.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='sale' AND local_id=?1",[sale_id],|r|r.get(0)).optional()?;let payload=serde_json::json!({"customer_code":code,"customer_name":name,"sale_global_id":original,"amount":amount,"payment_time":time});enqueue_tx(&tx,&QueuedDocument{global_id:g.clone(),printed_number:printed,device_id:device,document_type:"customer_payment".into(),payload,document_time:time},false)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('customer_payment',?1,?2)",params![id,g])?;tx.commit()?;Ok(id)}
pub fn create_supplier_payment_and_enqueue(db:&Connection,purchase_id:i64,time:i64,amount:i64)->rusqlite::Result<i64>{let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let(g,printed,device)=next_identity(&tx,time)?;let id=crate::ledgers::create_supplier_payment_tx(&tx,&g,purchase_id,time,amount)?;let (code,name):(String,String)=tx.query_row("SELECT s.code,s.name FROM purchases p JOIN suppliers s ON s.id=p.supplier_id WHERE p.id=?1",[purchase_id],|r|Ok((r.get(0)?,r.get(1)?)))?;let original:Option<String>=tx.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='purchase' AND local_id=?1",[purchase_id],|r|r.get(0)).optional()?;let payload=serde_json::json!({"supplier_code":code,"supplier_name":name,"purchase_global_id":original,"amount":amount,"payment_time":time});enqueue_tx(&tx,&QueuedDocument{global_id:g.clone(),printed_number:printed,device_id:device,document_type:"supplier_payment".into(),payload,document_time:time},false)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('supplier_payment',?1,?2)",params![id,g])?;tx.commit()?;Ok(id)}
pub fn create_expense_and_enqueue(db:&Connection,input:crate::ledgers::ExpenseInput)->rusqlite::Result<i64>{let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let(g,printed,device)=next_identity(&tx,input.expense_time)?;let id=crate::ledgers::create_expense_tx(&tx,&g,&input)?;let payload=serde_json::json!({"expense_type":input.expense_type,"expense_time":input.expense_time,"amount":input.amount,"memo":input.memo});enqueue_tx(&tx,&QueuedDocument{global_id:g.clone(),printed_number:printed,device_id:device,document_type:"expense".into(),payload,document_time:input.expense_time},false)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('expense',?1,?2)",params![id,g])?;tx.commit()?;Ok(id)}


pub fn cancel_customer_payment_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"customer_payment",id,time,None).map(|_|())}
pub fn cancel_supplier_payment_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"supplier_payment",id,time,None).map(|_|())}
pub fn cancel_expense_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"expense",id,time,None).map(|_|())}

pub fn create_transfer_and_enqueue(db:&Connection,time:i64,freight:i64,lines:Vec<crate::transfers::TransferLine>)->rusqlite::Result<i64>{let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let (global,printed,device)=next_identity(&tx,time)?;let id=crate::transfers::create_transfer_tx(&tx,&global,time,freight,lines.clone())?;let payload=serde_json::json!({"freight":freight,"lines":lines.iter().map(|l|{let product:String=tx.query_row("SELECT code FROM products WHERE id=?1",[l.product_id],|r|r.get(0))?;let source:String=tx.query_row("SELECT code FROM warehouses WHERE id=?1",[l.source_warehouse_id],|r|r.get(0))?;let receive:String=tx.query_row("SELECT code FROM warehouses WHERE id=?1",[l.receiving_warehouse_id],|r|r.get(0))?;Ok::<_,rusqlite::Error>(serde_json::json!({"product_code":product,"source_warehouse_code":source,"receiving_warehouse_code":receive,"quantity_milli":l.quantity_milli}))}).collect::<rusqlite::Result<Vec<_>>>()?});enqueue_tx(&tx,&QueuedDocument{global_id:global.clone(),printed_number:printed,device_id:device,document_type:"transfer".into(),payload,document_time:time},true)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('transfer',?1,?2)",rusqlite::params![id, global])?;tx.commit()?;Ok(id)}
pub fn create_return_and_enqueue(db:&Connection,time:i64,customer:Option<i64>,kind:&str,lines:Vec<crate::transfers::ReturnLine>)->rusqlite::Result<i64>{let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let(global,printed,device)=next_identity(&tx,time)?;let id=crate::transfers::create_return_tx(&tx,&global,time,customer,kind,lines.clone())?;let customer_code=if let Some(c)=customer{Some(tx.query_row("SELECT code FROM customers WHERE id=?1",[c],|r|r.get::<_,String>(0))?)}else{None};let payload=serde_json::json!({"kind":kind,"customer_code":customer_code,"lines":lines.iter().map(|l|{let product:String=tx.query_row("SELECT code FROM products WHERE id=?1",[l.product_id],|r|r.get(0))?;let warehouse:String=tx.query_row("SELECT code FROM warehouses WHERE id=?1",[l.warehouse_id],|r|r.get(0))?;let (sale_global,sale_line_index)=if let Some(line_id)=l.original_sale_line_id{let (sale_id,index):(i64,i64)=tx.query_row("SELECT sale_id,(SELECT COUNT(*) FROM sale_lines x WHERE x.sale_id=sl.sale_id AND x.id<sl.id) FROM sale_lines sl WHERE sl.id=?1",[line_id],|r|Ok((r.get(0)?,r.get(1)?)))?;let g:String=tx.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='sale' AND local_id=?1",[sale_id],|r|r.get(0))?;(serde_json::json!(g),serde_json::json!(index))}else{(serde_json::Value::Null,serde_json::Value::Null)};Ok::<_,rusqlite::Error>(serde_json::json!({"product_code":product,"warehouse_code":warehouse,"quantity_milli":l.quantity_milli,"original_sale_global_id":sale_global,"original_sale_line_index":sale_line_index,"damaged":l.damaged}))}).collect::<rusqlite::Result<Vec<_>>>()?});enqueue_tx(&tx,&QueuedDocument{global_id:global.clone(),printed_number:printed,device_id:device,document_type:"return".into(),payload,document_time:time},false)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('return',?1,?2)",rusqlite::params![id, global])?;tx.commit()?;Ok(id)}

pub fn confirm_transfer_receipt_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;let global:String=tx.query_row("SELECT global_id FROM transfers WHERE id=?1",[id],|r|r.get(0))?;crate::transfers::confirm_receipt_tx(&tx,id,time)?;let(g,p,d)=next_identity(&tx,time)?;enqueue_tx(&tx,&QueuedDocument{global_id:g.clone(),printed_number:p,device_id:d,document_type:"transfer_receipt".into(),payload:serde_json::json!({"transfer_global_id":global}),document_time:time},false)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('transfer_receipt',?1,?2)",rusqlite::params![id,g])?;tx.commit()}
pub fn cancel_transfer_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"transfer",id,time,None).map(|_|())}

fn enqueue_tx(tx:&Connection,doc:&QueuedDocument,awaiting:bool)->rusqlite::Result<()>{let payload=serde_json::to_string(&doc.payload).map_err(|_|rusqlite::Error::InvalidQuery)?;tx.execute("INSERT INTO sync_outbox(global_id,device_id,printed_number,document_type,payload_json,created_at,document_time,warehouse_confirmation) VALUES(?1,?2,?3,?4,?5,unixepoch(),?6,?7)",params![doc.global_id,doc.device_id,doc.printed_number,doc.document_type,payload,doc.document_time,if awaiting{"awaiting"}else{"not_required"}])?;record_delta(tx,&doc.global_id)?;Ok(())}

fn sale_payload(db:&Connection,id:i64)->rusqlite::Result<serde_json::Value>{
 let head:(String,String,String,i64,i64,i64,i64,i64)=db.query_row("SELECT c.code,c.name,s.tier,s.subtotal,s.discount,s.total,s.paid,s.document_time FROM sales s JOIN customers c ON c.id=s.customer_id WHERE s.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
 let mut st=db.prepare("SELECT p.code,p.name,w.code,w.name,l.unit_name,l.quantity_milli,l.base_quantity,l.unit_price,l.line_total,l.cost_value,(SELECT name FROM product_units WHERE product_id=l.product_id AND is_base=1) FROM sale_lines l JOIN products p ON p.id=l.product_id JOIN warehouses w ON w.id=l.warehouse_id WHERE l.sale_id=?1 ORDER BY l.id")?;
 let rows=st.query_map([id],|r|Ok(serde_json::json!({"product_code":r.get::<_,String>(0)?,"product_name":r.get::<_,String>(1)?,"warehouse_code":r.get::<_,String>(2)?,"warehouse_name":r.get::<_,String>(3)?,"unit_name":r.get::<_,String>(4)?,"quantity_milli":r.get::<_,i64>(5)?,"base_quantity":r.get::<_,i64>(6)?,"unit_price":r.get::<_,i64>(7)?,"line_total":r.get::<_,i64>(8)?,"provisional_cost":r.get::<_,i64>(9)?,"price_unit_name":r.get::<_,String>(10)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
 Ok(serde_json::json!({"customer_code":head.0,"customer_name":head.1,"tier":head.2,"subtotal":head.3,"discount":head.4,"total":head.5,"paid":head.6,"document_time":head.7,"lines":rows}))
}
fn purchase_payload(db:&Connection,id:i64)->rusqlite::Result<serde_json::Value>{
 let h:(String,String,String,i64,i64,i64,i64,i64)=db.query_row("SELECT s.code,s.name,p.basis,p.freight,p.discount,p.total,p.paid,p.document_time FROM purchases p JOIN suppliers s ON s.id=p.supplier_id WHERE p.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)))?;
 let mut st=db.prepare("SELECT p.code,p.name,w.code,w.name,l.paid_quantity,l.free_quantity,l.goods_value,l.landed_value FROM purchase_lines l JOIN products p ON p.id=l.product_id JOIN warehouses w ON w.id=l.warehouse_id WHERE l.purchase_id=?1 ORDER BY l.id")?;
 let rows=st.query_map([id],|r|Ok(serde_json::json!({"product_code":r.get::<_,String>(0)?,"product_name":r.get::<_,String>(1)?,"warehouse_code":r.get::<_,String>(2)?,"warehouse_name":r.get::<_,String>(3)?,"paid_quantity":r.get::<_,i64>(4)?,"free_quantity":r.get::<_,i64>(5)?,"goods_value":r.get::<_,i64>(6)?,"landed_value":r.get::<_,i64>(7)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
 Ok(serde_json::json!({"supplier_code":h.0,"supplier_name":h.1,"basis":h.2,"freight":h.3,"discount":h.4,"total":h.5,"paid":h.6,"document_time":h.7,"lines":rows}))
}

pub fn enqueue(db: &Connection, doc: &QueuedDocument, awaiting_confirmation: bool) -> rusqlite::Result<()> {
    let payload=serde_json::to_string(&doc.payload).map_err(|_|rusqlite::Error::InvalidQuery)?;
    db.execute("INSERT INTO sync_outbox(global_id,device_id,printed_number,document_type,payload_json,created_at,document_time,warehouse_confirmation) VALUES(?1,?2,?3,?4,?5,unixepoch(),?6,?7)",params![doc.global_id,doc.device_id,doc.printed_number,doc.document_type,payload,doc.document_time,if awaiting_confirmation{"awaiting"}else{"not_required"}])?;
    Ok(())
}

pub fn pending(db: &Connection) -> rusqlite::Result<Vec<QueuedDocument>> {
    let mut s=db.prepare("SELECT global_id,printed_number,device_id,document_type,payload_json,document_time FROM sync_outbox WHERE status='pending' ORDER BY created_at,printed_number")?;
    let rows=s.query_map([],|r| { let raw:String=r.get(4)?; let payload=serde_json::from_str(&raw).map_err(|_|rusqlite::Error::InvalidQuery)?; Ok(QueuedDocument{global_id:r.get(0)?,printed_number:r.get(1)?,device_id:r.get(2)?,document_type:r.get(3)?,payload,document_time:r.get(5)?}) })?.collect(); rows
}

pub fn mark_attempt_failed(db:&Connection, global_id:&str, error:&str)->rusqlite::Result<()> { db.execute("UPDATE sync_outbox SET attempts=attempts+1,status='pending',last_error=?1 WHERE global_id=?2 AND status IN('pending','sent','failed')",params![error,global_id])?; Ok(()) }
pub fn acknowledge(db:&Connection, global_id:&str)->rusqlite::Result<()> { db.execute("UPDATE sync_outbox SET status='acked',last_error=NULL WHERE global_id=?1",[global_id])?; Ok(()) }
pub fn confirm_warehouse(db:&Connection, global_id:&str)->rusqlite::Result<()> { db.execute("UPDATE sync_outbox SET warehouse_confirmation='confirmed' WHERE global_id=?1 AND warehouse_confirmation='awaiting'",[global_id])?; Ok(()) }

pub fn validate_version(version:i64)->Result<(),String>{if version>PROTOCOL_VERSION{Err("Máy chủ hoặc máy khách cần cập nhật để đồng bộ phiếu.".into())}else if version<MIN_SUPPORTED_PROTOCOL_VERSION{Err("Phiên bản giao thức đồng bộ này đã quá cũ; hãy cập nhật ứng dụng.".into())}else{Ok(())}}

pub fn status(db:&Connection,role:&str)->rusqlite::Result<SyncStatus> {
    let pending = db.query_row("SELECT COUNT(*) FROM sync_outbox WHERE status IN('pending','sent','failed')", [], |r| r.get(0))?;
    let get = |key:&str| db.query_row("SELECT value FROM sync_state WHERE key=?1", [key], |r| r.get::<_,String>(0)).optional().map(|x| x.and_then(|v| v.parse().ok()));
    let mut stmt = db.prepare("SELECT o.global_id,o.printed_number,o.document_type,o.document_time,COALESCE(o.last_error,'Máy chủ từ chối phiếu.') FROM sync_outbox o WHERE o.status='conflict' AND NOT EXISTS(SELECT 1 FROM sync_conflicts c WHERE c.global_id=o.global_id) ORDER BY o.created_at,o.printed_number")?;
    let rejected_documents = stmt.query_map([], |r| Ok(RejectedDocument { global_id:r.get(0)?, printed_number:r.get(1)?, document_type:r.get(2)?, document_time:r.get(3)?, reason:r.get(4)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let has_suppliers:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='suppliers')",[],|r|r.get(0))?;
    let suppliers=if has_suppliers {crate::purchasing::suppliers(db)?} else {Vec::new()};
    let supplier_balances=suppliers.into_iter().map(|s|Ok(SupplierSyncBalance {
        refund:crate::ledgers::supplier_refund_receivable(db,s.id)?,code:s.code,name:s.name,payable:s.payable,
    })).collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(SyncStatus { pending, rejected_documents, payment_conflicts:list_sync_conflicts(db)?, supplier_balances, refunds:if has_suppliers {list_sync_refunds(db)?} else {Vec::new()},
        conflicts:db.query_row("SELECT COUNT(*) FROM (SELECT global_id FROM sync_conflicts WHERE status='pending' UNION SELECT global_id FROM sync_outbox WHERE status='conflict')", [], |r| r.get(0))?,
        last_success_at:get("last_success_at")?, stock_snapshot_at:get("stock_snapshot_at")?, role:role.into(), server:None })
}

pub fn negative_stock(db:&Connection)->rusqlite::Result<Vec<NegativeStock>>{let mut s=db.prepare("SELECT p.code,p.name,w.code,w.name,b.quantity,b.value FROM stock_balances b JOIN products p ON p.id=b.product_id JOIN warehouses w ON w.id=b.warehouse_id WHERE b.quantity<0 ORDER BY p.code,w.code")?;let rows=s.query_map([],|r|Ok(NegativeStock{product_code:r.get(0)?,product_name:r.get(1)?,warehouse_code:r.get(2)?,warehouse_name:r.get(3)?,quantity_milli:r.get(4)?,value:Some(r.get(5)?)}))?.collect();rows}

pub fn accept_idempotency(db:&Connection,doc:&QueuedDocument,received_at:i64)->rusqlite::Result<bool>{let tx=crate::write_intent::scope(db)?;let exists=check_content(&tx,doc)?;if !exists{tx.execute("INSERT INTO sync_processed(global_id,device_id,received_at,result_json,content_hash) VALUES(?1,?2,?3,'{}',?4)",params![doc.global_id,doc.device_id,received_at,content_hash(doc)])?;}tx.commit()?;Ok(exists)}

#[derive(Serialize,Deserialize,Clone,Debug)] pub struct PushRequest { pub protocol_version:i64,pub device_id:String,pub token:String,#[serde(default)] pub user_name:String,#[serde(default)] pub user_role:String,pub documents:Vec<QueuedDocument> }
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct SupplierSyncBalance {pub code:String,pub name:String,pub payable:i64,pub refund:i64}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct SyncRefund {pub global_id:String,pub kind:String,pub party_code:String,pub amount:i64,pub status:String,pub paid_at:Option<i64>}
fn list_sync_refunds(db:&Connection)->rusqlite::Result<Vec<SyncRefund>> {
    if state_value(db,"device_token")?.is_some() {
        return db.prepare("SELECT payload_json FROM sync_supplier_refunds ORDER BY global_id")?.query_map([],|r| {
            let raw:String=r.get(0)?;serde_json::from_str(&raw).map_err(|_|rusqlite::Error::InvalidQuery)
        })?.collect();
    }
    db.prepare("SELECT r.global_id,r.kind,c.party_code,r.amount,r.status,r.paid_at FROM sync_refunds r JOIN sync_conflicts c USING(global_id) WHERE r.kind='supplier_payment' ORDER BY r.global_id")?.query_map([],|r|Ok(SyncRefund{global_id:r.get(0)?,kind:r.get(1)?,party_code:r.get(2)?,amount:r.get(3)?,status:r.get(4)?,paid_at:r.get(5)?}))?.collect()
}

#[derive(Serialize,Deserialize,Clone,Debug)] pub struct Ack { pub global_id:String,pub accepted:bool,pub already_present:bool,pub reason:Option<String>,pub warehouse_confirmation:Option<String>,#[serde(default)] pub conflict:bool,#[serde(default)] pub conflict_detail:Option<SyncConflict> }
#[derive(Serialize,Deserialize,Clone,Debug)] pub struct PushResponse { pub protocol_version:i64,pub acks:Vec<Ack> }
#[derive(Serialize,Deserialize,Clone,Debug)] pub struct PairRequest { pub code:String,pub device_id:String,pub user_name:String,pub user_role:String }
#[derive(Serialize,Deserialize,Clone,Debug)] pub struct PairResponse { pub device_id:String,pub token:String }
#[derive(Serialize,Deserialize,Clone,Debug)] pub struct PullResponse { pub snapshot_at:i64,pub stock:Vec<StockSnapshot>,pub negative_stock:Vec<NegativeStock>,pub confirmations:Vec<(String,String)> }
#[derive(Serialize,Deserialize,Clone,Debug)] pub struct StockSnapshot { pub product_code:String,pub warehouse_code:String,pub quantity_milli:i64,pub value:i64 }
fn hash(s:&str)->String { Sha256::digest(s.as_bytes()).iter().map(|b|format!("{b:02x}")).collect() }
pub fn create_pairing_code(db:&Connection,now:i64)->rusqlite::Result<String>{let code:String=db.query_row("SELECT lower(hex(randomblob(16)))",[],|r|r.get(0))?;db.execute("INSERT INTO sync_pairing(code_hash,expires_at,used) VALUES(?1,?2,0)",params![hash(&code),now+600])?;Ok(code)}
pub fn pair_device(db:&Connection,code:&str,device_id:&str,user_name:&str,user_role:&str,now:i64)->rusqlite::Result<String>{migrate(db)?;if user_name.trim().is_empty() || !matches!(user_role,"director"|"accountant"){return Err(vi("Người dùng ghép nối không hợp lệ."))}let tx=crate::write_intent::scope(db)?;let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_pairing WHERE code_hash=?1 AND used=0 AND expires_at>=?2)",params![hash(code),now],|r|r.get(0))?;if !valid{return Err(rusqlite::Error::InvalidParameterName("Mã ghép nối không hợp lệ, đã hết hạn hoặc đã sử dụng.".into()))}let token:String=tx.query_row("SELECT lower(hex(randomblob(32)))",[],|r|r.get(0))?;tx.execute("UPDATE sync_pairing SET used=1 WHERE code_hash=?1",[hash(code)])?;tx.execute("INSERT INTO sync_devices(device_id,token_hash,revoked,created_at,user_name,user_role) VALUES(?1,?2,0,?3,?4,?5) ON CONFLICT(device_id) DO UPDATE SET token_hash=excluded.token_hash,revoked=0,created_at=excluded.created_at,user_name=excluded.user_name,user_role=excluded.user_role",params![device_id,hash(&token),now,user_name,user_role])?;tx.commit()?;Ok(token)}
pub fn revoke_device(db:&Connection,id:&str)->rusqlite::Result<()>{db.execute("UPDATE sync_devices SET revoked=1 WHERE device_id=?1",[id])?;Ok(())}
fn authorized(db:&Connection,id:&str,token:&str)->rusqlite::Result<bool>{db.query_row("SELECT EXISTS(SELECT 1 FROM sync_devices WHERE device_id=?1 AND token_hash=?2 AND revoked=0)",params![id,hash(token)],|r|r.get(0))}
pub fn apply_push(db:&Connection,request:&PushRequest,now:i64)->rusqlite::Result<PushResponse>{
    migrate(db)?;crate::ledgers::migrate(db)?;
    validate_version(request.protocol_version).map_err(rusqlite::Error::InvalidParameterName)?;
    if request.documents.len()>PUSH_MAX_DOCUMENTS || serde_json::to_vec(request).map_err(|_|rusqlite::Error::InvalidQuery)?.len()>PUSH_MAX_BYTES {return Err(vi("Lô đồng bộ vượt giới hạn số phiếu hoặc số byte; chưa áp dụng phiếu nào."))}
    bound_actor(db,&request.device_id,&request.token,&request.user_name,&request.user_role)?;
    let role:String=db.query_row("SELECT user_role FROM sync_devices WHERE device_id=?1",[&request.device_id],|r|r.get(0))?;
    let mut acks=Vec::new();
    for doc in &request.documents {
        let result=if doc.device_id!=request.device_id {Err(vi("Mã thiết bị trên phiếu không khớp thiết bị đã ghép nối."))}
            else if !allowed(&role,doc){Err(vi("Vai trò đã ghép nối không có quyền đồng bộ loại phiếu này."))}
            else{apply_document(db,doc,now)};
        let ack=match result {
            Ok((dupe,conf))=>{
                let conflict_detail=list_sync_conflicts(db)?.into_iter().find(|c|c.global_id==doc.global_id);
                let conflict=conflict_detail.is_some();
                let reason=if conflict{Some("Đã nhận và lưu xung đột thanh toán; chờ Giám đốc xử lý, chưa ghi sổ.".into())}else if doc.document_type.ends_with("_cancel") || doc.document_type.ends_with("_replace") {
                    let status:Option<String>=db.query_row("SELECT json_extract(result_json,'$.status') FROM sync_processed WHERE global_id=?1",[&doc.global_id],|r|r.get(0)).optional()?.flatten();
                    status.map(|s|match s.as_str(){"deferred"=>"Đã nhận phiếu sửa/hủy; chờ phiếu gốc đến.".into(),"already_cancelled"=>"Phiếu gốc đã hủy; không thêm bút toán đảo.".into(),_=>"Đã áp dụng phiếu sửa/hủy.".into()})
                }else{None};
                Ack{global_id:doc.global_id.clone(),accepted:true,already_present:dupe,reason,warehouse_confirmation:conf,conflict,conflict_detail}
            },
            Err(e)=>Ack{global_id:doc.global_id.clone(),accepted:false,already_present:false,reason:Some(error_vi(&e)),warehouse_confirmation:None,
                conflict:matches!(&e, rusqlite::Error::InvalidParameterName(message) if message.starts_with("Kỳ ") && message.contains("đã khóa")),conflict_detail:None},
        };acks.push(ack);
    }
    recompute_cost_adjustments(db)?;Ok(PushResponse{protocol_version:PROTOCOL_VERSION,acks})
}
fn error_vi(e:&rusqlite::Error)->String{match e{rusqlite::Error::InvalidParameterName(s)=>s.clone(),_=>format!("Không thể áp dụng phiếu đồng bộ: {e}")}}
fn apply_deferred_cancellation(tx:&Connection,original_global:&str)->rusqlite::Result<()> {
    let rows=tx.prepare("SELECT cancel_global_id,document_type,document_time,payload_json FROM sync_cancellations WHERE original_global_id=?1 AND applied=0 ORDER BY document_time,cancel_global_id")?.query_map([original_global],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for(cancel_global,kind,time,payload)in rows {
        crate::governance::guard_document_time_tx(tx,time)?;
        let previous:i64=tx.query_row("SELECT app_user_id FROM current_user WHERE user_id=1",[],|r|r.get(0))?;
        let (device,name,role):(String,String,String)=tx.query_row("SELECT d.device_id,d.user_name,d.user_role FROM sync_processed p JOIN sync_devices d ON d.device_id=p.device_id WHERE p.global_id=?1",[&cancel_global],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if role!="director" {return Err(vi("Chỉ Giám đốc được đồng bộ phiếu sửa/hủy."))}
        let machine=format!("sync:{device}:{role}");
        tx.execute("INSERT OR IGNORE INTO app_users(name,role,machine_id,created_at) VALUES(?1,?2,?3,unixepoch())",params![name,role,machine])?;
        tx.execute("UPDATE current_user SET app_user_id=(SELECT id FROM app_users WHERE name=?1 AND machine_id=?2) WHERE user_id=1",params![name,machine])?;
        if matches!(kind.as_str(),"sale_cancel"|"purchase_cancel"|"sale_replace"|"purchase_replace") {
            let d:QueuedDocument=serde_json::from_str(&payload).map_err(|_|rusqlite::Error::InvalidQuery)?;
            apply_business(tx,&d)?;
            if kind.ends_with("_replace"){apply_deferred_cancellation(tx,&cancel_global)?;}
        }else{
            let local_type=match kind.as_str(){"customer_payment_cancel"=>"customer_payment","supplier_payment_cancel"=>"supplier_payment","expense_cancel"=>"expense",_=>return Err(vi("Loại phiếu hủy chưa được hỗ trợ."))};
            let local_id:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type=?1 AND global_id=?2",params![local_type,original_global],|r|r.get(0))?;
            match kind.as_str(){"customer_payment_cancel"=>crate::ledgers::cancel_customer_payment_tx(tx,local_id,time)?,"supplier_payment_cancel"=>crate::ledgers::cancel_supplier_payment_tx(tx,local_id,time)?,_=>crate::ledgers::cancel_expense_tx(tx,local_id,time)?}
        }
        tx.execute("UPDATE current_user SET app_user_id=?1 WHERE user_id=1",[previous])?;
        tx.execute("UPDATE sync_cancellations SET applied=1 WHERE cancel_global_id=?1",[&cancel_global])?;
        tx.execute("UPDATE sync_processed SET result_json=json_set(result_json,'$.status','applied') WHERE global_id=?1",[&cancel_global])?;
    }Ok(())
}
fn apply_document(db:&Connection,d:&QueuedDocument,now:i64)->rusqlite::Result<(bool,Option<String>)>{
    crate::transfers::migrate(db)?;crate::ledgers::migrate(db)?;crate::governance::migrate(db)?;crate::stocktake::migrate(db)?;
    let tx=crate::write_intent::scope(db)?;
    if check_content(&tx,d)? {
        let raw:String=tx.query_row("SELECT result_json FROM sync_processed WHERE global_id=?1",[&d.global_id],|r|r.get(0))?;
        let conf=serde_json::from_str::<serde_json::Value>(&raw).ok().and_then(|v|v["warehouse_confirmation"].as_str().map(str::to_owned));
        return Ok((true,conf))
    }
    let previous_actor:i64=tx.query_row("SELECT app_user_id FROM current_user WHERE user_id=1",[],|r|r.get(0))?;
    let bound:Option<(String,String)>=tx.query_row("SELECT user_name,user_role FROM sync_devices WHERE device_id=?1",[&d.device_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((name,role))=bound {
        tx.execute("INSERT INTO app_users(name,role,machine_id,created_at) VALUES(?1,?2,?3,unixepoch()) ON CONFLICT(name,machine_id) DO NOTHING",params![name,role,format!("sync:{}:{role}",d.device_id)])?;
        tx.execute("UPDATE current_user SET app_user_id=(SELECT id FROM app_users WHERE name=?1 AND machine_id=?2) WHERE user_id=1",params![name,format!("sync:{}:{role}",d.device_id)])?;
    }
    let (duplicate,confirmation)=apply_business(&tx,d)?;
    let deferred:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_cancellations WHERE cancel_global_id=?1 AND applied=0)",[&d.global_id],|r|r.get(0))?;
    let result=serde_json::json!({"warehouse_confirmation":confirmation,"status":if duplicate{"already_cancelled"}else if deferred{"deferred"}else{"applied"}}).to_string();
    tx.execute("INSERT INTO sync_processed(global_id,device_id,received_at,result_json,content_hash) VALUES(?1,?2,?3,?4,?5)",params![d.global_id,d.device_id,now,result,content_hash(d)])?;
    let conflict:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_conflicts WHERE global_id=?1 AND status='pending')",[&d.global_id],|r|r.get(0))?;
    if !conflict {apply_deferred_cancellation(&tx,&d.global_id)?;}
    tx.execute("UPDATE current_user SET app_user_id=?1 WHERE user_id=1",[previous_actor])?;
    // Persist in the same transaction as receipt: a crash or replay error must
    // prevent every client from publishing these balances as a complete snapshot.
    tx.execute("INSERT INTO sync_state VALUES('replay_required','1') ON CONFLICT(key) DO UPDATE SET value='1'",[])?;
    tx.commit()?;Ok((duplicate,confirmation))
}
fn apply_business(tx:&Connection,d:&QueuedDocument)->rusqlite::Result<(bool,Option<String>)>{crate::governance::guard_document_time_tx(tx,d.document_time)?;if d.document_type.ends_with("_cancel")||d.document_type.ends_with("_replace"){crate::governance::require_director_tx(tx)?;}let p=&d.payload;let lines=p["lines"].as_array().cloned().unwrap_or_default();let mut confirmation=None;
 let mut duplicate_equivalent=false;let code_id=|table:&str,code:&str|->rusqlite::Result<i64>{let sql=match table{"warehouses"=>"SELECT id FROM warehouses WHERE code=?1 AND retired=0","products"=>"SELECT id FROM products WHERE code=?1 AND retired=0","customers"=>"SELECT id FROM customers WHERE code=?1",_=>"SELECT id FROM suppliers WHERE code=?1"};tx.query_row(sql,[code],|r|r.get(0)).optional()?.ok_or_else(||rusqlite::Error::InvalidParameterName(format!("Không tìm thấy mã {code} trên máy chủ.")))};
 match d.document_type.as_str(){"sale"=>{let customer=code_id("customers",p["customer_code"].as_str().unwrap_or(""))?;let mut input=Vec::new();for l in lines{let product=code_id("products",l["product_code"].as_str().unwrap_or(""))?;let warehouse=code_id("warehouses",l["warehouse_code"].as_str().unwrap_or(""))?;let unit:String=tx.query_row("SELECT name FROM product_units WHERE product_id=?1 AND name=?2",params![product,l["unit_name"].as_str().unwrap_or("")],|r|r.get(0)).optional()?.ok_or_else(||rusqlite::Error::InvalidParameterName("Không tìm thấy đơn vị của mặt hàng trên máy chủ.".into()))?;let unit_id:i64=tx.query_row("SELECT id FROM product_units WHERE product_id=?1 AND name=?2",params![product,unit],|r|r.get(0))?;input.push(crate::sales::SaleInputLine{product_id:product,warehouse_id:warehouse,unit_id,quantity_milli:l["quantity_milli"].as_i64().unwrap_or(0),unit_price:l["unit_price"].as_i64().unwrap_or(0)});if d.payload["home_warehouse_code"].as_str().is_some_and(|home|home!=l["warehouse_code"].as_str().unwrap_or("")){confirmation=Some("awaiting".into())}}
 let id=crate::sales::create_sale_tx_with_global_id(&tx,customer,p["tier"].as_str().unwrap_or("retail"),d.document_time,p["discount"].as_i64().unwrap_or(0),p["paid"].as_i64().unwrap_or(0),input,Some(&d.global_id))?;crate::sales::save_invoice_snapshot(tx,id,&d.global_id,&d.printed_number,p)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('sale',?1,?2)",params![id,d.global_id])?;let mut st=tx.prepare("SELECT id FROM sale_lines WHERE sale_id=?1 ORDER BY id")?;let ids=st.query_map([id],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;drop(st);for(i,line_id)in ids.iter().enumerate(){tx.execute("INSERT INTO sync_cost_adjustments(global_id,line_index,cost_value) SELECT ?1,?2,cost_value FROM sale_lines WHERE id=?3",params![d.global_id,i as i64,line_id])?;}}
 "purchase"=>{let supplier=code_id("suppliers",p["supplier_code"].as_str().unwrap_or(""))?;let mut input=Vec::new();for l in lines{input.push(crate::purchasing::PurchaseInputLine{product_id:code_id("products",l["product_code"].as_str().unwrap_or(""))?,warehouse_id:code_id("warehouses",l["warehouse_code"].as_str().unwrap_or(""))?,paid_quantity:l["paid_quantity"].as_i64().unwrap_or(0),free_quantity:l["free_quantity"].as_i64().unwrap_or(0),goods_value:l["goods_value"].as_i64().unwrap_or(0),value_weight:l["goods_value"].as_i64().unwrap_or(0)})}let id=crate::purchasing::create_purchase_tx_with_global_id(&tx,supplier,d.document_time,p["basis"].as_str().unwrap_or("value"),p["freight"].as_i64().unwrap_or(0),p["discount"].as_i64().unwrap_or(0),p["paid"].as_i64().unwrap_or(0),input,Some(&d.global_id))?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('purchase',?1,?2)",params![id,d.global_id])?;}
 "transfer"=>{let mut input=Vec::new();for l in lines{input.push(crate::transfers::TransferLine{product_id:code_id("products",l["product_code"].as_str().unwrap_or(""))?,source_warehouse_id:code_id("warehouses",l["source_warehouse_code"].as_str().unwrap_or(""))?,receiving_warehouse_id:code_id("warehouses",l["receiving_warehouse_code"].as_str().unwrap_or(""))?,quantity_milli:l["quantity_milli"].as_i64().unwrap_or(0)});}let id=crate::transfers::create_transfer_tx(&tx,&d.global_id,d.document_time,p["freight"].as_i64().unwrap_or(0),input)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('transfer',?1,?2)",params![id,d.global_id])?;confirmation=Some("awaiting".into());}
 "transfer_receipt"=>{let transfer_global=p["transfer_global_id"].as_str().ok_or_else(||rusqlite::Error::InvalidParameterName("Phiếu nhận thiếu mã phiếu chuyển.".into()))?;let id:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type='transfer' AND global_id=?1",[transfer_global],|r|r.get(0))?;crate::transfers::confirm_receipt_tx(&tx,id,d.document_time)?;tx.execute("UPDATE sync_processed SET result_json=json_set(result_json,'$.warehouse_confirmation','confirmed') WHERE global_id=?1",[transfer_global])?;confirmation=Some("confirmed".into());}
 "transfer_cancel"=>{let transfer_global=p["transfer_global_id"].as_str().ok_or_else(||rusqlite::Error::InvalidParameterName("Phiếu hủy thiếu mã phiếu chuyển.".into()))?;let id:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type='transfer' AND global_id=?1",[transfer_global],|r|r.get(0))?;crate::transfers::cancel_transfer_tx(&tx,id,d.document_time)?;tx.execute("UPDATE sync_processed SET result_json=json_remove(result_json,'$.warehouse_confirmation') WHERE global_id=?1",[transfer_global])?;}
 "return"=>{let customer=if let Some(code)=p["customer_code"].as_str(){Some(code_id("customers",code)?)}else{None};let kind=p["kind"].as_str().unwrap_or("customer");let mut input=Vec::new();for l in lines{let original=if let Some(global)=l["original_sale_global_id"].as_str(){let sale_id:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type='sale' AND global_id=?1",[global],|r|r.get(0))?;let idx=l["original_sale_line_index"].as_i64().unwrap_or(-1);let line_id:i64=tx.query_row("SELECT id FROM sale_lines WHERE sale_id=?1 ORDER BY id LIMIT 1 OFFSET ?2",params![sale_id,idx],|r|r.get(0))?;Some(line_id)}else{None};input.push(crate::transfers::ReturnLine{product_id:code_id("products",l["product_code"].as_str().unwrap_or(""))?,warehouse_id:code_id("warehouses",l["warehouse_code"].as_str().unwrap_or(""))?,quantity_milli:l["quantity_milli"].as_i64().unwrap_or(0),original_sale_line_id:original,damaged:l["damaged"].as_bool().unwrap_or(false)});}let id=crate::transfers::create_return_tx(&tx,&d.global_id,d.document_time,customer,kind,input)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('return',?1,?2)",params![id,d.global_id])?;}
 "customer_payment"=>{let sale_global=p["sale_global_id"].as_str().ok_or_else(||rusqlite::Error::InvalidParameterName("Phiếu thu thiếu phiếu bán gốc.".into()))?;let sale:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type='sale' AND global_id=?1",[sale_global],|r|r.get(0))?;if payment_conflict(tx,d,sale,true)? {return Ok((false,None))}let id=crate::ledgers::create_customer_payment_tx(&tx,&d.global_id,sale,d.document_time,p["amount"].as_i64().unwrap_or(0))?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('customer_payment',?1,?2)",params![id,d.global_id])?;}
 "supplier_payment"=>{let purchase_global=p["purchase_global_id"].as_str().ok_or_else(||rusqlite::Error::InvalidParameterName("Phiếu trả thiếu phiếu nhập gốc.".into()))?;let purchase:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type='purchase' AND global_id=?1",[purchase_global],|r|r.get(0))?;if payment_conflict(tx,d,purchase,false)? {return Ok((false,None))}let id=crate::ledgers::create_supplier_payment_tx(&tx,&d.global_id,purchase,d.document_time,p["amount"].as_i64().unwrap_or(0))?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('supplier_payment',?1,?2)",params![id,d.global_id])?;}
 "expense"=>{let e=crate::ledgers::ExpenseInput{expense_type:p["expense_type"].as_str().unwrap_or("").into(),expense_time:p["expense_time"].as_i64().unwrap_or(d.document_time),amount:p["amount"].as_i64().unwrap_or(0),memo:p["memo"].as_str().unwrap_or("").into()};let id=crate::ledgers::create_expense_tx(&tx,&d.global_id,&e)?;tx.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES('expense',?1,?2)",params![id,d.global_id])?;}
 "customer_payment_cancel"|"supplier_payment_cancel"|"expense_cancel"=>{let original=p["original_global_id"].as_str().ok_or_else(||rusqlite::Error::InvalidParameterName("Phiếu hủy thiếu mã phiếu gốc.".into()))?;let already:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_cancellations WHERE original_global_id=?1 AND document_type=?2)",params![original,d.document_type],|r|r.get(0))?;if already{duplicate_equivalent=true;}else{let local_type=match d.document_type.as_str(){"customer_payment_cancel"=>"customer_payment","supplier_payment_cancel"=>"supplier_payment",_=>"expense"};let local_id:Option<i64>=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type=?1 AND global_id=?2",params![local_type,original],|r|r.get(0)).optional()?;let applied=if let Some(id)=local_id{match d.document_type.as_str(){"customer_payment_cancel"=>crate::ledgers::cancel_customer_payment_tx(&tx,id,d.document_time)?,"supplier_payment_cancel"=>crate::ledgers::cancel_supplier_payment_tx(&tx,id,d.document_time)?,_=>crate::ledgers::cancel_expense_tx(&tx,id,d.document_time)?};1}else{0};tx.execute("INSERT INTO sync_cancellations(cancel_global_id,original_global_id,document_type,document_time,applied) VALUES(?1,?2,?3,?4,?5)",params![d.global_id,original,d.document_type,d.document_time,applied])?;}}

 "sale_cancel"|"purchase_cancel"|"sale_replace"|"purchase_replace"=>{
    let original=p["original_global_id"].as_str().ok_or_else(||vi("Phiếu sửa/hủy thiếu mã phiếu gốc."))?;
    let local_type=if d.document_type.starts_with("sale_"){ "sale" }else{ "purchase" };
    let local:Option<i64>=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type=?1 AND global_id=?2",params![local_type,original],|r|r.get(0)).optional()?;
    let mut applied=0;
    if let Some(id)=local {
        let status:String=tx.query_row(if local_type=="sale"{"SELECT status FROM sales WHERE id=?1"}else{"SELECT status FROM purchases WHERE id=?1"},[id],|r|r.get(0))?;
        if status=="cancelled" {
            if d.document_type.ends_with("_replace"){return Err(vi("Phiếu gốc đã hủy; không thể thay thế lần nữa."))}
            duplicate_equivalent=true;
        }else{
            if local_type=="sale" {crate::sales::cancel_sale_tx(tx,id,d.document_time)?}else{crate::purchasing::cancel_purchase_tx(tx,id,d.document_time)?}
            if d.document_type.ends_with("_replace") {
                let mut replacement=d.clone();replacement.document_type=local_type.into();replacement.payload=p["new_document"].clone();
                apply_business(tx,&replacement)?;
            }
        }
        applied=1;
    }
    tx.execute("INSERT OR IGNORE INTO sync_cancellations(cancel_global_id,original_global_id,document_type,document_time,applied,payload_json) VALUES(?1,?2,?3,?4,?5,?6)",params![d.global_id,original,d.document_type,d.document_time,applied,serde_json::to_string(d).map_err(|_|rusqlite::Error::InvalidQuery)?])?;
 }
 "stocktake"=>{
    let input=lines.iter().map(|l|Ok(crate::stocktake::StocktakeLine{product_id:code_id("products",l["product_code"].as_str().unwrap_or(""))?,warehouse_id:code_id("warehouses",l["warehouse_code"].as_str().unwrap_or(""))?,quantity_milli:l["quantity_milli"].as_i64().unwrap_or(-1),unit_cost:l["unit_cost"].as_i64().unwrap_or(-1)})).collect::<rusqlite::Result<Vec<_>>>()?;
    crate::stocktake::create_stocktake_tx(tx,p["document_id"].as_str().unwrap_or(""),p["kind"].as_str().unwrap_or(""),d.document_time,p["reason"].as_str().unwrap_or(""),input)?;
 }
 _=>return Err(rusqlite::Error::InvalidParameterName("Loại phiếu đồng bộ chưa được hỗ trợ.".into()))};Ok((duplicate_equivalent,confirmation))}
pub fn pull_snapshot(db:&Connection,now:i64)->rusqlite::Result<PullResponse>{let mut s=db.prepare("SELECT p.code,w.code,b.quantity,b.value FROM stock_balances b JOIN products p ON p.id=b.product_id JOIN warehouses w ON w.id=b.warehouse_id ORDER BY p.code,w.code")?;let stock=s.query_map([],|r|Ok(StockSnapshot{product_code:r.get(0)?,warehouse_code:r.get(1)?,quantity_milli:r.get(2)?,value:r.get(3)?}))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(PullResponse{snapshot_at:now,stock,negative_stock:negative_stock(db)?,confirmations:{let mut c=db.prepare("SELECT global_id,result_json FROM sync_processed")?;let rows=c.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;rows.into_iter().filter_map(|(g,raw)|serde_json::from_str::<serde_json::Value>(&raw).ok().and_then(|v|v["warehouse_confirmation"].as_str().map(|s|(g,s.to_owned())))).collect()}})}

pub fn serve_once(listener:&TcpListener,db:&Connection)->std::io::Result<()> {
    let(mut stream,_)=listener.accept()?;
    // Windows accepted sockets inherit the listener nonblocking mode.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut buf=Vec::new();let mut chunk=[0u8;8192];
    let (header_end,length,path)=loop {
        let n=stream.read(&mut chunk)?;
        if n==0{return http_reply(&mut stream,400,"{\"error\":\"Yêu cầu không đầy đủ.\"}")}
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end)=buf.windows(4).position(|b|b==b"\r\n\r\n") {
            if end>8192{return http_reply(&mut stream,413,"{\"error\":\"Tiêu đề yêu cầu vượt giới hạn.\"}")}
            let Ok(head)=std::str::from_utf8(&buf[..end])else{return http_reply(&mut stream,400,"{\"error\":\"Tiêu đề không hợp lệ.\"}")};
            let path=head.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("").to_string();
            let length=head.lines().find_map(|l|l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v|v.trim().parse::<usize>().ok()));
            let Some(length)=length else{return http_reply(&mut stream,400,"{\"error\":\"Thiếu độ dài yêu cầu.\"}")};
            let limit=if path=="/api/v1/sync/push"{PUSH_MAX_BYTES}else{48*1024};
            if length>limit{return http_reply(&mut stream,413,"{\"error\":\"Yêu cầu vượt giới hạn byte; chưa áp dụng phiếu nào.\"}")}
            break (end+4,length,path)
        }
        if buf.len()>8192{return http_reply(&mut stream,413,"{\"error\":\"Tiêu đề yêu cầu vượt giới hạn.\"}")}
    };
    while buf.len()-header_end<length {
        let remaining=length-(buf.len()-header_end);let capacity=remaining.min(chunk.len());
        let n=stream.read(&mut chunk[..capacity])?;
        if n==0{return http_reply(&mut stream,400,"{\"error\":\"Yêu cầu không đầy đủ.\"}")}
        buf.extend_from_slice(&chunk[..n]);
    }
    let body=&buf[header_end..header_end+length];
    let response=match path.as_str() {
        "/api/v1/sync/push"=>serde_json::from_slice::<PushRequest>(body).map_err(|_|"JSON không hợp lệ.".to_string()).and_then(|r|apply_push(db,&r,unix_now()).map_err(|e|error_vi(&e))).and_then(|r|serde_json::to_string(&r).map_err(|e|e.to_string())),
        "/api/v1/sync/pull"=>serde_json::from_slice::<PullRequest>(body).or_else(|_|serde_json::from_slice::<(String,String)>(body).map(|(device_id,token)|PullRequest{device_id,token,user_name:String::new(),user_role:String::new(),offset:0,snapshot_id:None,ageing_version:None})).map_err(|_|"JSON không hợp lệ.".to_string()).and_then(|r|apply_pull(db,&r,unix_now()).map_err(|e|error_vi(&e))).and_then(|r|serde_json::to_string(&r).map_err(|e|e.to_string())),
        "/api/v1/sync/pair"=>serde_json::from_slice::<PairRequest>(body).map_err(|_|"JSON không hợp lệ.".to_string()).and_then(|r|pair_device(db,&r.code,&r.device_id,&r.user_name,&r.user_role,unix_now()).and_then(|token|serde_json::to_string(&PairResponse{device_id:r.device_id,token}).map_err(|e|vi(&e.to_string()))).map_err(|e|error_vi(&e))),
        _=>return http_reply(&mut stream,404,"{}"),
    };
    match response {Ok(body)=>http_reply(&mut stream,200,&body),Err(e)=>http_reply(&mut stream,400,&serde_json::json!({"error":e}).to_string())}
}
fn http_reply(stream:&mut TcpStream,status:u16,body:&str)->std::io::Result<()>{write!(stream,"HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())}
pub fn unix_now()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d|d.as_secs() as i64).unwrap_or(0)}
pub fn post_json(addr:SocketAddr,path:&str,body:&str)->Result<String,String>{let mut s=TcpStream::connect_timeout(&addr,Duration::from_secs(2)).map_err(|_|"Không kết nối được máy chủ; phiếu vẫn nằm trong hàng chờ.".to_string())?;s.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;s.set_write_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;write!(s,"POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).map_err(|e|e.to_string())?;let mut out=String::new();s.read_to_string(&mut out).map_err(|e|e.to_string())?;out.split_once("\r\n\r\n").map(|(_,b)|b.to_string()).ok_or_else(||"Phản hồi máy chủ không hợp lệ.".into())}

#[cfg(test)] mod task8_sync_tests { use super::*;
fn db(device:&str)->(Connection,i64,i64,i64){let mut d=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();crate::catalog::migrate(&d).unwrap();crate::purchasing::migrate(&d).unwrap();crate::sales::migrate(&d).unwrap();crate::ledgers::migrate(&d).unwrap();migrate(&d).unwrap();d.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'",[device]).unwrap();let w=crate::catalog::save_warehouse(&d,None,"W","Kho giả").unwrap();let p=crate::catalog::save_product(&d,None,"P","Hàng giả","",None,None,Some(w),"cái").unwrap();let u=crate::catalog::units(&d,p).unwrap()[0].id;crate::sales::set_prices(&d,p,100_000,100_000,100_000).unwrap();let s=crate::purchasing::save_supplier(&d,None,"S","NCC giả").unwrap();crate::purchasing::create_purchase(&mut d,s,1,"value",0,0,0,vec![crate::purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:10_000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();(d,w,p,u)}
#[test]fn offline_payment_duplicate_push_is_idempotent(){let(mut server,sw,sp,su)=db("SERVER");let(mut client,cw,cp,cu)=db("CLIENT");let code=create_pairing_code(&server,100).unwrap();let token=pair_device(&server,&code,"CLIENT","Local director","director",101).unwrap();let sale=create_sale_and_enqueue(&mut client,1,"retail",2,0,0,vec![crate::sales::SaleInputLine{product_id:cp,warehouse_id:cw,unit_id:cu,quantity_milli:1_000,unit_price:100_000}]).unwrap();let sale_doc=pending(&client).unwrap();let req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token:token.clone(),documents:sale_doc};assert!(apply_push(&mut server,&req,200).unwrap().acks[0].accepted);create_customer_payment_and_enqueue(&mut client,sale,3,40_000).unwrap();let docs=pending(&client).unwrap();let req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token,documents:docs.clone()};assert!(apply_push(&mut server,&req,201).unwrap().acks[0].accepted);assert!(apply_push(&mut server,&req,202).unwrap().acks[0].already_present);let server_customer=crate::sales::customers(&server).unwrap().into_iter().find(|c|c.code=="WALK-IN").unwrap();assert_eq!(server_customer.receivable,60_000);assert_eq!(server.query_row("SELECT COUNT(*) FROM customer_payments",[],|r|r.get::<_,i64>(0)).unwrap(),1);let _=(sw,sp,su);}
#[test]fn offline_receipt_cancel_syncs_twice_and_reverses_once(){let(mut server,_sw,_sp,_su)=db("SERVER");let(mut client,cw,cp,cu)=db("CLIENT");let code=create_pairing_code(&server,100).unwrap();let token=pair_device(&server,&code,"CLIENT","Local director","director",101).unwrap();let sale=create_sale_and_enqueue(&mut client,1,"retail",2,0,0,vec![crate::sales::SaleInputLine{product_id:cp,warehouse_id:cw,unit_id:cu,quantity_milli:1_000,unit_price:100_000}]).unwrap();let sale_req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token:token.clone(),documents:pending(&client).unwrap()};assert!(apply_push(&mut server,&sale_req,200).unwrap().acks[0].accepted);create_customer_payment_and_enqueue(&mut client,sale,3,40_000).unwrap();let payment_req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token:token.clone(),documents:pending(&client).unwrap()};assert!(apply_push(&mut server,&payment_req,201).unwrap().acks[0].accepted);let payment_id:i64=client.query_row("SELECT id FROM customer_payments",[],|r|r.get(0)).unwrap();cancel_customer_payment_and_enqueue(&mut client,payment_id,4).unwrap();let cancel_docs:Vec<QueuedDocument>=pending(&client).unwrap().into_iter().filter(|d|d.document_type=="customer_payment_cancel").collect();assert_eq!(cancel_docs.len(),1);let cancel_req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token,documents:cancel_docs};let first=apply_push(&mut server,&cancel_req,202).unwrap().acks.remove(0);assert!(first.accepted&&!first.already_present);let second=apply_push(&mut server,&cancel_req,203).unwrap().acks.remove(0);assert!(second.accepted&&second.already_present);let customer=crate::sales::customers(&server).unwrap().into_iter().find(|c|c.code=="WALK-IN").unwrap();assert_eq!(customer.receivable,100_000);assert_eq!(server.query_row("SELECT COUNT(*) FROM customer_payment_entries WHERE kind='reversal'",[],|r|r.get::<_,i64>(0)).unwrap(),1);}
#[test]fn offline_expense_cancel_syncs_twice_and_reverses_once(){let(mut server,_sw,_sp,_su)=db("SERVER");let(mut client,_cw,_cp,_cu)=db("CLIENT");let code=create_pairing_code(&server,100).unwrap();let token=pair_device(&server,&code,"CLIENT","Local director","director",101).unwrap();create_expense_and_enqueue(&mut client,crate::ledgers::ExpenseInput{expense_type:"rent".into(),expense_time:2,amount:30_000,memo:"Kho giả".into()}).unwrap();let expense_req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token:token.clone(),documents:pending(&client).unwrap()};assert!(apply_push(&mut server,&expense_req,200).unwrap().acks[0].accepted);let expense_id:i64=client.query_row("SELECT id FROM expenses",[],|r|r.get(0)).unwrap();cancel_expense_and_enqueue(&mut client,expense_id,3).unwrap();let cancel_docs:Vec<QueuedDocument>=pending(&client).unwrap().into_iter().filter(|d|d.document_type=="expense_cancel").collect();let cancel_req=PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token,documents:cancel_docs};assert!(apply_push(&mut server,&cancel_req,201).unwrap().acks[0].accepted);assert!(apply_push(&mut server,&cancel_req,202).unwrap().acks[0].already_present);assert_eq!(server.query_row("SELECT COUNT(*) FROM expense_entries WHERE kind='reversal'",[],|r|r.get::<_,i64>(0)).unwrap(),1);assert_eq!(server.query_row("SELECT COALESCE(SUM(amount),0) FROM expense_entries",[],|r|r.get::<_,i64>(0)).unwrap(),0);}
}

#[cfg(test)] mod sync_security_tests { use super::*;
 #[test] fn pairing_code_is_single_use_expires_and_revoke_blocks_auth(){let db=Connection::open_in_memory().unwrap();migrate(&db).unwrap();let code=create_pairing_code(&db,100).unwrap();let token=pair_device(&db,&code,"DEVICE","Local director","director",101).unwrap();assert!(authorized(&db,"DEVICE",&token).unwrap());assert!(pair_device(&db,&code,"OTHER","Local director","director",102).is_err());let expired=create_pairing_code(&db,200).unwrap();assert!(pair_device(&db,&expired,"OTHER","Local director","director",801).is_err());revoke_device(&db,"DEVICE").unwrap();assert!(!authorized(&db,"DEVICE",&token).unwrap());assert_eq!(db.query_row("SELECT length(token_hash) FROM sync_devices WHERE device_id='DEVICE'",[],|r|r.get::<_,i64>(0)).unwrap(),64);}
 #[test] fn server_unreachable_leaves_outbox_pending(){let d=QueuedDocument{global_id:"g".into(),printed_number:"BH-A-1".into(),device_id:"A".into(),document_type:"sale".into(),payload:serde_json::json!({}),document_time:1};let db=Connection::open_in_memory().unwrap();migrate(&db).unwrap();enqueue(&db,&d,false).unwrap();let result=post_json("127.0.0.1:1".parse().unwrap(),"/api/v1/sync/push","{}");assert!(result.is_err());assert_eq!(pending(&db).unwrap().len(),1);}
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn queue_is_durable_idempotency_and_protocol_rules(){let db=Connection::open_in_memory().unwrap();migrate(&db).unwrap();let d=QueuedDocument{global_id:"device-a:1:f00d".into(),printed_number:"BH-A-000001".into(),device_id:"device-a".into(),document_type:"sale".into(),payload:serde_json::json!({"customer_code":"WALK-IN"}),document_time:10};enqueue(&db,&d,true).unwrap();assert_eq!(pending(&db).unwrap(),vec![d.clone()]);mark_attempt_failed(&db,&d.global_id,"offline").unwrap();assert_eq!(pending(&db).unwrap().len(),1);let mut server=Connection::open_in_memory().unwrap();migrate(&server).unwrap();assert!(!accept_idempotency(&mut server,&d,11).unwrap());assert!(accept_idempotency(&mut server,&d,12).unwrap());acknowledge(&db,&d.global_id).unwrap();assert!(pending(&db).unwrap().is_empty());assert_eq!(validate_version(1),Ok(()));assert!(validate_version(2).unwrap_err().contains("cập nhật"));assert!(validate_version(-1).is_err());assert_eq!(status(&db,"client").unwrap().pending,0);}
 #[test] fn cross_warehouse_confirmation_and_negative_stock_are_visible(){let(mut db,w,p,u,_)=business_db();let d=QueuedDocument{global_id:"g".into(),printed_number:"BH-A-1".into(),device_id:"A".into(),document_type:"sale".into(),payload:serde_json::json!({}),document_time:1};enqueue(&db,&d,true).unwrap();db.execute("INSERT INTO sync_state(key,value) VALUES('stock_snapshot_at','123') ON CONFLICT(key) DO UPDATE SET value=excluded.value",[]).unwrap();crate::sales::create_sale(&mut db,1,"retail",2,0,0,vec![crate::sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:12_000,unit_price:0}]).unwrap();assert_eq!(negative_stock(&db).unwrap()[0].quantity_milli,-2_000);assert_eq!(status(&db,"client").unwrap().stock_snapshot_at,Some(123));confirm_warehouse(&db,"g").unwrap();let state:String=db.query_row("SELECT warehouse_confirmation FROM sync_outbox",[],|r|r.get(0)).unwrap();assert_eq!(state,"confirmed");}
 fn business_db()->(Connection,i64,i64,i64,i64){let mut d=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();crate::catalog::migrate(&d).unwrap();crate::purchasing::migrate(&d).unwrap();crate::sales::migrate(&d).unwrap();migrate(&d).unwrap();d.execute("UPDATE sync_state SET value='LOCAL' WHERE key='device_id'",[]).unwrap();let w=crate::catalog::save_warehouse(&d,None,"W","Kho giả").unwrap();let p=crate::catalog::save_product(&d,None,"P","Hàng giả","",None,None,Some(w),"cái").unwrap();let u=crate::catalog::units(&d,p).unwrap()[0].id;crate::sales::set_prices(&d,p,100_000,100_000,100_000).unwrap();let s=crate::purchasing::save_supplier(&d,None,"S","Nhà cung cấp giả").unwrap();crate::purchasing::create_purchase(&mut d,s,1,"value",0,0,0,vec![crate::purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:10_000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();(d,w,p,u,s)}
 #[test] fn sale_document_and_outbox_roll_back_together_on_enqueue_failure(){let(mut d,w,p,u,_)=business_db();d.execute_batch("CREATE TRIGGER fail_sync_outbox BEFORE INSERT ON sync_outbox BEGIN SELECT RAISE(ABORT,'fixture enqueue failure'); END;").unwrap();let result=create_sale_and_enqueue(&mut d,1,"retail",2,0,0,vec![crate::sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1_000,unit_price:0}]);assert!(result.is_err());let sales:i64=d.query_row("SELECT COUNT(*) FROM sales",[],|r|r.get(0)).unwrap();let queue:i64=d.query_row("SELECT COUNT(*) FROM sync_outbox",[],|r|r.get(0)).unwrap();assert_eq!((sales,queue),(0,0));}
 #[test] fn purchase_document_and_outbox_roll_back_together_on_enqueue_failure(){let(mut d,w,p,_,s)=business_db();d.execute_batch("CREATE TRIGGER fail_sync_outbox BEFORE INSERT ON sync_outbox BEGIN SELECT RAISE(ABORT,'fixture enqueue failure'); END;").unwrap();let result=create_purchase_and_enqueue(&mut d,s,3,"value",0,0,0,vec![crate::purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:1_000,free_quantity:0,goods_value:100_000,value_weight:100_000}]);assert!(result.is_err());let purchases:i64=d.query_row("SELECT COUNT(*) FROM purchases WHERE document_time=3",[],|r|r.get(0)).unwrap();let queue:i64=d.query_row("SELECT COUNT(*) FROM sync_outbox",[],|r|r.get(0)).unwrap();assert_eq!((purchases,queue),(0,0));}
 #[test] fn enqueued_sale_has_business_snapshots_and_monotonic_never_reused_number(){let(mut d,w,p,u,_)=business_db();let line=||crate::sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1_000,unit_price:0};create_sale_and_enqueue(&mut d,1,"retail",2,0,0,vec![line()]).unwrap();create_sale_and_enqueue(&mut d,1,"retail",3,0,0,vec![line()]).unwrap();let docs=pending(&d).unwrap();assert_eq!(docs[0].printed_number,"BH-LOCAL-00000001");assert_eq!(docs[1].printed_number,"BH-LOCAL-00000002");assert_ne!(docs[0].global_id,docs[1].global_id);assert_eq!(docs[0].payload["customer_code"],"WALK-IN");assert_eq!(docs[0].payload["lines"][0]["product_code"],"P");assert_eq!(docs[0].payload["lines"][0]["warehouse_code"],"W");}
}

// ---- Task 6 completion: server cost replay, client sync_now, server loop ----

/// Replay the whole stock ledger in (document_time, document_id) order and
/// refresh balances plus per-line sale and traceable return cost adjustments, so
/// cost figures do not depend on the order offline documents arrived.
/// Local sale ledger identities are also published to keep their linked return
/// adjustments consistent with profit and stock reports.
/// The append-only ledger itself is never edited.
pub fn recompute_cost_adjustments(db: &Connection) -> rusqlite::Result<()> {
    // Read and publish from one database snapshot; any error rolls everything back.
    let tx = crate::write_intent::scope(db)?;
    let entries = crate::purchasing::read_stock_ledger(&tx)?;
    let replay = crate::cost::replay_ledger(&entries).map_err(|e| rusqlite::Error::InvalidParameterName(format!("Không thể phát lại sổ kho để tính lại giá vốn: {e:?}")))?;
    tx.execute("DELETE FROM stock_balances", [])?;
    for ((wh, pr), b) in &replay.balances {
        tx.execute("INSERT INTO stock_balances(product_id,warehouse_id,quantity,value) VALUES(?1,?2,?3,?4)", params![pr.parse::<i64>().map_err(|_| rusqlite::Error::InvalidQuery)?, wh.parse::<i64>().map_err(|_| rusqlite::Error::InvalidQuery)?, b.quantity, b.value])?;
    }
    let applied: std::collections::HashMap<&str, i64> = replay.applied.iter().map(|a| (a.entry_id.as_str(), a.value_delta)).collect();
    let mut sale_ordinals: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    for entry in &entries {
        let value = applied[entry.entry_id.as_str()];
        let (idx, cost) = match &entry.kind {
            crate::cost::EventKind::Sale { .. } => {
                let idx = sale_ordinals.entry(&entry.document_id).or_default();
                let current = *idx;
                *idx += 1;
                (current, (-value).max(0))
            }
            crate::cost::EventKind::TraceableReturn { .. } => {
                // Count every return row, including untraceable lines, before
                // selecting an adjustment ordinal within this document.
                let id = entry.entry_id.parse::<i64>().map_err(|_| rusqlite::Error::InvalidQuery)?;
                let idx = tx.query_row("SELECT COUNT(*) FROM stock_entries WHERE document_id=?1 AND kind='return' AND id<?2", params![entry.document_id, id], |r| r.get::<_, i64>(0))?;
                (idx, value)
            }
            _ => continue,
        };
        tx.execute("INSERT INTO sync_cost_adjustments(global_id,line_index,cost_value) VALUES(?1,?2,?3) ON CONFLICT(global_id,line_index) DO UPDATE SET cost_value=excluded.cost_value", params![entry.document_id, idx, cost])?;
    }
    apply_stock_adjustments(&tx)?;
    tx.execute("INSERT INTO sync_state VALUES('replay_required','0') ON CONFLICT(key) DO UPDATE SET value='0'",[])?;
    tx.commit()
}

pub fn cost_adjustment(db: &Connection, global_id: &str, line_index: i64) -> rusqlite::Result<Option<i64>> {
    db.query_row("SELECT cost_value FROM sync_cost_adjustments WHERE global_id=?1 AND line_index=?2", params![global_id, line_index], |r| r.get(0)).optional()
}

pub fn store_device_token(db: &Connection, token: &str) -> rusqlite::Result<()> {
    let tx=crate::write_intent::scope(db)?;
    if let Ok(actor)=crate::governance::current_actor(&tx){store_pairing_actor(&tx,&actor.name,&actor.role)?;}
    tx.execute("DELETE FROM sync_state WHERE key IN('ageing_snapshot_id','ageing_snapshot_at','ageing_pull_state')",[])?;
    tx.execute("DELETE FROM sync_ageing_rows",[])?;
    tx.execute("INSERT INTO sync_state(key,value) VALUES('device_token',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [token])?;
    tx.commit()
}
pub fn set_home_warehouse(db: &Connection, code: &str) -> rusqlite::Result<()> {
    db.execute("INSERT INTO sync_state(key,value) VALUES('home_warehouse_code',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [code])?;
    Ok(())
}
pub(crate) fn state_value(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM sync_state WHERE key=?1", [key], |r| r.get(0)).optional()
}

/// Warehouse confirms dispatch on the server; the state travels back on pull.
pub fn confirm_on_server(db: &Connection, global_id: &str) -> rusqlite::Result<()> {
    db.execute("UPDATE sync_processed SET result_json=?1 WHERE global_id=?2", params![serde_json::json!({"warehouse_confirmation":"confirmed"}).to_string(), global_id])?;
    Ok(())
}

/// Client: push pending documents (ack only on server ack), then pull the
/// stock snapshot, freshness stamp, negative-stock list and confirmations.
/// Unacked local documents are never overwritten.
pub fn sync_now(db:&Connection,addr:SocketAddr)->Result<SyncStatus,String> {
    db.execute("INSERT INTO sync_state VALUES('ageing_pull_state','incomplete') ON CONFLICT(key) DO UPDATE SET value=excluded.value",[]).map_err(|e|error_vi(&e))?;
    let device_id=state_value(db,"device_id").map_err(|e|error_vi(&e))?.ok_or("Máy chưa có mã thiết bị đồng bộ.")?;
    let token=state_value(db,"device_token").map_err(|e|error_vi(&e))?.ok_or("Máy chưa ghép nối; hãy ghép nối trước khi đồng bộ.")?;
    let has_actor:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='current_user')",[],|r|r.get(0)).map_err(|e|error_vi(&e))?;
    let actor=if has_actor{Some(crate::governance::current_actor(db).map_err(|e|error_vi(&e))?)}else{None};
    let user_name=state_value(db,"bound_user_name").map_err(|e|error_vi(&e))?.or_else(||actor.as_ref().map(|a|a.name.clone())).ok_or("Thiếu người dùng ghép nối; hãy ghép nối lại.")?;
    let user_role=state_value(db,"bound_user_role").map_err(|e|error_vi(&e))?.or_else(||actor.as_ref().map(|a|a.role.clone())).ok_or("Thiếu quyền ghép nối; hãy ghép nối lại.")?;
    if actor.is_some_and(|a|a.name!=user_name || a.role!=user_role){return Err("Người dùng hiện tại khác người dùng đã ghép nối; hãy ghép nối lại.".into())}
    let req=PushRequest{protocol_version:PROTOCOL_VERSION,device_id:device_id.clone(),token:token.clone(),user_name:user_name.clone(),user_role:user_role.clone(),documents:Vec::new()};
    for batch in pending_batches(db,req).map_err(|e|error_vi(&e))? {send_batch(db,addr,&batch)?;}
    let mut request=PullRequest{device_id,token,user_name,user_role,offset:0,snapshot_id:None,ageing_version:Some(1)};
    let mut rows=Vec::new();
    let mut identity:Option<(String,i64)>=None;
    let snapshot_at=loop {
        let body=serde_json::to_string(&request).map_err(|e|e.to_string())?;
        let reply=post_json(addr,"/api/v1/sync/pull",&body)?;
        let page:PullPage=decode_reply(&reply)?;
        if page.rows.len()>PULL_MAX_ROWS || reply.len()>PULL_MAX_BYTES {return Err("Ảnh chụp vượt giới hạn giao thức.".into())}
        let current=(page.snapshot_id.clone(),page.snapshot_at);
        if identity.as_ref().is_some_and(|id|id!=&current) {return Err("Ảnh chụp thay đổi giữa các trang; hãy đồng bộ lại từ đầu.".into());}
        identity=Some(current);
        rows.extend(page.rows);
        if let Some(offset)=page.next_offset {
            if offset<=request.offset || offset!=rows.len() {return Err("Con trỏ đồng bộ không liên tục.".into())}
            request.offset=offset;request.snapshot_id=Some(page.snapshot_id);
        }else{break page.snapshot_at}
    };
    if rows.iter().filter_map(|r|r.get("ageing_snapshot")).any(|m|m["id"].as_str()!=identity.as_ref().map(|v|v.0.as_str())) {
        return Err("Dấu hoàn tất không thuộc ảnh chụp tuổi nợ đã kéo; hãy đồng bộ lại.".into());
    }
    receive_snapshot(db,&rows,snapshot_at).map_err(|e|error_vi(&e))?;
    status(db,"client").map_err(|e|error_vi(&e))
}

fn decode_reply<T:serde::de::DeserializeOwned>(reply:&str)->Result<T,String> {
    let v:serde_json::Value=serde_json::from_str(reply).map_err(|_|"Phản hồi máy chủ không hợp lệ.".to_string())?;
    if let Some(e)=v["error"].as_str(){return Err(e.into())}
    serde_json::from_value(v).map_err(|_|"Phản hồi máy chủ không hợp lệ.".into())
}
fn send_batch(db:&Connection,addr:SocketAddr,req:&PushRequest)->Result<(),String> {
    let reply=post_json(addr,"/api/v1/sync/push",&serde_json::to_string(req).map_err(|e|e.to_string())?)?;
    let resp:PushResponse=decode_reply(&reply)?;validate_version(resp.protocol_version)?;
    let tx=crate::write_intent::scope(db).map_err(|e|error_vi(&e))?;
    for ack in resp.acks {
        if !req.documents.iter().any(|d|d.global_id==ack.global_id){return Err("Máy chủ trả xác nhận sai phiếu.".into())}
        if ack.accepted || ack.conflict {
            if ack.conflict {
                if let Some(detail)=&ack.conflict_detail {save_conflict(&tx,detail).map_err(|e|error_vi(&e))?;}
                tx.execute("UPDATE sync_outbox SET status='conflict',last_error=?1 WHERE global_id=?2",params![ack.reason,ack.global_id]).map_err(|e|error_vi(&e))?;
            }else{acknowledge(&tx,&ack.global_id).map_err(|e|error_vi(&e))?;}
            if let Some(conf)=ack.warehouse_confirmation {tx.execute("UPDATE sync_outbox SET warehouse_confirmation=?1 WHERE global_id=?2",params![conf,ack.global_id]).map_err(|e|error_vi(&e))?;}
        }else{mark_attempt_failed(&tx,&ack.global_id,ack.reason.as_deref().unwrap_or("Máy chủ từ chối phiếu.")).map_err(|e|error_vi(&e))?;}
    }
    tx.commit().map_err(|e|error_vi(&e))
}

/// Negative-stock list as last pulled from the server (client view).
pub fn pulled_negative_stock(db: &Connection) -> rusqlite::Result<Vec<NegativeStock>> {
    let mut s = db.prepare("SELECT product_code,product_name,warehouse_code,warehouse_name,quantity_milli FROM sync_negative_stock ORDER BY product_code,warehouse_code")?;
    let rows = s.query_map([], |r| Ok(NegativeStock { product_code: r.get(0)?, product_name: r.get(1)?, warehouse_code: r.get(2)?, warehouse_name: r.get(3)?, quantity_milli: r.get(4)?, value:None }))?.collect();
    rows
}

/// Start the sync server loop on a background thread with its own connection.
pub struct RunningServer {
    pub addr: SocketAddr,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl RunningServer {
    pub fn is_running(&self) -> bool { self.worker.as_ref().is_some_and(|w| !w.is_finished()) }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}

/// Owns the listener lifetime; binds only the explicitly configured interface.
pub fn start_server(addr: SocketAddr, db_path: std::path::PathBuf) -> std::io::Result<RunningServer> {
    if addr.ip().is_unspecified() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Hãy chọn địa chỉ Tailscale/LAN cụ thể."));
    }
    let mut db=crate::open_database(db_path).map_err(std::io::Error::other)?;
    let listener = TcpListener::bind(addr)?;
    let bound = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = stop.clone();
    let worker = std::thread::Builder::new().name("wise-sync".into()).spawn(move || {
        while !done.load(std::sync::atomic::Ordering::SeqCst) {
            if serve_once(&listener, &mut db).is_err() { std::thread::sleep(Duration::from_millis(20)); }
        }
    })?;
    Ok(RunningServer { addr:bound, stop, worker:Some(worker) })
}

#[cfg(test)]
mod e2e_tests {
    use super::*;
    fn full_db(device: &str) -> (Connection, i64, i64, i64, i64) {
        let mut d = Connection::open_in_memory().unwrap();
        crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
        crate::catalog::migrate(&d).unwrap(); crate::purchasing::migrate(&d).unwrap(); crate::sales::migrate(&d).unwrap(); migrate(&d).unwrap();
        d.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'", [device]).unwrap();
        let w = crate::catalog::save_warehouse(&d, None, "W", "Kho giả").unwrap();
        let p = crate::catalog::save_product(&d, None, "P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
        let u = crate::catalog::units(&d, p).unwrap()[0].id;
        crate::sales::set_prices(&d, p, 150_000, 150_000, 150_000).unwrap();
        let s = crate::purchasing::save_supplier(&d, None, "S", "Nhà cung cấp giả").unwrap();
        buy(&mut d, s, w, p, 1, 10_000, 1_000_000);
        (d, w, p, u, s)
    }
    fn buy(d: &Connection, s: i64, w: i64, p: i64, time: i64, qty: i64, value: i64) {
        crate::purchasing::create_purchase(d, s, time, "value", 0, 0, 0, vec![crate::purchasing::PurchaseInputLine { product_id: p, warehouse_id: w, paid_quantity: qty, free_quantity: 0, goods_value: value, value_weight: value }]).unwrap();
    }
    fn sell_line(p: i64, w: i64, u: i64, qty: i64) -> crate::sales::SaleInputLine { crate::sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u, quantity_milli: qty, unit_price: 0 } }
    fn paired(server: &Connection, client: &Connection, device: &str) -> String {
        let code = create_pairing_code(server, 100).unwrap();
        let token = pair_device(server, &code, device,"Local director","director",101).unwrap();
        store_device_token(client, &token).unwrap();
        token
    }
    fn serve_n(listener: TcpListener, mut db: Connection, n: usize) -> std::thread::JoinHandle<Connection> {
        std::thread::spawn(move || { for _ in 0..n { serve_once(&listener, &mut db).unwrap(); } db })
    }

    fn rollback_fixture() -> (Connection, i64, i64, i64) {
        let (mut db, w, p, _, supplier) = full_db("ROLLBACK-FIXTURE");
        let w2 = crate::catalog::save_warehouse(&db, None, "W2", "Kho giả hai").unwrap();
        buy(&mut db, supplier, w2, p, 1, 10_000, 2_000_000);
        let sale = QueuedDocument {
            global_id: "fixture-sale".into(), printed_number: "BH-FIXTURE-1".into(),
            device_id: "ROLLBACK-FIXTURE".into(), document_type: "sale".into(),
            document_time: 3,
            payload: serde_json::json!({
                "customer_code": "WALK-IN", "paid": 100_000,
                "lines": [
                    {"product_code":"P", "warehouse_code":"W", "unit_name":"cái", "quantity_milli":2_000, "unit_price":300_000},
                    {"product_code":"P", "warehouse_code":"W2", "unit_name":"cái", "quantity_milli":2_000, "unit_price":300_000}
                ]
            }),
        };
        apply_document(&mut db, &sale, 4).unwrap();
        recompute_cost_adjustments(&db).unwrap();
        assert_eq!(cost_adjustment(&db, "fixture-sale", 0).unwrap(), Some(200_000));
        assert_eq!(cost_adjustment(&db, "fixture-sale", 1).unwrap(), Some(400_000));
        // Late purchases change both replayed costs, leaving real, stale adjustments.
        buy(&mut db, supplier, w, p, 2, 10_000, 2_000_000);
        buy(&mut db, supplier, w2, p, 2, 10_000, 4_000_000);
        assert_eq!(crate::purchasing::balance(&db, p, w).unwrap(), (18_000, 2_700_000));
        assert_eq!(crate::purchasing::balance(&db, p, w2).unwrap(), (18_000, 5_400_000));
        assert_eq!(crate::ledgers::supplier_balance(&db, supplier).unwrap(), 9_000_000);
        assert_eq!(crate::ledgers::customer_balance(&db, 1).unwrap(), 1_100_000);
        assert_eq!(crate::ledgers::profit_for_period(&db, 0, 100).unwrap().profit, 600_000);
        (db, w, p, supplier)
    }

    fn rollback_snapshot(db: &Connection) -> Vec<(&'static str, Vec<u8>)> {
        let mut snapshot = Vec::new();
        for (table, order) in [
            ("stock_balances", "product_id,warehouse_id"),
            ("stock_entries", "id"),
            ("sync_cost_adjustments", "global_id,line_index"),
            ("supplier_entries", "id"), ("customer_entries", "id"),
            ("purchases", "id"), ("purchase_lines", "id"),
            ("sales", "id"), ("sale_lines", "id"),
        ] {
            // SQLite quote() preserves every column's type and exact value;
            // serialize ordered rows to compare the complete snapshots as bytes.
            let columns = db.prepare(&format!("SELECT * FROM {table}")).unwrap()
                .column_names().iter().map(|c| format!("quote({c})")).collect::<Vec<_>>().join(",");
            let mut stmt = db.prepare(&format!("SELECT {columns} FROM {table} ORDER BY {order}")).unwrap();
            let count = stmt.column_count();
            let rows = stmt.query_map([], |row| {
                (0..count).map(|i| row.get::<_, String>(i)).collect::<rusqlite::Result<Vec<_>>>()
            }).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            snapshot.push((table, serde_json::to_vec(&rows).unwrap()));
        }
        let payable: i64 = crate::purchasing::suppliers(db).unwrap().iter().map(|s| s.payable).sum();
        let receivable: i64 = crate::sales::customers(db).unwrap().iter().map(|c| c.receivable).sum();
        snapshot.push(("debt/profit totals", serde_json::to_vec(&(
            payable, receivable, crate::ledgers::profit_for_period(db, 0, 100).unwrap(),
        )).unwrap()));
        snapshot
    }

    fn assert_rollback_snapshot(db: &Connection, before: Vec<(&str, Vec<u8>)>) {
        let after = rollback_snapshot(db);
        assert_eq!(after.len(), before.len());
        for ((table, actual), (expected_table, expected)) in after.into_iter().zip(before) {
            assert_eq!(table, expected_table);
            assert_eq!(actual, expected, "{table} changed after failed recalculation");
        }
    }

    fn fail_second_balance_insert(db: &Connection) {
        db.execute_batch("CREATE TRIGGER fixture_fail_balance BEFORE INSERT ON stock_balances
            WHEN (SELECT COUNT(*) FROM stock_balances)=1
            BEGIN SELECT RAISE(ABORT,'fixture second balance insert'); END;").unwrap();
    }

    #[test]
    fn recompute_rolls_back_all_data_on_later_balance_insert_failure() {
        let (db, _, _, _) = rollback_fixture();
        let before = rollback_snapshot(&db);
        fail_second_balance_insert(&db);
        let error = recompute_cost_adjustments(&db).unwrap_err();
        assert!(error.to_string().contains("fixture second balance insert"), "{error}");
        assert_rollback_snapshot(&db, before);
    }

    #[test]
    fn recompute_rolls_back_all_data_on_later_adjustment_upsert_failure() {
        let (db, _, _, _) = rollback_fixture();
        let before = rollback_snapshot(&db);
        // Abort only after all balances were inserted and the first adjustment
        // really changed from 200,000 to 300,000 within this recalculation.
        db.execute_batch("CREATE TRIGGER fixture_fail_adjustment BEFORE INSERT ON sync_cost_adjustments
            WHEN NEW.global_id='fixture-sale' AND NEW.line_index=1
              AND (SELECT COUNT(*) FROM stock_balances)=2
              AND (SELECT cost_value FROM sync_cost_adjustments WHERE global_id='fixture-sale' AND line_index=0)=300000
            BEGIN SELECT RAISE(ABORT,'fixture second adjustment upsert'); END;").unwrap();
        let error = recompute_cost_adjustments(&db).unwrap_err();
        assert!(error.to_string().contains("fixture second adjustment upsert"), "{error}");
        assert_rollback_snapshot(&db, before);
    }

    #[test]
    fn purchase_rebuild_rolls_back_all_data_on_later_balance_insert_failure() {
        let (mut db, w, p, supplier) = rollback_fixture();
        let before = rollback_snapshot(&db);
        fail_second_balance_insert(&db);
        let error = crate::purchasing::create_purchase(&mut db, supplier, 5, "value", 0, 0, 0,
            vec![crate::purchasing::PurchaseInputLine {
                product_id: p, warehouse_id: w, paid_quantity: 1_000, free_quantity: 0,
                goods_value: 250_000, value_weight: 250_000,
            }]).unwrap_err();
        assert!(error.to_string().contains("fixture second balance insert"), "{error}");
        assert_rollback_snapshot(&db, before);
    }

    #[test]
    fn offline_sale_syncs_to_server_db_and_duplicate_push_is_idempotent() {
        let (server, sw, sp, _su, _ss) = full_db("SERVER");
                let (mut client, cw, cp, cu, _cs) = full_db("CLIENTA");
        paired(&server, &client, "CLIENTA");
        create_sale_and_enqueue(&mut client, 1, "retail", 2, 0, 0, vec![sell_line(cp, cw, cu, 3_000)]).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = serve_n(listener, server, 2);
        let st = sync_now(&mut client, addr).unwrap();
        assert_eq!(st.pending, 0);
        assert!(st.stock_snapshot_at.is_some());
        let mut server = handle.join().unwrap();
        assert_eq!(crate::purchasing::balance(&server, sp, sw).unwrap(), (7_000, 700_000));
        assert_eq!(crate::sales::customers(&server).unwrap()[0].receivable, 450_000);
        // Re-send the same document: no duplicate sale, ledger or receivable.
        let doc = pending(&client).unwrap();
        assert!(doc.is_empty());
        let token = state_value(&client, "device_token").unwrap().unwrap();
        let again: Vec<QueuedDocument> = {
            let mut s = client.prepare("SELECT global_id,printed_number,device_id,document_type,payload_json,document_time FROM sync_outbox").unwrap();
            s.query_map([], |r| Ok(QueuedDocument { global_id: r.get(0)?, printed_number: r.get(1)?, device_id: r.get(2)?, document_type: r.get(3)?, payload: serde_json::from_str(&r.get::<_, String>(4)?).unwrap(), document_time: r.get(5)? })).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let resp = apply_push(&mut server, &PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version: 1, device_id: "CLIENTA".into(), token, documents: again }, 50).unwrap();
        assert!(resp.acks[0].accepted && resp.acks[0].already_present);
        assert_eq!(crate::purchasing::balance(&server, sp, sw).unwrap(), (7_000, 700_000));
        assert_eq!(crate::sales::customers(&server).unwrap()[0].receivable, 450_000);
        assert_eq!(server.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn two_clients_sell_same_product_offline_negative_stock_listed() {
        let (mut server, sw, sp, _su, _ss) = full_db("SERVER");
                let mut docs = Vec::new();
        for device in ["CLIENTA", "CLIENTB"] {
            let (mut client, cw, cp, cu, _cs) = full_db(device);
            paired(&server, &client, device);
            create_sale_and_enqueue(&mut client, 1, "retail", 2, 0, 0, vec![sell_line(cp, cw, cu, 8_000)]).unwrap();
            docs.push((device.to_string(), state_value(&client, "device_token").unwrap().unwrap(), pending(&client).unwrap()));
        }
        for (device, token, documents) in docs {
            let resp = apply_push(&mut server, &PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version: 1, device_id: device, token, documents }, 60).unwrap();
            assert!(resp.acks[0].accepted, "{:?}", resp.acks[0].reason);
        }
        assert_eq!(crate::purchasing::balance(&server, sp, sw).unwrap().0, -6_000);
        let neg = negative_stock(&server).unwrap();
        assert_eq!(neg.len(), 1);
        assert_eq!((neg[0].product_code.as_str(), neg[0].quantity_milli), ("P", -6_000));
    }

    #[test]
    fn replenishment_rebalances_cost_and_arrival_order_is_irrelevant() {
        // Client sells 12 while only 10 known at 100k; replenishment purchase
        // (document_time 2, 10 @ 130k) arrives after the sale (time 3).
        let build_docs = || {
            let (mut client, cw, cp, cu, cs) = full_db("CLIENTA");
                        create_purchase_and_enqueue(&mut client, cs, 2, "value", 0, 0, 0, vec![crate::purchasing::PurchaseInputLine { product_id: cp, warehouse_id: cw, paid_quantity: 10_000, free_quantity: 0, goods_value: 1_300_000, value_weight: 1_300_000 }]).unwrap();
            create_sale_and_enqueue(&mut client, 1, "retail", 3, 0, 0, vec![sell_line(cp, cw, cu, 12_000)]).unwrap();
            pending(&client).unwrap()
        };
        let docs = build_docs();
        let run = |order: Vec<QueuedDocument>| {
            let (mut server, sw, sp, _su, _ss) = full_db("SERVER");
                        let code = create_pairing_code(&server, 100).unwrap();
            let token = pair_device(&server, &code, "CLIENTA","Local director","director",101).unwrap();
            let resp = apply_push(&mut server, &PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version: 1, device_id: "CLIENTA".into(), token, documents: order }, 70).unwrap();
            assert!(resp.acks.iter().all(|a| a.accepted), "{resp:?}");
            let sale_id = docs.iter().find(|d| d.document_type == "sale").unwrap().global_id.clone();
            (crate::purchasing::balance(&server, sp, sw).unwrap(), cost_adjustment(&server, &sale_id, 0).unwrap())
        };
        // Sale first, then replenishment: provisional negative, then rebalanced.
        let (bal_a, cost_a) = run(vec![docs[1].clone(), docs[0].clone()]);
        // Document order arrival.
        let (bal_b, cost_b) = run(docs.clone());
        // 20 units worth 2,300,000; sell 12 at average 115,000 -> cost 1,380,000; left 8 / 920,000.
        assert_eq!(bal_a, (8_000, 920_000));
        assert_eq!(cost_a, Some(1_380_000));
        assert_eq!((bal_a, cost_a), (bal_b, cost_b));
    }

    #[test]
    fn two_offline_clients_purchase_and_sell_with_skewed_clocks_reports_reconcile() {
        use crate::{ledgers, purchasing, reports, sales};
        const DAY: i64 = 86_400;
        let (mut a, aw, ap, au, supplier_a) = full_db("CLOCKA");
        let (mut b, bw, bp, bu, supplier_b) = full_db("CLOCKB");
        let purchase_line = |p, w, q, v| purchasing::PurchaseInputLine {
            product_id:p, warehouse_id:w, paid_quantity:q, free_quantity:0, goods_value:v, value_weight:v,
        };
        // Real creation order: A import, B sale, A sale, B import.
        // A's clock is +2 days; B's is -2 days. Replay: B sale, A import,
        // B import, A sale, unlike creation order and either machine's arrival order.
        create_purchase_and_enqueue(&mut a, supplier_a, (3+2)*DAY, "value", 0, 0, 0,
            vec![purchase_line(ap, aw, 10_000, 2_000_000)]).unwrap();
        create_sale_and_enqueue(&mut b, 1, "retail", (4-2)*DAY, 0, 0,
            vec![sell_line(bp, bw, bu, 12_000)]).unwrap();
        create_sale_and_enqueue(&mut a, 1, "retail", (5+2)*DAY, 0, 0,
            vec![sales::SaleInputLine { unit_price:400_000, ..sell_line(ap, aw, au, 1_000) },
                 sales::SaleInputLine { unit_price:400_000, ..sell_line(ap, aw, au, 2_000) }]).unwrap();
        create_purchase_and_enqueue(&mut b, supplier_b, (8-2)*DAY, "value", 0, 0, 0,
            vec![purchase_line(bp, bw, 4_000, 1_200_000)]).unwrap();
        let docs_a = pending(&a).unwrap(); let docs_b = pending(&b).unwrap();
        assert_eq!(docs_a.iter().map(|d|d.document_type.as_str()).collect::<Vec<_>>(), vec!["purchase","sale"]);
        assert_eq!(docs_b.iter().map(|d|d.document_type.as_str()).collect::<Vec<_>>(), vec!["sale","purchase"]);
        let run = |reverse| {
            let (mut server, w, p, _, _) = full_db("CLOCKSERVER");
            crate::transfers::migrate(&server).unwrap(); ledgers::migrate(&server).unwrap();
            let token_a = paired(&server, &a, "CLOCKA"); let token_b = paired(&server, &b, "CLOCKB");
            let mut batches = vec![("CLOCKA",token_a,docs_a.clone()),("CLOCKB",token_b,docs_b.clone())];
            if reverse { batches.reverse(); }
            for (device, token, documents) in batches {
                let resp = apply_push(&mut server, &PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:PROTOCOL_VERSION, device_id:device.into(), token, documents,
                }, 10*DAY).unwrap();
                assert_eq!(resp.acks.len(), 2);
                assert!(resp.acks.iter().all(|ack|ack.accepted && !ack.already_present), "{resp:?}");
            }
            (server,w,p)
        };
        let (mut ab, w, p) = run(false); let (mut ba, w2, p2) = run(true);
        assert_eq!((w,p),(w2,p2));

        // Independent oracle: read raw ledger/adjustment tables, assign each sale
        // its document-wide ordinal in entry-ID order (not product/warehouse).
        // No report query or production cost helper is used to derive these sums.
        let raw_entries = |db: &Connection| {
            db.prepare("SELECT id,document_time,document_id,kind,quantity_delta,value_delta FROM stock_entries ORDER BY id").unwrap()
                .query_map([], |r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?)))
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let ledger_sums = |db: &Connection, from: i64, to: i64| {
            let adjustments = db.prepare("SELECT global_id,line_index,cost_value FROM sync_cost_adjustments").unwrap()
                .query_map([], |r|Ok(((r.get::<_,String>(0)?,r.get::<_,i64>(1)?),r.get::<_,i64>(2)?)))
                .unwrap().collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>().unwrap();
            let mut indices = std::collections::BTreeMap::new();
            let (mut oq,mut ov,mut iq,mut iv,mut xq,mut xv) = (0,0,0,0,0,0);
            for (_,time,doc,kind,q,raw_value) in raw_entries(db) {
                let v = if kind=="sale" {
                    let index = indices.entry(doc.clone()).or_insert(0);
                    let cost = adjustments.get(&(doc,*index)).expect("synced sale line must have replayed cost");
                    *index+=1; -*cost
                } else { raw_value };
                if time<from { oq+=q; ov+=v; }
                if time>=from && time<to {
                    if q>0 { iq+=q; } else { xq-=q; }
                    if v>0 { iv+=v; } else { xv-=v; }
                }
            }
            (oq,ov,iq,iv,xq,xv,oq+iq-xq,ov+iv-xv)
        };
        let profit_numbers = |db: &Connection, from, to| {
            let r = reports::profit(db,from,to).unwrap();
            let l = ledgers::profit_for_period(db,from,to).unwrap();
            let numbers = |x: ledgers::Profit| (x.revenue,x.returns,x.cost_of_goods,x.expenses,x.revenue-x.returns-x.cost_of_goods,x.profit);
            assert_eq!(numbers(r.clone()), numbers(l)); numbers(r)
        };
        // By hand in document order: opening 10 / 1,000,000; B sells 12
        // at 100,000 -> -2 / -200,000 (COGS 1,200,000). A imports 10 /
        // 2,000,000 -> 8 / 1,800,000. B imports 4 / 1,200,000 -> 12 /
        // 3,000,000 (average 250,000). A sells 1 then 2: costs 250,000 +
        // 500,000 -> 9 / 2,250,000. Revenue 1,800,000 + 1,200,000 =
        // 3,000,000; COGS 1,950,000; gross = net profit 1,050,000.
        for (name,db) in [("A->B",&ab),("B->A",&ba)] {
            let stock = reports::total_warehouse(db,Some(w),None,8*DAY).unwrap();
            let movement = reports::stock_movement(db,0,8*DAY,Some(w),None).unwrap();
            eprintln!("{name}: balance={:?}; total_warehouse={:?}; movement={:?}; profit(revenue,returns,COGS,expenses,gross,net)={:?}; effective_ledger={:?}",
                purchasing::balance(db,p,w).unwrap(),stock,movement,profit_numbers(db,0,8*DAY),ledger_sums(db,0,8*DAY));
        }
        assert_eq!(purchasing::balance(&ab,p,w).unwrap(), purchasing::balance(&ba,p,w).unwrap());
        assert_eq!(reports::total_warehouse(&ab,Some(w),None,8*DAY).unwrap(), reports::total_warehouse(&ba,Some(w),None,8*DAY).unwrap());
        assert_eq!(reports::stock_movement(&ab,0,8*DAY,Some(w),None).unwrap(), reports::stock_movement(&ba,0,8*DAY,Some(w),None).unwrap());
        assert_eq!(profit_numbers(&ab,0,8*DAY), profit_numbers(&ba,0,8*DAY));
        for db in [&ab,&ba] {
            assert_eq!(purchasing::balance(db,p,w).unwrap(), (9_000,2_250_000));
            assert_eq!(ledger_sums(db,0,8*DAY), (0,0,24_000,4_200_000,15_000,1_950_000,9_000,2_250_000));
            assert_eq!(profit_numbers(db,0,8*DAY), (3_000_000,0,1_950_000,0,1_050_000,1_050_000));
            for (doc,costs) in [(&docs_a[1],vec![250_000,500_000]),(&docs_b[0],vec![1_200_000])] {
                for (i,cost) in costs.into_iter().enumerate() { assert_eq!(cost_adjustment(db,&doc.global_id,i as i64).unwrap(),Some(cost)); }
            }
        }
        let before_ab = raw_entries(&ab); let before_ba = raw_entries(&ba);
        // Boundaries exclude documents at `to`/`as_of`; sale-line ordinals must
        // be assigned before filtering, even for repeated product+warehouse lines.
        for (from,to,expected_balance,expected_profit) in [
            (0,2*DAY,(10_000,1_000_000),(0,0,0,0,0,0)),
            (2*DAY,5*DAY,(-2_000,-200_000),(1_800_000,0,1_200_000,0,600_000,600_000)),
            (5*DAY,6*DAY,(8_000,1_800_000),(0,0,0,0,0,0)),
            (6*DAY,7*DAY,(12_000,3_000_000),(0,0,0,0,0,0)),
            (7*DAY,8*DAY,(9_000,2_250_000),(1_200_000,0,750_000,0,450_000,450_000)),
            (8*DAY,8*DAY,(9_000,2_250_000),(0,0,0,0,0,0)),
        ] {
            assert_eq!(reports::revenue_by_product(&ab,from,to).unwrap(), reports::revenue_by_product(&ba,from,to).unwrap());
            assert_eq!(reports::revenue_by_industry(&ab,from,to).unwrap(), reports::revenue_by_industry(&ba,from,to).unwrap());
            for db in [&ab,&ba] {
                let (oq,ov,iq,iv,xq,xv,cq,cv) = ledger_sums(db,from,to);
                assert_eq!((cq,cv),expected_balance);
                for filter in [None,Some(w)] {
                    let stock = reports::total_warehouse(db,filter,None,to).unwrap(); assert_eq!(stock.len(),1);
                    assert_eq!((stock[0].quantity_milli,stock[0].stock_value),(cq,cv));
                    let movement = reports::stock_movement(db,from,to,filter,None).unwrap(); assert_eq!(movement.len(),1);
                    let m=&movement[0];
                    assert_eq!((m.opening_quantity_milli,m.opening_value,m.inbound_quantity_milli,m.inbound_value,m.outbound_quantity_milli,m.outbound_value,m.closing_quantity_milli,m.closing_value),(oq,ov,iq,iv,xq,xv,cq,cv));
                }
                assert_eq!(profit_numbers(db,from,to),expected_profit);
                for rows in [reports::revenue_by_product(db,from,to).unwrap(),reports::revenue_by_industry(db,from,to).unwrap()] {
                    assert_eq!(rows.iter().map(|r|r.revenue).sum::<i64>(),expected_profit.0);
                    assert_eq!(rows.iter().map(|r|r.net_revenue).sum::<i64>(),expected_profit.0);
                }
            }
        }
        assert_eq!(reports::revenue_by_product(&ab,0,8*DAY).unwrap(), reports::revenue_by_product(&ba,0,8*DAY).unwrap());
        assert_eq!(reports::revenue_by_industry(&ab,0,8*DAY).unwrap(), reports::revenue_by_industry(&ba,0,8*DAY).unwrap());
        assert_eq!(raw_entries(&ab),before_ab); assert_eq!(raw_entries(&ba),before_ba);
        // Cancellation still excludes revenue/COGS from profit and retains the
        // sale and its append-only reversal in stock reports, as before.
        for db in [&mut ab,&mut ba] {
            let sale:i64=db.query_row("SELECT local_id FROM sync_local_documents WHERE global_id=?1",[&docs_b[0].global_id],|r|r.get(0)).unwrap();
            let before=raw_entries(db);
            sales::cancel_sale(db,sale,9*DAY).unwrap(); recompute_cost_adjustments(db).unwrap();
            let after=raw_entries(db); assert_eq!(&after[..before.len()],before.as_slice());
            assert_eq!(profit_numbers(db,0,10*DAY),(1_200_000,0,750_000,0,450_000,450_000));
            let sums=ledger_sums(db,0,10*DAY);
            assert_eq!(purchasing::balance(db,p,w).unwrap(),(sums.6,sums.7));
            let stock=reports::total_warehouse(db,Some(w),None,10*DAY).unwrap();
            assert_eq!((stock[0].quantity_milli,stock[0].stock_value),(sums.6,sums.7));
        }
    }

    #[test]
    fn bad_document_does_not_block_batch_and_pull_keeps_pending() {
        let (server, _sw, _sp, _su, _ss) = full_db("SERVER");
                let (mut client, cw, cp, cu, _cs) = full_db("CLIENTA");
        paired(&server, &client, "CLIENTA");
        create_sale_and_enqueue(&mut client, 1, "retail", 2, 0, 0, vec![sell_line(cp, cw, cu, 1_000)]).unwrap();
        let mut bad = pending(&client).unwrap()[0].clone();
        bad.global_id = "CLIENTA:bad:1".into();
        bad.printed_number = "BH-CLIENTA-BAD".into();
        bad.payload["lines"][0]["product_code"] = serde_json::json!("KHONG-CO");
        enqueue(&client, &bad, false).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = serve_n(listener, server, 2);
        let st = sync_now(&mut client, addr).unwrap();
        assert_eq!(st.pending, 1); // bad document stays queued with a reason
        let err: String = client.query_row("SELECT last_error FROM sync_outbox WHERE global_id='CLIENTA:bad:1'", [], |r| r.get(0)).unwrap();
        assert!(err.contains("KHONG-CO"), "{err}");
        let server = handle.join().unwrap();
        assert_eq!(server.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert!(status(&client, "client").unwrap().stock_snapshot_at.is_some());
    }

    #[test]
    fn cross_warehouse_awaiting_then_confirmed_via_pull() {
        let (server, _sw, _sp, _su, _ss) = full_db("SERVER");
                let (mut client, cw, cp, cu, _cs) = full_db("CLIENTA");
        paired(&server, &client, "CLIENTA");
        set_home_warehouse(&client, "KHO-NHA").unwrap();
        create_sale_and_enqueue(&mut client, 1, "retail", 2, 0, 0, vec![sell_line(cp, cw, cu, 1_000)]).unwrap();
        let conf: String = client.query_row("SELECT warehouse_confirmation FROM sync_outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(conf, "awaiting");
        let global: String = client.query_row("SELECT global_id FROM sync_outbox", [], |r| r.get(0)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = serve_n(listener, server, 2);
        sync_now(&mut client, addr).unwrap();
        let mut server = handle.join().unwrap();
        confirm_on_server(&server, &global).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = serve_n(listener, server, 1);
        sync_now(&mut client, addr).unwrap();
        server = handle.join().unwrap();
        let _ = &mut server;
        let conf: String = client.query_row("SELECT warehouse_confirmation FROM sync_outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(conf, "confirmed");
    }
}

fn vi(message: &str) -> rusqlite::Error { rusqlite::Error::InvalidParameterName(message.into()) }

fn migrate_item5(db: &Connection) -> rusqlite::Result<()> {
    let tx=crate::write_intent::scope(db)?;
    for (table,column,definition) in [
        ("sync_processed","content_hash","TEXT"),
        ("sync_devices","user_name","TEXT NOT NULL DEFAULT ''"),
        ("sync_devices","user_role","TEXT NOT NULL DEFAULT ''"),
        ("sync_cancellations","payload_json","TEXT NOT NULL DEFAULT '{}'"),
    ] {
        let found=tx.prepare(&format!("PRAGMA table_info({table})"))?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
        if !found.iter().any(|c|c==column) { tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"))?; }
    }
    let sql:String=tx.query_row("SELECT sql FROM sqlite_master WHERE name='sync_outbox'",[],|r|r.get(0))?;
    if !sql.contains("'conflict'") {
        tx.execute_batch("ALTER TABLE sync_outbox RENAME TO sync_outbox_legacy;
            CREATE TABLE sync_outbox(global_id TEXT PRIMARY KEY,device_id TEXT NOT NULL,printed_number TEXT NOT NULL UNIQUE,document_type TEXT NOT NULL,payload_json TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN('pending','sent','acked','failed','conflict')),attempts INTEGER NOT NULL DEFAULT 0,last_error TEXT,created_at INTEGER NOT NULL,document_time INTEGER NOT NULL,warehouse_confirmation TEXT NOT NULL DEFAULT 'not_required' CHECK(warehouse_confirmation IN('not_required','awaiting','confirmed')));
            INSERT INTO sync_outbox SELECT * FROM sync_outbox_legacy;
            DROP TABLE sync_outbox_legacy;
            CREATE INDEX sync_outbox_pending_idx ON sync_outbox(status,created_at);")?;
    }
    tx.execute_batch("CREATE TABLE IF NOT EXISTS sync_stock_adjustments(product_id INTEGER NOT NULL,warehouse_id INTEGER NOT NULL,quantity INTEGER NOT NULL,value INTEGER NOT NULL,PRIMARY KEY(product_id,warehouse_id));
        CREATE TABLE IF NOT EXISTS sync_server_stock(product_code TEXT NOT NULL,warehouse_code TEXT NOT NULL,quantity INTEGER NOT NULL,value INTEGER NOT NULL,PRIMARY KEY(product_code,warehouse_code));
        CREATE TABLE IF NOT EXISTS sync_outbox_stock_delta(global_id TEXT NOT NULL,product_id INTEGER NOT NULL,warehouse_id INTEGER NOT NULL,quantity INTEGER NOT NULL,value INTEGER NOT NULL,PRIMARY KEY(global_id,product_id,warehouse_id));
        CREATE TABLE IF NOT EXISTS sync_outbox_supplier_delta(global_id TEXT NOT NULL,supplier_id INTEGER NOT NULL,amount INTEGER NOT NULL,PRIMARY KEY(global_id,supplier_id));
        CREATE TABLE IF NOT EXISTS sync_outbox_customer_delta(global_id TEXT NOT NULL,customer_id INTEGER NOT NULL,amount INTEGER NOT NULL,PRIMARY KEY(global_id,customer_id));
        CREATE TABLE IF NOT EXISTS sync_conflicts(global_id TEXT PRIMARY KEY,kind TEXT NOT NULL,device_id TEXT NOT NULL,user_name TEXT NOT NULL,original_global_id TEXT NOT NULL,party_code TEXT NOT NULL,amount INTEGER NOT NULL,owed_at_conflict INTEGER NOT NULL,excess INTEGER NOT NULL,payload_json TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'pending',resolution TEXT,applied_amount INTEGER NOT NULL DEFAULT 0,excess_amount INTEGER NOT NULL DEFAULT 0,resolved_at INTEGER);
        CREATE TRIGGER IF NOT EXISTS sync_conflicts_no_delete BEFORE DELETE ON sync_conflicts BEGIN SELECT RAISE(ABORT,'conflict evidence is immutable'); END;
        CREATE TRIGGER IF NOT EXISTS sync_conflicts_content_immutable BEFORE UPDATE OF global_id,kind,device_id,user_name,original_global_id,party_code,amount,owed_at_conflict,excess,payload_json ON sync_conflicts BEGIN SELECT RAISE(ABORT,'conflict evidence is immutable'); END;
        CREATE TABLE IF NOT EXISTS sync_ageing_rows(row_index INTEGER PRIMARY KEY,payload TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS sync_pull_rows(device_id TEXT NOT NULL,row_index INTEGER NOT NULL,snapshot_at INTEGER NOT NULL,payload TEXT NOT NULL,PRIMARY KEY(device_id,row_index));
    ")?;
    let columns=tx.prepare("PRAGMA table_info(sync_conflicts)")?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !columns.iter().any(|c|c=="printed_number") {
        tx.execute_batch("ALTER TABLE sync_conflicts ADD COLUMN printed_number TEXT NOT NULL DEFAULT ''")?;
    }
    tx.execute_batch("CREATE TRIGGER IF NOT EXISTS sync_conflicts_printed_immutable BEFORE UPDATE OF printed_number ON sync_conflicts BEGIN SELECT RAISE(ABORT,'printed identity is immutable'); END;")?;
    // Upgrade only derived deltas, from immutable local document amounts and
    // stable original mappings. Never infer a cash movement from an envelope claim.
    let has_ledgers:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='supplier_payments')",[],|r|r.get(0))?;
    if has_ledgers {
        tx.execute_batch("INSERT OR IGNORE INTO sync_outbox_supplier_delta
            SELECT global_id,supplier_id,SUM(amount) FROM (
                SELECT o.global_id,p.supplier_id,p.total-p.paid amount
                FROM sync_outbox o JOIN sync_local_documents m ON m.global_id=o.global_id AND m.local_type='purchase' JOIN purchases p ON p.id=m.local_id
                WHERE o.document_type IN('purchase','purchase_replace') AND NOT EXISTS(SELECT 1 FROM sync_outbox_supplier_delta d WHERE d.global_id=o.global_id)
                UNION ALL
                SELECT o.global_id,p.supplier_id,p.paid-p.total
                FROM sync_outbox o JOIN sync_local_documents m ON m.global_id=json_extract(o.payload_json,'$.original_global_id') AND m.local_type='purchase' JOIN purchases p ON p.id=m.local_id
                WHERE o.document_type IN('purchase_cancel','purchase_replace') AND NOT EXISTS(SELECT 1 FROM sync_outbox_supplier_delta d WHERE d.global_id=o.global_id)
                UNION ALL
                SELECT o.global_id,p.supplier_id,-p.amount
                FROM sync_outbox o JOIN supplier_payments p ON p.global_id=o.global_id
                WHERE o.document_type='supplier_payment' AND NOT EXISTS(SELECT 1 FROM sync_outbox_supplier_delta d WHERE d.global_id=o.global_id)
                UNION ALL
                SELECT o.global_id,p.supplier_id,p.amount
                FROM sync_outbox o JOIN supplier_payments p ON p.global_id=json_extract(o.payload_json,'$.original_global_id')
                WHERE o.document_type='supplier_payment_cancel' AND NOT EXISTS(SELECT 1 FROM sync_outbox_supplier_delta d WHERE d.global_id=o.global_id)
            ) GROUP BY global_id,supplier_id;")?;
    }
    tx.commit()
}

// Snapshot differences are captured around a business operation, never inferred from payload claims.
fn begin_delta(tx: &Connection) -> rusqlite::Result<()> {
    tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS sync_before_stock(product_id INTEGER,warehouse_id INTEGER,quantity INTEGER,value INTEGER);
        CREATE TEMP TABLE IF NOT EXISTS sync_before_customer(customer_id INTEGER,amount INTEGER);
        CREATE TEMP TABLE IF NOT EXISTS sync_before_supplier(supplier_id INTEGER,amount INTEGER);
        DELETE FROM sync_before_stock; DELETE FROM sync_before_customer; DELETE FROM sync_before_supplier;
        INSERT INTO sync_before_stock SELECT product_id,warehouse_id,quantity,value FROM stock_balances;")?;
    for s in crate::purchasing::suppliers(tx)? {
        tx.execute("INSERT INTO sync_before_supplier VALUES(?1,?2)",params![s.id,s.payable])?;
    }
    for c in crate::sales::customers(tx)? {
        tx.execute("INSERT INTO sync_before_customer VALUES(?1,?2)",params![c.id,c.receivable])?;
    }
    Ok(())
}
fn record_delta(tx:&Connection,global:&str)->rusqlite::Result<()> {
    for s in crate::purchasing::suppliers(tx)? {
        let before:i64=tx.query_row("SELECT COALESCE((SELECT amount FROM sync_before_supplier WHERE supplier_id=?1),0)",[s.id],|r|r.get(0))?;
        tx.execute("INSERT INTO sync_outbox_supplier_delta VALUES(?1,?2,?3)",params![global,s.id,s.payable-before])?;
    }
    tx.execute("INSERT INTO sync_outbox_stock_delta SELECT ?1,k.product_id,k.warehouse_id,COALESCE(b.quantity,0)-COALESCE(a.quantity,0),COALESCE(b.value,0)-COALESCE(a.value,0) FROM (SELECT product_id,warehouse_id FROM sync_before_stock UNION SELECT product_id,warehouse_id FROM stock_balances) k LEFT JOIN sync_before_stock a USING(product_id,warehouse_id) LEFT JOIN stock_balances b USING(product_id,warehouse_id)",[global])?;
    for c in crate::sales::customers(tx)? {
        let before:i64=tx.query_row("SELECT COALESCE((SELECT amount FROM sync_before_customer WHERE customer_id=?1),0)",[c.id],|r|r.get(0))?;
        tx.execute("INSERT INTO sync_outbox_customer_delta VALUES(?1,?2,?3)",params![global,c.id,c.receivable-before])?;
    }
    Ok(())
}

pub(crate) fn apply_stock_adjustments(db:&Connection)->rusqlite::Result<()> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='sync_stock_adjustments')",[],|r|r.get(0))?;
    if exists {
        db.execute_batch("INSERT INTO stock_balances(product_id,warehouse_id,quantity,value) SELECT product_id,warehouse_id,quantity,value FROM sync_stock_adjustments WHERE 1 ON CONFLICT(product_id,warehouse_id) DO UPDATE SET quantity=stock_balances.quantity+excluded.quantity,value=stock_balances.value+excluded.value;")?;
    }
    Ok(())
}

fn content_hash(d:&QueuedDocument)->String {
    // serde_json's default map uses sorted keys, recursively, giving a canonical payload.
    hash(&serde_json::json!([d.device_id,d.printed_number,d.document_type,d.payload,d.document_time]).to_string())
}
fn check_content(db:&Connection,d:&QueuedDocument)->rusqlite::Result<bool> {
    let old:Option<Option<String>>=db.query_row("SELECT content_hash FROM sync_processed WHERE global_id=?1",[&d.global_id],|r|r.get(0)).optional()?;
    match old {
        None=>Ok(false),
        Some(Some(h)) if h==content_hash(d)=>Ok(true),
        // Historical records have no verifiable content: fail closed instead of trusting a reused ID.
        _=>Err(vi("Mã phiếu đã tồn tại với nội dung khác hoặc chưa xác minh; không thể ghi lại.")),
    }
}
fn bound_actor(db:&Connection,id:&str,token:&str,name:&str,role:&str)->rusqlite::Result<()> {
    if !authorized(db,id,token)? {return Err(vi("Thiết bị chưa ghép nối hoặc đã bị thu hồi; hãy ghép nối lại."))}
    let (n,r):(String,String)=db.query_row("SELECT user_name,user_role FROM sync_devices WHERE device_id=?1",[id],|row|Ok((row.get(0)?,row.get(1)?)))?;
    if n.is_empty() || n!=name || r!=role || !matches!(r.as_str(),"director"|"accountant") {return Err(vi("Người dùng hoặc quyền không khớp thiết bị; hãy ghép nối lại."))}
    Ok(())
}
fn allowed(role:&str,d:&QueuedDocument)->bool {
    match role {
        "director"=>true,
        "accountant"=>match d.document_type.as_str() {
            "sale"|"purchase"|"customer_payment"|"supplier_payment"|"expense"|"transfer"|"transfer_receipt"|"return"=>true,
            "stocktake"=>d.payload["kind"]=="periodic",
            _=>false,
        },
        _=>false,
    }
}

pub(crate) fn execute_correction_tx(tx:&Connection,kind:&str,id:i64,decision_time:i64,replacement:Option<&serde_json::Value>)->rusqlite::Result<Option<i64>> {
    crate::governance::require_director_tx(tx)?;
    crate::governance::guard_document_time_tx(tx,decision_time)?;
    let time=replacement.and_then(|r|r["time"].as_i64()).unwrap_or(decision_time);
    crate::governance::guard_correction_tx(tx,kind,id,time)?;
    let original=original_for_correction(tx,kind,id)?;
    if original.is_some() {begin_delta(tx)?;}
    match kind {
        "sale"=>crate::sales::cancel_sale_tx(tx,id,time)?,
        "purchase"=>if replacement.is_none(){crate::purchasing::cancel_purchase_tx(tx,id,time)?;},
        "customer_payment"=>crate::ledgers::cancel_customer_payment_tx(tx,id,time)?,
        "supplier_payment"=>crate::ledgers::cancel_supplier_payment_tx(tx,id,time)?,
        "expense"=>crate::ledgers::cancel_expense_tx(tx,id,time)?,
        "transfer"=>crate::transfers::cancel_transfer_tx(tx,id,time)?,
        "customer_opening_payment"=>crate::ledgers::cancel_opening_payment_tx(tx,true,id,time)?,
        "supplier_opening_payment"=>crate::ledgers::cancel_opening_payment_tx(tx,false,id,time)?,
        _=>return Err(vi("Loại phiếu sửa/hủy chưa được hỗ trợ.")),
    }
    let new_id=if let Some(r)=replacement {
        let number=|key:&str|r[key].as_i64().ok_or_else(||vi("Dữ liệu thay thế không hợp lệ."));
        Some(match kind {
            "sale"=>crate::sales::create_sale_tx(tx,number("customer")?,r["tier"].as_str().unwrap_or(""),time,number("discount")?,number("paid")?,serde_json::from_value(r["lines"].clone()).map_err(|_|vi("Dòng thay thế không hợp lệ."))?)?,
            "purchase"=>crate::purchasing::replace_purchase_tx(tx,id,number("supplier")?,time,r["basis"].as_str().unwrap_or(""),number("freight")?,number("discount")?,number("paid")?,serde_json::from_value(r["lines"].clone()).map_err(|_|vi("Dòng thay thế không hợp lệ."))?)?,
            _=>return Err(vi("Loại phiếu chưa hỗ trợ thay thế.")),
        })
    }else{None};
    if let Some(original)=original {
        let payload=match (kind,new_id) {("sale",Some(id))=>Some(sale_payload(tx,id)?),("purchase",Some(id))=>Some(purchase_payload(tx,id)?),_=>None};
        enqueue_correction(tx,&format!("{kind}_{}",if new_id.is_some(){"replace"}else{"cancel"}),&original,time,payload,new_id)?;
    }
    Ok(new_id)
}

fn original_for_correction(db:&Connection,kind:&str,id:i64)->rusqlite::Result<Option<String>> {
    if kind=="customer_opening_payment" || kind=="supplier_opening_payment" {return Ok(None)}
    let exists=|name:&str|db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",[name],|r|r.get::<_,bool>(0));
    let has_state=exists("sync_state")?;
    let paired=has_state && state_value(db,"device_token")?.is_some();
    let has_mapping=exists("sync_local_documents")?;
    let original=if has_mapping {
        db.query_row("SELECT global_id FROM sync_local_documents WHERE local_type=?1 AND local_id=?2",params![kind,id],|r|r.get(0)).optional()?
    }else{None};
    if original.is_none() && paired {return Err(vi("Phiếu gốc phải đồng bộ trước; chỉ có thể xử lý phiếu này trên máy chủ."))}
    if !has_state || !exists("sync_outbox")? {
        if paired {return Err(vi("Dữ liệu đồng bộ chưa sẵn sàng; hãy xử lý phiếu trên máy chủ."))}
        return Ok(None)
    }
    Ok(original)
}
fn enqueue_correction(tx:&Connection,kind:&str,original:&str,time:i64,new_payload:Option<serde_json::Value>,new_id:Option<i64>)->rusqlite::Result<()> {
    let(g,p,d)=next_identity(tx,time)?;
    if kind=="sale_replace" {if let (Some(id),Some(payload))=(new_id,new_payload.as_ref()){crate::sales::save_invoice_snapshot(tx,id,&g,&p,payload)?;}}
    let payload=serde_json::json!({"original_global_id":original,"transfer_global_id":original,"new_document":new_payload});
    enqueue_tx(tx,&QueuedDocument{global_id:g.clone(),printed_number:p,device_id:d,document_type:kind.into(),payload,document_time:time},false)?;
    if let Some(id)=new_id {tx.execute("INSERT INTO sync_local_documents VALUES(?1,?2,?3)",params![kind.split('_').next().unwrap_or(""),id,g])?;}
    Ok(())
}
pub fn cancel_sale_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"sale",id,time,None).map(|_|())}
pub fn cancel_purchase_and_enqueue(db:&Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::governance::correct_document(db,"purchase",id,time,None).map(|_|())}
pub fn replace_sale_and_enqueue(db:&Connection,old:i64,customer:i64,tier:&str,time:i64,discount:i64,paid:i64,lines:Vec<crate::sales::SaleInputLine>)->rusqlite::Result<i64> {
    let replacement=serde_json::json!({"customer":customer,"tier":tier,"time":time,"discount":discount,"paid":paid,"lines":lines});
    crate::governance::correct_document(db,"sale",old,time,Some(replacement))?.ok_or_else(||vi("Không tạo được phiếu thay thế."))
}
pub fn replace_purchase_and_enqueue(db:&Connection,old:i64,supplier:i64,time:i64,basis:&str,freight:i64,discount:i64,paid:i64,lines:Vec<crate::purchasing::PurchaseInputLine>)->rusqlite::Result<i64> {
    let replacement=serde_json::json!({"supplier":supplier,"time":time,"basis":basis,"freight":freight,"discount":discount,"paid":paid,"lines":lines});
    crate::governance::correct_document(db,"purchase",old,time,Some(replacement))?.ok_or_else(||vi("Không tạo được phiếu thay thế."))
}
pub fn create_stocktake_and_enqueue(db:&Connection,document_id:&str,kind:&str,time:i64,reason:&str,lines:Vec<crate::stocktake::StocktakeLine>)->rusqlite::Result<crate::stocktake::StocktakeResult> {
    crate::stocktake::migrate(db)?;
    let tx=crate::write_intent::scope(db)?;begin_delta(&tx)?;
    let wire=lines.iter().map(|l|{
        let product:String=tx.query_row("SELECT code FROM products WHERE id=?1",[l.product_id],|r|r.get(0))?;
        let warehouse:String=tx.query_row("SELECT code FROM warehouses WHERE id=?1",[l.warehouse_id],|r|r.get(0))?;
        Ok(serde_json::json!({"product_code":product,"warehouse_code":warehouse,"quantity_milli":l.quantity_milli,"unit_cost":l.unit_cost}))
    }).collect::<rusqlite::Result<Vec<_>>>()?;
    let result=crate::stocktake::create_stocktake_tx(&tx,document_id,kind,time,reason,lines)?;
    let(g,p,d)=next_identity(&tx,time)?;
    enqueue_tx(&tx,&QueuedDocument{global_id:g,printed_number:p,device_id:d,document_type:"stocktake".into(),payload:serde_json::json!({"document_id":document_id,"kind":kind,"reason":reason,"lines":wire}),document_time:time},false)?;
    tx.commit()?;Ok(result)
}

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct SyncConflict {
    pub global_id:String, pub kind:String, pub device_id:String, pub user_name:String,
    pub original_global_id:String, pub party_code:String, pub amount:i64,
    pub owed_at_conflict:i64, pub excess:i64, pub payload:serde_json::Value,
    pub status:String, pub resolution:Option<String>, pub applied_amount:i64,
    pub excess_amount:i64, pub resolved_at:Option<i64>,
    #[serde(default)] pub printed_number:String,
}
pub fn list_sync_conflicts(db:&Connection)->rusqlite::Result<Vec<SyncConflict>> {
    let mut s=db.prepare("SELECT global_id,kind,device_id,user_name,original_global_id,party_code,amount,owed_at_conflict,excess,payload_json,status,resolution,applied_amount,excess_amount,resolved_at,printed_number FROM sync_conflicts ORDER BY global_id")?;
    let rows=s.query_map([],|r|{
        let raw:String=r.get(9)?;
        Ok(SyncConflict{global_id:r.get(0)?,kind:r.get(1)?,device_id:r.get(2)?,user_name:r.get(3)?,original_global_id:r.get(4)?,party_code:r.get(5)?,amount:r.get(6)?,owed_at_conflict:r.get(7)?,excess:r.get(8)?,payload:serde_json::from_str(&raw).map_err(|_|rusqlite::Error::InvalidQuery)?,status:r.get(10)?,resolution:r.get(11)?,applied_amount:r.get(12)?,excess_amount:r.get(13)?,resolved_at:r.get(14)?,printed_number:r.get(15)?})
    })?.collect();rows
}
fn save_conflict(db:&Connection,c:&SyncConflict)->rusqlite::Result<()> {
    db.execute("INSERT INTO sync_conflicts(global_id,kind,device_id,user_name,original_global_id,party_code,amount,owed_at_conflict,excess,payload_json,status,resolution,applied_amount,excess_amount,resolved_at,printed_number) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16) ON CONFLICT(global_id) DO UPDATE SET status=excluded.status,resolution=excluded.resolution,applied_amount=excluded.applied_amount,excess_amount=excluded.excess_amount,resolved_at=excluded.resolved_at",params![c.global_id,c.kind,c.device_id,c.user_name,c.original_global_id,c.party_code,c.amount,c.owed_at_conflict,c.excess,c.payload.to_string(),c.status,c.resolution,c.applied_amount,c.excess_amount,c.resolved_at,c.printed_number])?;Ok(())
}
fn payment_conflict(tx:&Connection,d:&QueuedDocument,original_id:i64,customer:bool)->rusqlite::Result<bool> {
    let amount=d.payload["amount"].as_i64().unwrap_or(0);
    let owed=crate::ledgers::owed(tx,if customer{"sale"}else{"purchase"},original_id)?.max(0);
    let status:String=tx.query_row(if customer{"SELECT status FROM sales WHERE id=?1"}else{"SELECT status FROM purchases WHERE id=?1"},[original_id],|r|r.get(0))?;
    let code_key=if customer{"customer_code"}else{"supplier_code"};
    let original_key=if customer{"sale_global_id"}else{"purchase_global_id"};
    let actual_code:String=tx.query_row(if customer{"SELECT c.code FROM customers c JOIN sales s ON c.id=s.customer_id WHERE s.id=?1"}else{"SELECT c.code FROM suppliers c JOIN purchases p ON c.id=p.supplier_id WHERE p.id=?1"},[original_id],|r|r.get(0))?;
    if d.payload[code_key].as_str()!=Some(actual_code.as_str()) {return Err(vi("Mã đối tác không khớp phiếu gốc."))}
    if status!="posted" || amount<=0 {return Err(vi("Phiếu gốc hoặc số tiền thanh toán không hợp lệ."))}
    if amount<=owed {return Ok(false)}
    let user_name=tx.query_row("SELECT user_name FROM sync_devices WHERE device_id=?1",[&d.device_id],|r|r.get(0)).optional()?.unwrap_or_default();
    save_conflict(tx,&SyncConflict{global_id:d.global_id.clone(),kind:d.document_type.clone(),device_id:d.device_id.clone(),user_name,original_global_id:d.payload[original_key].as_str().unwrap_or("").into(),party_code:actual_code,amount,owed_at_conflict:owed,excess:amount-owed,payload:d.payload.clone(),status:"pending".into(),resolution:None,applied_amount:0,excess_amount:0,resolved_at:None,printed_number:d.printed_number.clone()})?;
    Ok(true)
}
fn require_conflict_server(db:&Connection)->rusqlite::Result<()> {
    crate::governance::require_director(db)?;
    if state_value(db,"device_token")?.is_some(){return Err(vi("Chỉ Giám đốc trên máy chủ được xử lý xung đột."))}Ok(())
}
pub fn resolve_sync_conflict(db:&Connection,global:&str,resolution:&str,time:i64)->rusqlite::Result<()> {
    require_conflict_server(db)?;
    if !matches!(resolution,"apply_partial_refund_excess"|"refund_full"){return Err(vi("Cách xử lý xung đột không hợp lệ."))}
    let tx=crate::write_intent::scope(db)?;
    crate::governance::guard_document_time_tx(&tx,time)?;
    let mut c=list_sync_conflicts(&tx)?.into_iter().find(|c|c.global_id==global).ok_or_else(||vi("Không tìm thấy xung đột."))?;
    if c.status!="pending" {return Err(vi("Xung đột đã được xử lý."))}
    let customer=c.kind=="customer_payment";
    let id:i64=tx.query_row("SELECT local_id FROM sync_local_documents WHERE local_type=?1 AND global_id=?2",params![if customer{"sale"}else{"purchase"},c.original_global_id],|r|r.get(0))?;
    let owed=crate::ledgers::owed(&tx,if customer{"sale"}else{"purchase"},id)?.max(0);
    let applied=if resolution=="refund_full"{0}else{c.amount.min(owed)};
    if applied>0 {
        let payment=if customer {crate::ledgers::create_customer_payment_tx(&tx,global,id,time,applied)?}else{crate::ledgers::create_supplier_payment_tx(&tx,global,id,time,applied)?};
        tx.execute("INSERT INTO sync_local_documents VALUES(?1,?2,?3)",params![c.kind,payment,global])?;
        apply_deferred_cancellation(&tx,global)?;
    }
    let excess=c.amount-applied;
    let party:i64=tx.query_row(if customer{"SELECT customer_id FROM sales WHERE id=?1"}else{"SELECT supplier_id FROM purchases WHERE id=?1"},[id],|r|r.get(0))?;
    tx.execute("INSERT INTO sync_refunds(global_id,kind,party_id,amount,status,created_at,paid_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![global,c.kind,party,excess,if excess==0 || (customer && resolution=="refund_full"){"paid"}else{"pending"},time,if excess==0 || (customer && resolution=="refund_full"){Some(time)}else{None}])?;
    c.status="resolved".into();c.resolution=Some(resolution.into());c.applied_amount=applied;c.excess_amount=excess;c.resolved_at=Some(time);save_conflict(&tx,&c)?;
    crate::governance::audit_tx(&tx,"resolve_sync_conflict","sync_conflict",global,&serde_json::json!({"resolution":resolution,"applied":applied,"excess":excess}).to_string())?;
    tx.commit()
}
pub fn mark_sync_refund_paid(db:&Connection,global:&str,time:i64)->rusqlite::Result<()> {
    require_conflict_server(db)?;let tx=crate::write_intent::scope(db)?;
    crate::governance::guard_document_time_tx(&tx,time)?;
    if tx.execute("UPDATE sync_refunds SET status='paid',paid_at=?1 WHERE global_id=?2 AND status='pending'",params![time,global])?!=1{return Err(vi("Khoản hoàn không còn chờ thanh toán."))}
    crate::governance::audit_tx(&tx,"pay_sync_refund","sync_conflict",global,"{}")?;tx.commit()
}

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct PullRequest {
    pub device_id:String, pub token:String,
    #[serde(default)] pub user_name:String, #[serde(default)] pub user_role:String,
    #[serde(default)] pub offset:usize, #[serde(default)] pub snapshot_id:Option<String>,
    #[serde(default)] pub ageing_version:Option<i64>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct PullPage {
    pub snapshot_at:i64, pub snapshot_id:String, pub rows:Vec<serde_json::Value>, pub next_offset:Option<usize>,
}
/// Materialize one consistent snapshot for the authenticated device before paging it.
pub fn apply_pull(db:&Connection,request:&PullRequest,now:i64)->rusqlite::Result<PullPage> {
    migrate(db)?;crate::ledgers::migrate(db)?;crate::governance::migrate(db)?;
    bound_actor(db,&request.device_id,&request.token,&request.user_name,&request.user_role)?;
    if state_value(db,"replay_required")?.as_deref()==Some("1") {
        recompute_cost_adjustments(db).map_err(|e|vi(&format!("Đồng bộ chưa hoàn tất; đang chờ tính lại giá vốn: {}",error_vi(&e))))?;
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS sync_pull_sessions(device_id TEXT PRIMARY KEY,snapshot_id TEXT NOT NULL,snapshot_at INTEGER NOT NULL)")?;
    let tx=crate::write_intent::scope(db)?;
    if request.snapshot_id.is_none() {
        if request.offset!=0{return Err(vi("Trang đồng bộ không hợp lệ; hãy kéo lại từ đầu."))}
        tx.execute("DELETE FROM sync_pull_rows WHERE device_id=?1",[&request.device_id])?;
        let id:String=tx.query_row("SELECT lower(hex(randomblob(16)))",[],|r|r.get(0))?;
        tx.execute("INSERT INTO sync_pull_sessions VALUES(?1,?2,?3) ON CONFLICT(device_id) DO UPDATE SET snapshot_id=excluded.snapshot_id,snapshot_at=excluded.snapshot_at",params![request.device_id,id,now])?;
        let snapshot=pull_snapshot(&tx,now)?;
        let mut rows=Vec::new();
        let mut periods=tx.prepare("SELECT period_key,from_ts,to_ts,status FROM period_closures ORDER BY period_key")?;
        let states=periods.query_map([],|r|Ok(serde_json::json!({"period_key":r.get::<_,String>(0)?,"from_ts":r.get::<_,i64>(1)?,"to_ts":r.get::<_,i64>(2)?,"status":r.get::<_,String>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for data in states { rows.push(serde_json::json!({"kind":"period","data":data})); }
        for s in snapshot.stock {rows.push(serde_json::json!({"kind":"stock","data":s}));}
        for n in snapshot.negative_stock {rows.push(serde_json::json!({"kind":"negative","data":n}));}
        for (g,c) in snapshot.confirmations {
            let own:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_processed WHERE global_id=?1 AND device_id=?2)",params![g,request.device_id],|r|r.get(0))?;
            if own {rows.push(serde_json::json!({"kind":"confirmation","data":[g,c]}));}
        }
        for c in list_sync_conflicts(&tx)?.into_iter().filter(|c|c.device_id==request.device_id) {rows.push(serde_json::json!({"kind":"conflict","data":c}));}
        for c in crate::sales::customers(&tx)? {
            rows.push(serde_json::json!({"kind":"customer","data":{"code":c.code,"receivable":c.receivable,"refund":crate::ledgers::customer_refund_payable(&tx,c.id)?}}));
        }
        for s in crate::purchasing::suppliers(&tx)? {
            rows.push(serde_json::json!({"kind":"supplier","data":SupplierSyncBalance{code:s.code,name:s.name,payable:s.payable-crate::ledgers::list_supplier_opening_debts(&tx,s.id)?.iter().map(|d|d.remaining).sum::<i64>(),refund:crate::ledgers::supplier_refund_receivable(&tx,s.id)?}}));
        }
        for r in list_sync_refunds(&tx)? {
            let own:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sync_conflicts WHERE global_id=?1 AND device_id=?2)",params![r.global_id,request.device_id],|r|r.get(0))?;
            if own {rows.push(serde_json::json!({"kind":"refund","data":r}));}
        }
        let ageing=if request.ageing_version==Some(1) {crate::reports::ageing_snapshot(&tx)?}else{Vec::new()};
        let ageing_count=ageing.len();
        for data in ageing {
            rows.push(serde_json::json!({"kind":"ageing","data":data}));
        }
        // Mark completeness even with no periods, without adding a paging row
        // when ordinary snapshot data already exists.
        if rows.is_empty() { rows.push(serde_json::json!({"kind":"period_snapshot","data":{}})); }
        else { rows[0]["period_snapshot"]=serde_json::json!(true); }
        rows[0]["supplier_snapshot"]=serde_json::json!(true);
        if request.ageing_version==Some(1) {
            rows[0]["ageing_snapshot"]=serde_json::json!({"version":1,"id":id,"rows":ageing_count});
        }
        for (index,row) in rows.iter().enumerate() {
            tx.execute("INSERT INTO sync_pull_rows VALUES(?1,?2,?3,?4)",params![request.device_id,index as i64,now,row.to_string()])?;
        }
    }
    let (snapshot_id,snapshot_at):(String,i64)=tx.query_row("SELECT snapshot_id,snapshot_at FROM sync_pull_sessions WHERE device_id=?1",[&request.device_id],|r|Ok((r.get(0)?,r.get(1)?)))?;
    if request.snapshot_id.as_ref().is_some_and(|id|id!=&snapshot_id){return Err(vi("Ảnh chụp đã thay đổi; hãy đồng bộ lại từ đầu."))}
    let data=tx.prepare("SELECT payload FROM sync_pull_rows WHERE device_id=?1 AND row_index>=?2 ORDER BY row_index LIMIT ?3")?.query_map(params![request.device_id,request.offset as i64,(PULL_MAX_ROWS+1) as i64],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut page=PullPage{snapshot_id,snapshot_at,rows:Vec::new(),next_offset:None};
    for raw in &data {
        if page.rows.len()==PULL_MAX_ROWS{break}
        page.rows.push(serde_json::from_str(raw).map_err(|_|rusqlite::Error::InvalidQuery)?);
        page.next_offset=Some(request.offset+page.rows.len());
        if serde_json::to_vec(&page).map_err(|_|rusqlite::Error::InvalidQuery)?.len()+8>PULL_MAX_BYTES {page.rows.pop();break}
    }
    if page.rows.is_empty() && !data.is_empty(){return Err(vi("Một dòng ảnh chụp vượt giới hạn byte đồng bộ."))}
    page.next_offset=if page.rows.len()<data.len(){Some(request.offset+page.rows.len())}else{None};
    tx.commit()?;Ok(page)
}

pub(crate) fn receive_snapshot(db:&Connection,rows:&[serde_json::Value],snapshot_at:i64)->rusqlite::Result<()> {
    let tx=crate::write_intent::scope(db)?;
    tx.execute_batch("DELETE FROM sync_server_stock; DELETE FROM sync_negative_stock; DELETE FROM sync_stock_adjustments; DELETE FROM sync_customer_adjustments; DELETE FROM sync_supplier_adjustments; DELETE FROM sync_supplier_refunds;")?;
    let period_markers=rows.iter().filter(|r|r["kind"]=="period_snapshot" || r["period_snapshot"]==true).count();
    if period_markers==0 { return Err(vi("Thiếu trạng thái kỳ; hãy cập nhật máy chủ trước khi đồng bộ.")); }
    if period_markers>1 { return Err(vi("Ảnh chụp trạng thái kỳ không hợp lệ.")); }
    if rows.iter().filter(|r|r["supplier_snapshot"]==true).count()!=1 {
        return Err(vi("Thiếu trạng thái công nợ nhà cung cấp; hãy cập nhật máy chủ trước khi đồng bộ."));
    }
    // Replace only the cache, never local period/audit or document history.
    tx.execute("DELETE FROM sync_period_closures", [])?;
    let markers=rows.iter().filter_map(|r|r.get("ageing_snapshot")).collect::<Vec<_>>();
    if markers.len()>1 || markers.first().is_some_and(|m|m["version"]!=1 || m["id"].as_str().map_or(true,|s|s.is_empty())) {
        return Err(vi("Ảnh chụp tuổi nợ không hợp lệ."));
    }
    if markers.first().is_some_and(|m|m["rows"].as_u64()!=Some(rows.iter().filter(|r|r["kind"]=="ageing").count() as u64)) {
        return Err(vi("Chưa đủ các dòng dữ liệu ảnh chụp tuổi nợ; hãy kéo lại từ đầu."));
    }
    tx.execute("DELETE FROM sync_ageing_rows",[])?;
    tx.execute("DELETE FROM sync_state WHERE key IN('ageing_snapshot_id','ageing_snapshot_at')",[])?;
    if let Some(marker)=markers.first() {
        tx.execute("INSERT INTO sync_state VALUES('ageing_snapshot_id',?1)",[marker["id"].as_str().unwrap()])?;
        tx.execute("INSERT INTO sync_state VALUES('ageing_snapshot_at',?1)",[snapshot_at.to_string()])?;
    }
    let mut customer_rows=Vec::new();
    let mut supplier_rows=Vec::new();
    for row in rows {
        let d=&row["data"];
        match row["kind"].as_str().unwrap_or("") {
            "ageing"=>{
                if markers.is_empty() {return Err(vi("Thiếu dấu hoàn tất ảnh chụp tuổi nợ."));}
                let data:crate::reports::AgeingSnapshotRow=serde_json::from_value(d.clone()).map_err(|_|vi("Dữ liệu tuổi nợ không hợp lệ."))?;
                if data.code.trim().is_empty() || data.name.trim().is_empty() {return Err(vi("Thiếu mã hoặc tên đối tượng tuổi nợ."));}
                tx.execute("INSERT INTO sync_ageing_rows(payload) VALUES(?1)",[serde_json::to_string(&data).map_err(|_|rusqlite::Error::InvalidQuery)?])?;
            },
            "period_snapshot"=>{},
            "period"=>{
                if period_markers!=1 {return Err(vi("Thiếu trạng thái kỳ từ máy chủ."));}
                let key=d["period_key"].as_str().filter(|s|!s.trim().is_empty()).ok_or_else(||vi("Mã kỳ không hợp lệ."))?;
                let from=d["from_ts"].as_i64().ok_or_else(||vi("Ngày đầu kỳ không hợp lệ."))?;
                let to=d["to_ts"].as_i64().ok_or_else(||vi("Ngày cuối kỳ không hợp lệ."))?;
                let state=d["status"].as_str().ok_or_else(||vi("Trạng thái kỳ không hợp lệ."))?;
                tx.execute("INSERT INTO sync_period_closures(period_key,from_ts,to_ts,status) VALUES(?1,?2,?3,?4)",params![key,from,to,state])?;
            },
            "stock"=>{let s:StockSnapshot=serde_json::from_value(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?;
                tx.execute("INSERT INTO sync_server_stock VALUES(?1,?2,?3,?4)",params![s.product_code,s.warehouse_code,s.quantity_milli,s.value])?;},
            "negative"=>{let n:NegativeStock=serde_json::from_value(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?;
                tx.execute("INSERT INTO sync_negative_stock VALUES(?1,?2,?3,?4,?5)",params![n.product_code,n.warehouse_code,n.quantity_milli,n.product_name,n.warehouse_name])?;},
            "confirmation"=>{let(g,c):(String,String)=serde_json::from_value(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?;
                tx.execute("UPDATE sync_outbox SET warehouse_confirmation=?1 WHERE global_id=?2",params![c,g])?;},
            "conflict"=>{let c:SyncConflict=serde_json::from_value(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?;
                save_conflict(&tx,&c)?;
                tx.execute("UPDATE sync_outbox SET status=?1 WHERE global_id=?2",params![if c.status=="pending"{"conflict"}else{"acked"},c.global_id])?;},
            "customer"=>customer_rows.push(d.clone()),
            "supplier"=>supplier_rows.push(serde_json::from_value::<SupplierSyncBalance>(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?),
            "refund"=>{
                let r:SyncRefund=serde_json::from_value(d.clone()).map_err(|_|rusqlite::Error::InvalidQuery)?;
                tx.execute("INSERT INTO sync_supplier_refunds VALUES(?1,?2)",params![r.global_id,serde_json::to_string(&r).map_err(|_|rusqlite::Error::InvalidQuery)?])?;
            },
            _=>return Err(vi("Loại dòng ảnh chụp không hợp lệ.")),
        }
    }
    crate::purchasing::rebuild_balances(&tx)?;
    // Missing server rows become only unacknowledged deltas, including keys with no local history.
    tx.execute_batch("INSERT INTO sync_stock_adjustments
        SELECT k.product_id,k.warehouse_id,COALESCE(s.quantity,0)+COALESCE(d.quantity,0)-COALESCE(b.quantity,0),COALESCE(s.value,0)+COALESCE(d.value,0)-COALESCE(b.value,0)
        FROM (SELECT product_id,warehouse_id FROM stock_balances UNION SELECT product_id,warehouse_id FROM sync_outbox_stock_delta UNION SELECT p.id,w.id FROM sync_server_stock s JOIN products p ON p.code=s.product_code JOIN warehouses w ON w.code=s.warehouse_code) k
        JOIN products p ON p.id=k.product_id JOIN warehouses w ON w.id=k.warehouse_id
        LEFT JOIN sync_server_stock s ON s.product_code=p.code AND s.warehouse_code=w.code
        LEFT JOIN stock_balances b ON b.product_id=k.product_id AND b.warehouse_id=k.warehouse_id
        LEFT JOIN (SELECT d.product_id,d.warehouse_id,SUM(d.quantity) quantity,SUM(d.value) value FROM sync_outbox_stock_delta d JOIN sync_outbox o ON o.global_id=d.global_id WHERE o.status IN('pending','sent','failed','conflict') GROUP BY d.product_id,d.warehouse_id) d ON d.product_id=k.product_id AND d.warehouse_id=k.warehouse_id;")?;
    apply_stock_adjustments(&tx)?;
    for c in crate::sales::customers(&tx)? {
        let remote=customer_rows.iter().find(|r|r["code"].as_str()==Some(c.code.as_str()));
        let delta:i64=tx.query_row("SELECT COALESCE(SUM(d.amount),0) FROM sync_outbox_customer_delta d JOIN sync_outbox o ON o.global_id=d.global_id WHERE d.customer_id=?1 AND o.status IN('pending','sent','failed','conflict')",[c.id],|r|r.get(0))?;
        let target=remote.and_then(|r|r["receivable"].as_i64()).unwrap_or(0)+delta;
        let refund=remote.and_then(|r|r["refund"].as_i64()).unwrap_or(0);
        tx.execute("INSERT INTO sync_customer_adjustments VALUES(?1,?2,?3)",params![c.id,target-crate::ledgers::raw_customer_balance(&tx,c.id)?,refund-crate::ledgers::raw_customer_refund_payable(&tx,c.id)?])?;
    }
    for s in crate::purchasing::suppliers(&tx)? {
        let remote=supplier_rows.iter().find(|r|r.code==s.code);
        // The server retains a conflicted payment as evidence, without posting it.
        // Its local document stays immutable, but is not deducted a second time.
        let delta:i64=tx.query_row("SELECT COALESCE(SUM(d.amount),0) FROM sync_outbox_supplier_delta d JOIN sync_outbox o ON o.global_id=d.global_id WHERE d.supplier_id=?1 AND o.status IN('pending','sent','failed')",[s.id],|r|r.get(0))?;
        let local_opening:i64=crate::ledgers::list_supplier_opening_debts(&tx,s.id)?.iter().map(|d|d.remaining).sum();
        let target=remote.map(|r|r.payable).unwrap_or(0)+delta+local_opening;
        let refund=remote.map(|r|r.refund).unwrap_or(0);
        tx.execute("INSERT INTO sync_supplier_adjustments VALUES(?1,?2,?3)",params![s.id,target-crate::ledgers::raw_supplier_balance(&tx,s.id)?,refund-crate::ledgers::raw_supplier_refund_receivable(&tx,s.id)?])?;
    }
    for (key,value) in [("stock_snapshot_at",snapshot_at),("last_success_at",unix_now())] {
        tx.execute("INSERT INTO sync_state VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value.to_string()])?;
    }
    tx.execute("INSERT INTO sync_state VALUES('ageing_pull_state',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[if markers.is_empty(){"incomplete"}else{"complete"}])?;
    tx.commit()
}

pub fn store_pairing_actor(db:&Connection,name:&str,role:&str)->rusqlite::Result<()>{
    for (key,value) in [("bound_user_name",name),("bound_user_role",role)]{db.execute("INSERT INTO sync_state VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value])?;}Ok(())
}

pub fn store_paired_device(db:&Connection,token:&str,name:&str,role:&str)->rusqlite::Result<()>{
    if name.trim().is_empty() || !matches!(role,"director"|"accountant"){return Err(vi("Người dùng ghép nối không hợp lệ."))}
    let tx=crate::write_intent::scope(db)?;store_pairing_actor(&tx,name,role)?;
    tx.execute("DELETE FROM sync_state WHERE key IN('ageing_snapshot_id','ageing_snapshot_at','ageing_pull_state')",[])?;
    tx.execute("DELETE FROM sync_ageing_rows",[])?;
    tx.execute("INSERT INTO sync_state VALUES('device_token',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[token])?;tx.commit()
}

pub(crate) fn pending_batches(db:&Connection,mut req:PushRequest)->rusqlite::Result<Vec<PushRequest>> {
    req.documents.clear();
    let mut batches=Vec::new();
    for doc in pending(db)? {
        req.documents.push(doc.clone());
        if req.documents.len()>PUSH_MAX_DOCUMENTS || serde_json::to_vec(&req).map_err(|_|rusqlite::Error::InvalidQuery)?.len()>PUSH_MAX_BYTES {
            req.documents.pop();
            if !req.documents.is_empty(){batches.push(req.clone());req.documents.clear();}
            req.documents.push(doc.clone());
            if serde_json::to_vec(&req).map_err(|_|rusqlite::Error::InvalidQuery)?.len()>PUSH_MAX_BYTES {
                db.execute("UPDATE sync_outbox SET status='failed',attempts=attempts+1,last_error='Phiếu vượt giới hạn byte đồng bộ; cần xử lý trên máy chủ.' WHERE global_id=?1",[&doc.global_id])?;
                req.documents.clear();
            }
        }
    }
    if !req.documents.is_empty(){batches.push(req);}
    Ok(batches)
}

/// Pairing, rather than a UI-supplied role, selects server-owned debt data.
pub(crate) fn is_paired_client(db:&Connection)->rusqlite::Result<bool> {
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='sync_state')",[],|r|r.get(0))?;
    Ok(exists && state_value(db,"device_token")?.is_some())
}
