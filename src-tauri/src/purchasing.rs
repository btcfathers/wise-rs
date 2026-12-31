//! Purchase documents, append-only stock postings, and supplier balances.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::cost::{self, AllocationBasis, EventKind, LedgerEntry, PurchaseLine};

#[derive(Clone, Debug, Serialize)]
pub struct Supplier { pub id: i64, pub code: String, pub name: String, pub payable: i64 }

#[derive(Clone, Debug, Deserialize)]
pub struct PurchaseInputLine {
    pub product_id: i64,
    pub warehouse_id: i64,
    pub paid_quantity: i64,
    pub free_quantity: i64,
    pub goods_value: i64,
    pub value_weight: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Purchase { pub id: i64, pub supplier_id: i64, pub document_time: i64, pub basis: String, pub freight: i64, pub discount: i64, pub total: i64, pub paid: i64, pub status: String }

pub fn migrate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON;
    CREATE TABLE IF NOT EXISTS suppliers(id INTEGER PRIMARY KEY,code TEXT NOT NULL UNIQUE CHECK(length(trim(code))>0),name TEXT NOT NULL CHECK(length(trim(name))>0));
    CREATE TABLE IF NOT EXISTS purchases(id INTEGER PRIMARY KEY,supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,document_time INTEGER NOT NULL,basis TEXT NOT NULL CHECK(basis IN('value','quantity')),freight INTEGER NOT NULL CHECK(freight>=0),discount INTEGER NOT NULL CHECK(discount>=0),total INTEGER NOT NULL CHECK(total>=0),paid INTEGER NOT NULL CHECK(paid>=0 AND paid<=total),status TEXT NOT NULL CHECK(status IN('posted','cancelled')));
    CREATE TABLE IF NOT EXISTS purchase_lines(id INTEGER PRIMARY KEY,purchase_id INTEGER NOT NULL REFERENCES purchases(id) ON DELETE RESTRICT,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,paid_quantity INTEGER NOT NULL CHECK(paid_quantity>0),free_quantity INTEGER NOT NULL CHECK(free_quantity>=0),goods_value INTEGER NOT NULL CHECK(goods_value>=0),landed_value INTEGER NOT NULL CHECK(landed_value>=0));
    CREATE TABLE IF NOT EXISTS stock_entries(id INTEGER PRIMARY KEY,document_time INTEGER NOT NULL,document_id TEXT NOT NULL,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,quantity_delta INTEGER NOT NULL,value_delta INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('purchase','sale','reversal','transfer','transfer_receipt','return','opening','stocktake_adjustment')));
    CREATE TABLE IF NOT EXISTS supplier_entries(id INTEGER PRIMARY KEY,supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,purchase_id INTEGER NOT NULL REFERENCES purchases(id) ON DELETE RESTRICT,amount INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('payable','payment','reversal')));
    CREATE TABLE IF NOT EXISTS stock_balances(product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,quantity INTEGER NOT NULL,value INTEGER NOT NULL,PRIMARY KEY(product_id,warehouse_id));
    CREATE INDEX IF NOT EXISTS stock_entries_order_idx ON stock_entries(document_time,document_id,id);
    CREATE INDEX IF NOT EXISTS purchases_supplier_idx ON purchases(supplier_id,document_time);
    CREATE TRIGGER IF NOT EXISTS stock_entries_no_update BEFORE UPDATE ON stock_entries BEGIN SELECT RAISE(ABORT,'stock ledger is append-only'); END;
    CREATE TRIGGER IF NOT EXISTS stock_entries_no_delete BEFORE DELETE ON stock_entries BEGIN SELECT RAISE(ABORT,'stock ledger is append-only'); END;
    CREATE TRIGGER IF NOT EXISTS supplier_entries_no_update BEFORE UPDATE ON supplier_entries BEGIN SELECT RAISE(ABORT,'supplier ledger is append-only'); END;
    CREATE TRIGGER IF NOT EXISTS supplier_entries_no_delete BEFORE DELETE ON supplier_entries BEGIN SELECT RAISE(ABORT,'supplier ledger is append-only'); END;
    CREATE TRIGGER IF NOT EXISTS purchase_lines_no_update BEFORE UPDATE ON purchase_lines BEGIN SELECT RAISE(ABORT,'purchase lines are immutable'); END;
    CREATE TRIGGER IF NOT EXISTS purchase_lines_no_delete BEFORE DELETE ON purchase_lines BEGIN SELECT RAISE(ABORT,'purchase lines are immutable'); END;
    CREATE TRIGGER IF NOT EXISTS purchases_immutable_fields BEFORE UPDATE OF supplier_id,document_time,basis,freight,discount,total,paid ON purchases BEGIN SELECT RAISE(ABORT,'purchase document is immutable'); END;
    CREATE TRIGGER IF NOT EXISTS purchases_no_delete BEFORE DELETE ON purchases BEGIN SELECT RAISE(ABORT,'purchase document is immutable'); END;")?;
    let schema:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='stock_entries'",[],|r|r.get(0))?;
    if !schema.contains("'transfer'") || !schema.contains("'opening'") {
        db.execute_batch("DROP TRIGGER IF EXISTS stock_entries_no_update; DROP TRIGGER IF EXISTS stock_entries_no_delete; DROP INDEX IF EXISTS stock_entries_order_idx;
        ALTER TABLE stock_entries RENAME TO stock_entries_legacy;
        CREATE TABLE stock_entries(id INTEGER PRIMARY KEY,document_time INTEGER NOT NULL,document_id TEXT NOT NULL,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,quantity_delta INTEGER NOT NULL,value_delta INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('purchase','sale','reversal','transfer','transfer_receipt','return','opening','stocktake_adjustment')));
        INSERT INTO stock_entries SELECT * FROM stock_entries_legacy; DROP TABLE stock_entries_legacy;
        CREATE INDEX stock_entries_order_idx ON stock_entries(document_time,document_id,id);
        CREATE TRIGGER stock_entries_no_update BEFORE UPDATE ON stock_entries BEGIN SELECT RAISE(ABORT,'stock ledger is append-only'); END;
        CREATE TRIGGER stock_entries_no_delete BEFORE DELETE ON stock_entries BEGIN SELECT RAISE(ABORT,'stock ledger is append-only'); END;")?;
    }
    crate::ledgers::migrate(db)?;
    Ok(())
}

pub fn save_supplier(db: &Connection, id: Option<i64>, code: &str, name: &str) -> rusqlite::Result<i64> {
    if let Some(id) = id { let n=db.execute("UPDATE suppliers SET code=?1,name=?2 WHERE id=?3",params![code.trim(),name.trim(),id])?; if n==0{return Err(rusqlite::Error::QueryReturnedNoRows)} Ok(id) }
    else { db.execute("INSERT INTO suppliers(code,name) VALUES(?1,?2)",params![code.trim(),name.trim()])?; Ok(db.last_insert_rowid()) }
}

pub fn suppliers(db: &Connection) -> rusqlite::Result<Vec<Supplier>> {
    let mut s=db.prepare("SELECT s.id,s.code,s.name,COALESCE((SELECT SUM(e.amount) FROM supplier_entries e WHERE e.supplier_id=s.id),0)+COALESCE((SELECT SUM(e.amount) FROM supplier_payment_entries e WHERE e.supplier_id=s.id),0)+COALESCE((SELECT SUM(e.amount) FROM supplier_opening_entries e WHERE e.supplier_id=s.id),0) FROM suppliers s ORDER BY s.name")?;
    let rows=s.query_map([],|r|Ok(Supplier{id:r.get(0)?,code:r.get(1)?,name:r.get(2)?,payable:r.get(3)?}))?.collect(); rows
}

fn basis(value: &str) -> rusqlite::Result<AllocationBasis> { match value { "value"=>Ok(AllocationBasis::Value),"quantity"=>Ok(AllocationBasis::Quantity),_=>Err(rusqlite::Error::InvalidParameterName("Cơ sở phân bổ không hợp lệ.".into())) } }

pub fn create_purchase(db: &mut Connection, supplier_id:i64, document_time:i64, basis_name:&str, freight:i64, discount:i64, paid:i64, lines:Vec<PurchaseInputLine>) -> rusqlite::Result<i64> {
    let tx=db.transaction()?;
    let id=create_purchase_tx(&tx,supplier_id,document_time,basis_name,freight,discount,paid,lines)?;
    tx.commit()?;
    Ok(id)
}

pub(crate) fn create_purchase_tx(tx:&Transaction<'_>, supplier_id:i64, document_time:i64, basis_name:&str, freight:i64, discount:i64, paid:i64, lines:Vec<PurchaseInputLine>) -> rusqlite::Result<i64> {
    create_purchase_tx_with_global_id(tx,supplier_id,document_time,basis_name,freight,discount,paid,lines,None)
}
pub(crate) fn create_purchase_tx_with_global_id(tx:&Transaction<'_>, supplier_id:i64, document_time:i64, basis_name:&str, freight:i64, discount:i64, paid:i64, lines:Vec<PurchaseInputLine>, global_id:Option<&str>) -> rusqlite::Result<i64> {
    crate::governance::guard_document_time_tx(tx,document_time)?;
    let basis=basis(basis_name).map_err(|e|e)?;
    if lines.is_empty() { return Err(rusqlite::Error::InvalidParameterName("Phiếu nhập phải có ít nhất một dòng.".into())); }
    for l in &lines {
        let product:Option<i64>=tx.query_row("SELECT retired FROM products WHERE id=?1",[l.product_id],|r|r.get(0)).optional()?;
        if product!=Some(0) { return Err(rusqlite::Error::InvalidParameterName("Mặt hàng không tồn tại hoặc đã ngừng dùng.".into())); }
        let warehouse:Option<i64>=tx.query_row("SELECT retired FROM warehouses WHERE id=?1",[l.warehouse_id],|r|r.get(0)).optional()?;
        if warehouse!=Some(0) { return Err(rusqlite::Error::InvalidParameterName("Kho không tồn tại hoặc đã ngừng dùng.".into())); }
    }
    let allocated=cost::allocate_purchase(&lines.iter().map(|l|PurchaseLine{product:l.product_id.to_string(),paid_quantity:l.paid_quantity,free_quantity:l.free_quantity,goods_value:l.goods_value,value_weight:l.value_weight}).collect::<Vec<_>>(),basis,freight,discount).map_err(|e|rusqlite::Error::InvalidParameterName(format!("Không thể tính giá nhập: {e:?}")))?;
    let total=allocated.lines.iter().try_fold(0i64,|sum,l|sum.checked_add(l.amount).ok_or(rusqlite::Error::IntegralValueOutOfRange(0,sum)))?;
    if paid<0||paid>total { return Err(rusqlite::Error::InvalidParameterName("Số đã thanh toán phải từ 0 đến tổng phiếu.".into())); }
    tx.execute("INSERT INTO purchases(supplier_id,document_time,basis,freight,discount,total,paid,status) VALUES(?1,?2,?3,?4,?5,?6,?7,'posted')",params![supplier_id,document_time,basis_name,freight,discount,total,paid])?;
    let id=tx.last_insert_rowid();
    for (l,a) in lines.iter().zip(&allocated.lines) {
        tx.execute("INSERT INTO purchase_lines(purchase_id,product_id,warehouse_id,paid_quantity,free_quantity,goods_value,landed_value) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,l.product_id,l.warehouse_id,l.paid_quantity,l.free_quantity,l.goods_value,a.amount])?;
        let quantity=l.paid_quantity.checked_add(l.free_quantity).ok_or(rusqlite::Error::IntegralValueOutOfRange(0,l.paid_quantity))?;
        tx.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(?1,?2,?3,?4,?5,?6,'purchase')",params![document_time,global_id.unwrap_or(&id.to_string()),l.warehouse_id,l.product_id,quantity,a.amount])?;
    }
    tx.execute("INSERT INTO supplier_entries(supplier_id,purchase_id,amount,kind) VALUES(?1,?2,?3,'payable')",params![supplier_id,id,total])?;
    if paid>0 { tx.execute("INSERT INTO supplier_entries(supplier_id,purchase_id,amount,kind) VALUES(?1,?2,?3,'payment')",params![supplier_id,id,-paid])?; }
    rebuild_balances(tx)?;
    crate::governance::audit_tx(tx,"create","purchase",&id.to_string(),"{}")?;
    Ok(id)
}

pub(crate) fn cancel_purchase_tx(tx:&Transaction<'_>,id:i64,document_time:i64)->rusqlite::Result<()> {
    let purchase:(i64,i64,i64,String,i64)=tx.query_row("SELECT supplier_id,total,paid,status,document_time FROM purchases WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    crate::governance::guard_document_time_tx(tx,purchase.4)?;
    if purchase.3!="posted" { return Err(rusqlite::Error::InvalidParameterName("Phiếu nhập đã hủy.".into())); }
    let mut s=tx.prepare("SELECT warehouse_id,product_id,paid_quantity+free_quantity,landed_value FROM purchase_lines WHERE purchase_id=?1 ORDER BY id")?;
    let rows=s.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?; drop(s);
    for (warehouse,product,quantity,value) in rows { tx.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(?1,?2,?3,?4,?5,?6,'reversal')",params![document_time,format!("{id}:cancel"),warehouse,product,-quantity,-value])?; }
    tx.execute("INSERT INTO supplier_entries(supplier_id,purchase_id,amount,kind) VALUES(?1,?2,?3,'reversal')",params![purchase.0,id,-purchase.1])?;
    if purchase.2>0 { tx.execute("INSERT INTO supplier_entries(supplier_id,purchase_id,amount,kind) VALUES(?1,?2,?3,'payment')",params![purchase.0,id,purchase.2])?; }
    tx.execute("UPDATE purchases SET status='cancelled' WHERE id=?1",[id])?;
    rebuild_balances(&tx)?;
    crate::governance::audit_tx(tx,"cancel","purchase",&id.to_string(),"{}")
}
pub fn cancel_purchase(db:&mut Connection,id:i64,document_time:i64)->rusqlite::Result<()> {
    let actor=crate::governance::current_actor(db)?;
    if actor.role==crate::governance::ACCOUNTANT { crate::governance::request_cancellation(db,"purchase",&id.to_string(),document_time,"Kế toán yêu cầu hủy")?; return Err(rusqlite::Error::InvalidParameterName("Đã gửi yêu cầu hủy; chờ Giám đốc duyệt.".into())); }
    let tx=db.transaction()?; cancel_purchase_tx(&tx,id,document_time)?; crate::governance::audit_tx(&tx,"approve_cancellation","purchase",&id.to_string(),"{\"direct\":true}")?; tx.commit()
}

pub fn purchases(db:&Connection)->rusqlite::Result<Vec<Purchase>> { let mut s=db.prepare("SELECT id,supplier_id,document_time,basis,freight,discount,total,paid,status FROM purchases ORDER BY document_time DESC,id DESC")?; let rows=s.query_map([],|r|Ok(Purchase{id:r.get(0)?,supplier_id:r.get(1)?,document_time:r.get(2)?,basis:r.get(3)?,freight:r.get(4)?,discount:r.get(5)?,total:r.get(6)?,paid:r.get(7)?,status:r.get(8)?}))?.collect(); rows }

pub fn balance(db:&Connection,product_id:i64,warehouse_id:i64)->rusqlite::Result<(i64,i64)> { db.query_row("SELECT quantity,value FROM stock_balances WHERE product_id=?1 AND warehouse_id=?2",params![product_id,warehouse_id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map(|v|v.unwrap_or((0,0))) }

/// Read the immutable stock ledger once for every replay path. Document line
/// ordinals, rather than product IDs, link returns to repeated sale lines too.
pub(crate) fn read_stock_ledger(db:&Connection)->rusqlite::Result<Vec<LedgerEntry>> {
    let mut s=db.prepare("SELECT id,document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind FROM stock_entries ORDER BY id")?;
    let rows=s.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?,r.get::<_,i64>(6)?,r.get::<_,String>(7)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(s);
    let mut entries=Vec::with_capacity(rows.len());
    let mut sales=std::collections::HashMap::<String,Vec<usize>>::new();
    let mut returns=std::collections::HashMap::<String,Vec<usize>>::new();
    for (id,time,doc,wh,product,q,value,kind) in rows {
        let event=if kind=="sale" {
            sales.entry(doc.clone()).or_default().push(entries.len());
            EventKind::Sale{quantity:q.checked_neg().ok_or(rusqlite::Error::IntegralValueOutOfRange(5,q))?}
        } else {
            if kind=="return" { returns.entry(doc.clone()).or_default().push(entries.len()); }
            EventKind::PurchaseAdjustment{quantity:q,value}
        };
        entries.push(LedgerEntry{entry_id:format!("{id:020}"),document_time:time,document_id:doc,warehouse:wh.to_string(),product:product.to_string(),kind:event});
    }
    // Purchasing-only databases do not have the later sales/return schema.
    let has_linkage:bool=db.query_row("SELECT COUNT(*)=4 FROM sqlite_master WHERE type='table' AND name IN ('returns','return_lines','sales','sale_lines')",[],|r|r.get(0))?;
    if returns.is_empty() || !has_linkage { return Ok(entries); }
    let has_sync:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sync_local_documents')",[],|r|r.get(0))?;
    let sync_id=if has_sync { "d.global_id" } else { "NULL" };
    let sync_join=if has_sync { "LEFT JOIN sync_local_documents d ON d.local_type='sale' AND d.local_id=sl.sale_id" } else { "" };
    let mut stmt=db.prepare(&format!("SELECT r.global_id,sl.sale_id,sl.base_quantity,
        (SELECT COUNT(*) FROM sale_lines prior WHERE prior.sale_id=sl.sale_id AND prior.id<sl.id),{sync_id}
        FROM return_lines rl JOIN returns r ON r.id=rl.return_id
        LEFT JOIN sale_lines sl ON sl.id=rl.original_sale_line_id {sync_join} ORDER BY rl.id"))?;
    let links=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,Option<i64>>(2)?,r.get::<_,usize>(3)?,r.get::<_,Option<String>>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ordinals=std::collections::HashMap::<String,usize>::new();
    for (doc,sale_id,original_quantity,sale_ordinal,global) in links {
        let ordinal=ordinals.entry(doc.clone()).or_default();
        let return_index=returns.get(&doc).and_then(|indices|indices.get(*ordinal)).copied();
        *ordinal+=1;
        let (Some(return_index),Some(sale_id),Some(original_quantity))=(return_index,sale_id,original_quantity) else { continue };
        let local_doc=format!("sale:{sale_id}");
        let sale_index=global.as_ref().and_then(|g|sales.get(g)).or_else(||sales.get(&local_doc))
            .and_then(|indices|indices.get(sale_ordinal)).copied();
        let Some(sale_index)=sale_index else { continue };
        if original_quantity<=0 { continue; }
        let original_sale_entry_id=entries[sale_index].entry_id.clone();
        if let EventKind::PurchaseAdjustment{quantity,value}=entries[return_index].kind {
            entries[return_index].kind=EventKind::TraceableReturn{quantity,original_sale_entry_id,original_quantity,fallback_value:value};
        }
    }
    Ok(entries)
}

pub(crate) fn replace_purchase_tx(tx:&Transaction<'_>,old:i64,supplier:i64,time:i64,basis:&str,freight:i64,discount:i64,paid:i64,lines:Vec<PurchaseInputLine>)->rusqlite::Result<i64>{
    crate::governance::require_director_tx(tx)?;
    cancel_purchase_tx(tx,old,time)?;
    create_purchase_tx(tx,supplier,time,basis,freight,discount,paid,lines)
}

pub(crate) fn rebuild_balances(db:&Connection)->rusqlite::Result<()> {
    let entries=read_stock_ledger(db)?;
    let replay=cost::replay_ledger(&entries).map_err(|e|rusqlite::Error::InvalidParameterName(format!("Không thể phát lại sổ kho: {e:?}")))?;
    db.execute("DELETE FROM stock_balances",[])?;
    for ((warehouse,product),b) in replay.balances { db.execute("INSERT INTO stock_balances(product_id,warehouse_id,quantity,value) VALUES(?1,?2,?3,?4)",params![product.parse::<i64>().map_err(|_|rusqlite::Error::InvalidQuery)?,warehouse.parse::<i64>().map_err(|_|rusqlite::Error::InvalidQuery)?,b.quantity,b.value])?; }
    crate::sync::apply_stock_adjustments(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;
    fn setup()->(Connection,i64,i64,i64){let db=Connection::open_in_memory().unwrap();catalog::migrate(&db).unwrap();migrate(&db).unwrap();let w=catalog::save_warehouse(&db,None,"W","Kho").unwrap();let p=catalog::save_product(&db,None,"P","Ống","",None,None,Some(w),"mét").unwrap();let s=save_supplier(&db,None,"S","Nhà cung cấp bịa").unwrap();(db,w,p,s)}
    fn line(p:i64,w:i64,paid:i64,free:i64,value:i64,weight:i64)->PurchaseInputLine{PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:paid,free_quantity:free,goods_value:value,value_weight:weight}}
    #[test] fn purchase_updates_stock_average_and_supplier_payable(){let(mut db,w,p,s)=setup();create_purchase(&mut db,s,1,"value",0,0,0,vec![line(p,w,10_000,0,1_000_000,1_000_000)]).unwrap();create_purchase(&mut db,s,2,"value",0,0,0,vec![line(p,w,20_000,0,2_600_000,2_600_000)]).unwrap();assert_eq!(balance(&db,p,w).unwrap(),(30_000,3_600_000));assert_eq!(suppliers(&db).unwrap()[0].payable,3_600_000);}
    #[test] fn free_goods_and_immediate_payment_post_exact_totals(){let(mut db,w,p,s)=setup();let id=create_purchase(&mut db,s,1,"value",0,0,400_000,vec![line(p,w,10_000,1_000,1_000_000,1_000_000)]).unwrap();assert_eq!(balance(&db,p,w).unwrap(),(11_000,1_000_000));let purchase=purchases(&db).unwrap().into_iter().find(|x|x.id==id).unwrap();assert_eq!((purchase.total,purchase.paid),(1_000_000,400_000));assert_eq!(suppliers(&db).unwrap()[0].payable,600_000);}
    #[test] fn both_allocation_bases_sum_to_the_last_dong(){let(mut db,w,p,s)=setup();for basis in ["value","quantity"]{let id=create_purchase(&mut db,s,1,basis,17,5,0,vec![line(p,w,1_000,0,101,101),line(p,w,2_000,0,203,203),line(p,w,3_000,0,307,307)]).unwrap();let item=purchases(&db).unwrap().into_iter().find(|x|x.id==id).unwrap();assert_eq!(item.total,623);}}
    #[test] fn discounts_reduce_cost_and_negative_lines_are_rejected(){let(mut db,w,p,s)=setup();create_purchase(&mut db,s,1,"value",0,50,0,vec![line(p,w,1_000,0,100,100),line(p,w,1_000,0,100,100)]).unwrap();assert_eq!(balance(&db,p,w).unwrap().1,150);assert!(create_purchase(&mut db,s,2,"value",0,201,0,vec![line(p,w,1_000,0,100,100),line(p,w,1_000,0,100,100)]).is_err());}
    #[test] fn lines_can_post_to_default_and_overridden_warehouses(){let(mut db,w,p,s)=setup();let w2=catalog::save_warehouse(&db,None,"W2","Kho hai").unwrap();assert_eq!(catalog::resolve_default(&db,p).unwrap(),Some(w));create_purchase(&mut db,s,1,"quantity",0,0,0,vec![line(p,w,1_000,0,100,100),line(p,w2,2_000,0,300,200)]).unwrap();assert_eq!(balance(&db,p,w).unwrap(),(1_000,100));assert_eq!(balance(&db,p,w2).unwrap(),(2_000,300));}
    #[test] fn fractional_base_quantities_and_unit_conversion_are_exact(){let(mut db,w,p,s)=setup();assert_eq!(catalog::to_base_milli(1_000,3,1).unwrap(),3_000);create_purchase(&mut db,s,1,"quantity",0,0,0,vec![line(p,w,2_375,0,237_500,2_375)]).unwrap();assert_eq!(balance(&db,p,w).unwrap(),(2_375,237_500));}
    #[test] fn cancellation_keeps_original_and_appends_reversal(){let(mut db,w,p,s)=setup();let id=create_purchase(&mut db,s,1,"value",0,0,0,vec![line(p,w,10_000,1_000,1_000_000,1_000_000)]).unwrap();cancel_purchase(&mut db,id,2).unwrap();assert_eq!(balance(&db,p,w).unwrap(),(0,0));assert_eq!(purchases(&db).unwrap()[0].status,"cancelled");let n:i64=db.query_row("SELECT COUNT(*) FROM stock_entries",[],|r|r.get(0)).unwrap();assert_eq!(n,2);assert_eq!(suppliers(&db).unwrap()[0].payable,0);assert!(cancel_purchase(&mut db,id,3).is_err());}
    #[test] fn replenishment_replays_a_negative_balance_at_the_same_average(){let(mut db,w,p,s)=setup();create_purchase(&mut db,s,1,"value",0,0,0,vec![line(p,w,10_000,0,1_000_000,1_000_000)]).unwrap();let c=Connection::open_in_memory().unwrap();drop(c);let sale=LedgerEntry{document_time:2,document_id:"sale".into(),entry_id:"sale".into(),warehouse:w.to_string(),product:p.to_string(),kind:EventKind::Sale{quantity:12_000}};let r=cost::replay_ledger(&[LedgerEntry{document_time:1,document_id:"purchase".into(),entry_id:"1".into(),warehouse:w.to_string(),product:p.to_string(),kind:EventKind::Purchase{quantity:10_000,value:1_000_000}},sale,LedgerEntry{document_time:3,document_id:"buy".into(),entry_id:"buy".into(),warehouse:w.to_string(),product:p.to_string(),kind:EventKind::Purchase{quantity:10_000,value:1_000_000}}]).unwrap();assert_eq!((r.balances[&(w.to_string(),p.to_string())].quantity,r.balances[&(w.to_string(),p.to_string())].value),(8_000,800_000));let _=&mut db;}
    #[test] fn legacy_stock_ledger_upgrade_preserves_rows_and_accepts_sales(){let db=Connection::open_in_memory().unwrap();catalog::migrate(&db).unwrap();let w=catalog::save_warehouse(&db,None,"W","Kho").unwrap();let p=catalog::save_product(&db,None,"P","Hàng giả","",None,None,Some(w),"cái").unwrap();db.execute_batch("CREATE TABLE stock_entries(id INTEGER PRIMARY KEY,document_time INTEGER NOT NULL,document_id TEXT NOT NULL,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id),product_id INTEGER NOT NULL REFERENCES products(id),quantity_delta INTEGER NOT NULL,value_delta INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('purchase','reversal')));").unwrap();db.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(1,'1',?1,?2,1000,50000,'purchase')",params![w,p]).unwrap();migrate(&db).unwrap();let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='stock_entries'",[],|r|r.get(0)).unwrap();assert!(sql.contains("'sale'"));assert_eq!(db.query_row("SELECT COUNT(*) FROM stock_entries",[],|r|r.get::<_,i64>(0)).unwrap(),1);db.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(2,'sale:1',?1,?2,-100, -5000,'sale')",params![w,p]).unwrap();assert_eq!(db.query_row("SELECT COUNT(*) FROM stock_entries",[],|r|r.get::<_,i64>(0)).unwrap(),2);assert!(db.execute("UPDATE stock_entries SET value_delta=0 WHERE id=1",[]).is_err());}

}
