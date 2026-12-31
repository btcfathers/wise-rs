//! Append-only warehouse transfers, returns, and warranty serial history.
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use crate::{cost, purchasing};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TransferLine { pub product_id:i64, pub source_warehouse_id:i64, pub receiving_warehouse_id:i64, pub quantity_milli:i64 }
#[derive(Clone, Debug, Serialize)]
pub struct Transfer { pub id:i64, pub document_time:i64, pub freight:i64, pub status:String, pub lines:Vec<TransferLine> }
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReturnLine { pub product_id:i64, pub warehouse_id:i64, pub quantity_milli:i64, pub original_sale_line_id:Option<i64>, pub damaged:bool }
#[derive(Clone, Debug, Serialize)]
pub struct WarrantySerial { pub serial:String, pub product_code:String, pub status:String, pub warehouse_code:Option<String>, pub sale_id:Option<i64>, pub customer_name:Option<String>, pub sale_time:Option<i64> }

pub fn migrate(db:&Connection)->rusqlite::Result<()> {
 db.execute_batch("PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS transfers(id INTEGER PRIMARY KEY,global_id TEXT UNIQUE,document_time INTEGER NOT NULL,freight INTEGER NOT NULL CHECK(freight>=0),status TEXT NOT NULL CHECK(status IN('awaiting_receipt','received','cancelled')));
 CREATE TABLE IF NOT EXISTS transfer_lines(id INTEGER PRIMARY KEY,transfer_id INTEGER NOT NULL REFERENCES transfers(id) ON DELETE RESTRICT,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,source_warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,receiving_warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,transit_warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),carrying_value INTEGER NOT NULL CHECK(carrying_value>=0),freight_value INTEGER NOT NULL CHECK(freight_value>=0));
 CREATE TABLE IF NOT EXISTS returns(id INTEGER PRIMARY KEY,global_id TEXT UNIQUE,document_time INTEGER NOT NULL,customer_id INTEGER REFERENCES customers(id) ON DELETE RESTRICT,kind TEXT NOT NULL CHECK(kind IN('customer','surplus')),status TEXT NOT NULL CHECK(status IN('posted','cancelled')));
 CREATE TABLE IF NOT EXISTS return_lines(id INTEGER PRIMARY KEY,return_id INTEGER NOT NULL REFERENCES returns(id) ON DELETE RESTRICT,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,quantity_milli INTEGER NOT NULL CHECK(quantity_milli>0),value INTEGER NOT NULL CHECK(value>=0),original_sale_line_id INTEGER REFERENCES sale_lines(id) ON DELETE RESTRICT,damaged INTEGER NOT NULL CHECK(damaged IN(0,1)),sale_amount INTEGER NOT NULL DEFAULT 0 CHECK(sale_amount>=0),debt_reduction INTEGER NOT NULL DEFAULT 0 CHECK(debt_reduction>=0),refund_payable INTEGER NOT NULL DEFAULT 0 CHECK(refund_payable>=0));
 CREATE TABLE IF NOT EXISTS warranty_serials(serial TEXT PRIMARY KEY,product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,warehouse_id INTEGER REFERENCES warehouses(id) ON DELETE RESTRICT,status TEXT NOT NULL CHECK(status IN('available','sold','returned','cancelled')),sale_id INTEGER REFERENCES sales(id) ON DELETE RESTRICT,customer_id INTEGER REFERENCES customers(id) ON DELETE RESTRICT,sale_time INTEGER,created_at INTEGER NOT NULL);
 CREATE TRIGGER IF NOT EXISTS transfer_lines_no_update BEFORE UPDATE ON transfer_lines BEGIN SELECT RAISE(ABORT,'transfer lines are immutable'); END;
 CREATE TRIGGER IF NOT EXISTS transfer_lines_no_delete BEFORE DELETE ON transfer_lines BEGIN SELECT RAISE(ABORT,'transfer lines are immutable'); END;
 DROP TRIGGER IF EXISTS return_lines_no_update;
 CREATE TRIGGER IF NOT EXISTS return_lines_no_delete BEFORE DELETE ON return_lines BEGIN SELECT RAISE(ABORT,'return lines are immutable'); END;
 CREATE TRIGGER IF NOT EXISTS warranty_serial_no_delete BEFORE DELETE ON warranty_serials BEGIN SELECT RAISE(ABORT,'warranty serial history is immutable'); END;
 CREATE TRIGGER IF NOT EXISTS warranty_serial_identity_immutable BEFORE UPDATE OF serial,product_id,created_at ON warranty_serials BEGIN SELECT RAISE(ABORT,'warranty serial identity is immutable'); END;")?;
 let mut columns=std::collections::HashSet::new();
 let mut st=db.prepare("PRAGMA table_info(return_lines)")?;
 for row in st.query_map([],|r|r.get::<_,String>(1))? { columns.insert(row?); }
 for (name,definition) in [("sale_amount","INTEGER NOT NULL DEFAULT 0 CHECK(sale_amount>=0)"),("debt_reduction","INTEGER NOT NULL DEFAULT 0 CHECK(debt_reduction>=0)"),("refund_payable","INTEGER NOT NULL DEFAULT 0 CHECK(refund_payable>=0)")] {
  if !columns.contains(name) { db.execute(&format!("ALTER TABLE return_lines ADD COLUMN {name} {definition}"),[])?; }
 }
 // Backfill old traceable lines. Do not synthesize historical debt entries:
 // old payment state cannot establish whether the customer is owed a refund.
 let mut st=db.prepare("SELECT rl.id,rl.quantity_milli,sl.base_quantity,sl.line_total FROM return_lines rl JOIN sale_lines sl ON sl.id=rl.original_sale_line_id WHERE rl.sale_amount=0 AND rl.original_sale_line_id IS NOT NULL ORDER BY rl.original_sale_line_id,rl.id")?;
 let rows=st.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?; drop(st);
 for (id,q,base,total) in rows { if base>0 { let amount=i64::try_from((total as i128*q as i128+base as i128/2)/base as i128).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(0,total))?; db.execute("UPDATE return_lines SET sale_amount=?1 WHERE id=?2",params![amount,id])?; } }
 db.execute_batch("CREATE TRIGGER IF NOT EXISTS return_lines_no_update BEFORE UPDATE ON return_lines BEGIN SELECT RAISE(ABORT,'return lines are immutable'); END;")?;
 Ok(())
}

fn post(tx:&Transaction<'_>,time:i64,doc:&str,warehouse:i64,product:i64,q:i64,v:i64,kind:&str)->rusqlite::Result<()> {
 tx.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![time,doc,warehouse,product,q,v,kind])?; Ok(())
}
fn transit_warehouse(tx:&Transaction<'_>,global:&str)->rusqlite::Result<i64>{let code=format!("__TRANSIT_{}",global.chars().filter(|c|c.is_ascii_alphanumeric()).take(32).collect::<String>());let id:Option<i64>=tx.query_row("SELECT id FROM warehouses WHERE code=?1",[&code],|r|r.get(0)).optional()?;if let Some(id)=id{return Ok(id)}tx.execute("INSERT INTO warehouses(code,name,retired) VALUES(?1,?2,1)",params![code,format!("Đang chuyển {global}")])?;Ok(tx.last_insert_rowid())}

pub fn create_transfer_tx(tx:&Transaction<'_>,global:&str,time:i64,freight:i64,lines:Vec<TransferLine>)->rusqlite::Result<i64>{
 crate::governance::guard_document_time_tx(tx,time)?;
 if lines.is_empty()||freight<0{return Err(rusqlite::Error::InvalidParameterName("Phiếu chuyển cần dòng hàng và phí không âm.".into()))}
 let mut weights=Vec::new();let mut values=Vec::new();let mut seen=std::collections::HashSet::new();
 for l in &lines { if l.quantity_milli<=0||l.source_warehouse_id==l.receiving_warehouse_id||!seen.insert((l.product_id,l.source_warehouse_id)){return Err(rusqlite::Error::InvalidParameterName("Dòng chuyển không hợp lệ hoặc trùng mặt hàng/kho xuất.".into()))}let (q,v)=purchasing::balance(tx,l.product_id,l.source_warehouse_id)?;if q<l.quantity_milli||q<=0{return Err(rusqlite::Error::InvalidParameterName("Tồn kho xuất không đủ để chuyển.".into()))}let take=if q==l.quantity_milli{v}else{i64::try_from((v as i128*l.quantity_milli as i128+q as i128/2)/q as i128).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(0,v))?};weights.push(l.quantity_milli as u64);values.push(take);}
 let fees=cost::largest_remainder(freight,&weights).map_err(|e|rusqlite::Error::InvalidParameterName(format!("Không phân bổ được phí chuyển: {e:?}")))?;
 tx.execute("INSERT INTO transfers(global_id,document_time,freight,status) VALUES(?1,?2,?3,'awaiting_receipt')",params![global,time,freight])?;let id=tx.last_insert_rowid();
 for (i,l) in lines.iter().enumerate(){let tw=transit_warehouse(tx,global)?;tx.execute("INSERT INTO transfer_lines(transfer_id,product_id,source_warehouse_id,receiving_warehouse_id,transit_warehouse_id,quantity_milli,carrying_value,freight_value) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",params![id,l.product_id,l.source_warehouse_id,l.receiving_warehouse_id,tw,l.quantity_milli,values[i],fees[i]])?;post(tx,time,global,l.source_warehouse_id,l.product_id,-l.quantity_milli,-values[i],"transfer")?;post(tx,time,global,tw,l.product_id,l.quantity_milli,values[i],"transfer")?;}
 purchasing::rebuild_balances(tx)?;crate::governance::audit_tx(tx,"create","transfer",&id.to_string(),"{}")?;Ok(id)
}
pub fn create_transfer(db:&mut Connection,global:&str,time:i64,freight:i64,lines:Vec<TransferLine>)->rusqlite::Result<i64>{let tx=db.transaction()?;let id=create_transfer_tx(&tx,global,time,freight,lines)?;tx.commit()?;Ok(id)}
pub fn confirm_receipt_tx(tx:&Transaction<'_>,id:i64,time:i64)->rusqlite::Result<()>{crate::governance::guard_document_time_tx(tx,time)?;let status:String=tx.query_row("SELECT status FROM transfers WHERE id=?1",[id],|r|r.get(0))?;if status!="awaiting_receipt"{return Err(rusqlite::Error::InvalidParameterName("Phiếu chuyển không ở trạng thái chờ nhận.".into()))}let mut s=tx.prepare("SELECT product_id,receiving_warehouse_id,transit_warehouse_id,quantity_milli,carrying_value,freight_value FROM transfer_lines WHERE transfer_id=?1 ORDER BY id")?;let rows=s.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;drop(s);for(p,d,t,q,v,f)in rows{post(tx,time,&format!("transfer:{id}:receipt"),t,p,-q,-v,"transfer_receipt")?;post(tx,time,&format!("transfer:{id}:receipt"),d,p,q,v.checked_add(f).ok_or(rusqlite::Error::IntegralValueOutOfRange(0,v))?,"transfer_receipt")?;}tx.execute("UPDATE transfers SET status='received' WHERE id=?1",[id])?;purchasing::rebuild_balances(tx)?;crate::governance::audit_tx(tx,"confirm_receipt","transfer",&id.to_string(),"{}")}
pub fn confirm_receipt(db:&mut Connection,id:i64,time:i64)->rusqlite::Result<()>{let tx=db.transaction()?;confirm_receipt_tx(&tx,id,time)?;tx.commit()}
pub fn cancel_transfer_tx(tx:&Transaction<'_>,id:i64,time:i64)->rusqlite::Result<()>{crate::governance::require_director_tx(tx)?;crate::governance::guard_correction_tx(tx,"transfer",id,time)?;let status:String=tx.query_row("SELECT status FROM transfers WHERE id=?1",[id],|r|r.get(0))?;if status=="cancelled"{return Err(rusqlite::Error::InvalidParameterName("Phiếu chuyển đã hủy.".into()))}let mut s=tx.prepare("SELECT product_id,source_warehouse_id,receiving_warehouse_id,transit_warehouse_id,quantity_milli,carrying_value,freight_value FROM transfer_lines WHERE transfer_id=?1 ORDER BY id")?;let rows=s.query_map([id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?,r.get::<_,i64>(6)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;drop(s);for(p,src,dst,t,q,v,f)in rows{if status=="awaiting_receipt"{post(tx,time,&format!("transfer:{id}:cancel"),t,p,-q,-v,"reversal")?;post(tx,time,&format!("transfer:{id}:cancel"),src,p,q,v,"reversal")?;}else{post(tx,time,&format!("transfer:{id}:cancel"),dst,p,-q,-v-f,"reversal")?;post(tx,time,&format!("transfer:{id}:cancel"),src,p,q,v,"reversal")?;}}tx.execute("UPDATE transfers SET status='cancelled' WHERE id=?1",[id])?;purchasing::rebuild_balances(tx)?;crate::governance::audit_tx(tx,"cancel","transfer",&id.to_string(),"{}")}
pub fn cancel_transfer(db:&mut Connection,id:i64,time:i64)->rusqlite::Result<()> {crate::sync::cancel_transfer_and_enqueue(db,id,time)}

pub fn create_return_tx(tx:&Transaction<'_>,global:&str,time:i64,customer:Option<i64>,kind:&str,lines:Vec<ReturnLine>)->rusqlite::Result<i64>{
 if lines.is_empty()||!matches!(kind,"customer"|"surplus"){return Err(rusqlite::Error::InvalidParameterName("Phiếu trả cần dòng hàng hợp lệ.".into()))}
 crate::governance::guard_document_time_tx(tx,time)?;
 // Track owed once per original sale, so multiple lines in this document do not
 // each claim the same outstanding debt.
 let mut owed_by_sale=std::collections::HashMap::<i64,i64>::new();
 tx.execute("INSERT INTO returns(global_id,document_time,customer_id,kind,status) VALUES(?1,?2,?3,?4,'posted')",params![global,time,customer,kind])?;
 let id=tx.last_insert_rowid(); let mut effective_customer=customer;
 for l in lines {
  if l.quantity_milli<=0{return Err(rusqlite::Error::InvalidParameterName("Số lượng trả phải lớn hơn 0.".into()))}
  let target=if l.damaged{let base:String=tx.query_row("SELECT code FROM warehouses WHERE id=?1",[l.warehouse_id],|r|r.get(0))?;let code=format!("{}-LOI",base);tx.execute("INSERT OR IGNORE INTO warehouses(code,name,retired) VALUES(?1,?2,1)",params![code,format!("Hàng lỗi - {base}")])?;tx.query_row("SELECT id FROM warehouses WHERE code=?1",[code],|r|r.get(0))?}else{l.warehouse_id};
  let (value,sale_amount,debt_reduction,refund_payable)=if let Some(line_id)=l.original_sale_line_id{
   let (p,base,cost_value,line_total,sale_id,sale_status,sale_customer):(i64,i64,i64,i64,i64,String,i64)=tx.query_row("SELECT sl.product_id,sl.base_quantity,sl.cost_value,sl.line_total,s.id,s.status,s.customer_id FROM sale_lines sl JOIN sales s ON s.id=sl.sale_id WHERE sl.id=?1",[line_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))?;
   if p!=l.product_id||base<=0||sale_status!="posted"{return Err(rusqlite::Error::InvalidParameterName("Dòng trả không khớp phiếu bán gốc hoặc phiếu đã hủy.".into()))}
   if effective_customer.is_some_and(|c|c!=sale_customer){return Err(rusqlite::Error::InvalidParameterName("Khách trả không khớp khách của phiếu bán gốc.".into()))} effective_customer=Some(sale_customer);
   let (already_q,already_cost,already_sales):(i64,i64,i64)=tx.query_row("SELECT COALESCE(SUM(rl.quantity_milli),0),COALESCE(SUM(rl.value),0),COALESCE(SUM(rl.sale_amount),0) FROM return_lines rl JOIN returns r ON r.id=rl.return_id WHERE rl.original_sale_line_id=?1 AND r.status='posted'",[line_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
   if already_q.checked_add(l.quantity_milli).is_none_or(|q|q>base){return Err(rusqlite::Error::InvalidParameterName("Số lượng trả vượt lượng bán còn được trả.".into()))}
   let rq=base-already_q; let remaining_cost=cost_value-already_cost; let remaining_sales=line_total-already_sales;
   let value=if l.quantity_milli==rq{remaining_cost}else{i64::try_from((remaining_cost as i128*l.quantity_milli as i128+rq as i128/2)/rq as i128).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(0,cost_value))?};
   let sale_amount=if l.quantity_milli==rq{remaining_sales}else{i64::try_from((remaining_sales as i128*l.quantity_milli as i128+rq as i128/2)/rq as i128).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(0,line_total))?};
   let owed=if let Some(v)=owed_by_sale.get(&sale_id){*v}else{let v:i64=tx.query_row("SELECT COALESCE((SELECT SUM(amount) FROM customer_entries WHERE sale_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_payment_entries WHERE sale_id=?1),0)",[sale_id],|r|r.get(0))?;v.max(0)};
   let reduction=sale_amount.min(owed); owed_by_sale.insert(sale_id,owed-reduction);
   (value,sale_amount,reduction,sale_amount-reduction)
  }else{
   let(q,v)=purchasing::balance(tx,l.product_id,l.warehouse_id)?;if q<=0{return Err(rusqlite::Error::InvalidParameterName("Không có giá vốn bình quân hiện tại cho hàng trả không truy được phiếu gốc.".into()))}
   (i64::try_from((v as i128*l.quantity_milli as i128+q as i128/2)/q as i128).map_err(|_|rusqlite::Error::IntegralValueOutOfRange(0,v))?,0,0,0)
  };
  tx.execute("INSERT INTO return_lines(return_id,product_id,warehouse_id,quantity_milli,value,original_sale_line_id,damaged,sale_amount,debt_reduction,refund_payable) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![id,l.product_id,target,l.quantity_milli,value,l.original_sale_line_id,l.damaged as i64,sale_amount,debt_reduction,refund_payable])?;
  post(tx,time,global,target,l.product_id,l.quantity_milli,value,"return")?;
  if let Some(line_id)=l.original_sale_line_id {let sale_id:i64=tx.query_row("SELECT sale_id FROM sale_lines WHERE id=?1",[line_id],|r|r.get(0))?;tx.execute("INSERT INTO customer_entries(customer_id,sale_id,amount,kind) VALUES(?1,?2,?3,'reversal')",params![effective_customer.unwrap(),sale_id,-sale_amount])?;}
 }
 tx.execute("UPDATE returns SET customer_id=?1 WHERE id=?2",params![effective_customer,id])?;
 purchasing::rebuild_balances(tx)?;crate::governance::audit_tx(tx,"create","return",&id.to_string(),"{}")?;Ok(id)
}
pub fn create_return(db:&mut Connection,global:&str,time:i64,customer:Option<i64>,kind:&str,lines:Vec<ReturnLine>)->rusqlite::Result<i64>{let tx=db.transaction()?;let id=create_return_tx(&tx,global,time,customer,kind,lines)?;tx.commit()?;Ok(id)}

pub fn register_serial(db:&Connection,serial:&str,product:i64,warehouse:i64,time:i64)->rusqlite::Result<()>{if serial.trim().is_empty(){return Err(rusqlite::Error::InvalidParameterName("Serial không được để trống.".into()))}db.execute("INSERT INTO warranty_serials(serial,product_id,warehouse_id,status,created_at) VALUES(?1,?2,?3,'available',?4)",params![serial.trim(),product,warehouse,time])?;Ok(())}
pub fn sell_serial(db:&Connection,serial:&str,sale_id:i64,customer:i64,time:i64)->rusqlite::Result<()>{let valid:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM warranty_serials ws JOIN sale_lines sl ON sl.product_id=ws.product_id AND sl.warehouse_id=ws.warehouse_id WHERE ws.serial=?1 AND ws.status='available' AND sl.sale_id=?2)",[serial.trim(),&sale_id.to_string()],|r|r.get(0))?;if !valid{return Err(rusqlite::Error::InvalidParameterName("Serial chưa sẵn sàng hoặc mặt hàng/kho không khớp phiếu bán.".into()))}let customer_matches:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sales WHERE id=?1 AND customer_id=?2 AND status='posted')",params![sale_id,customer],|r|r.get(0))?;if !customer_matches{return Err(rusqlite::Error::InvalidParameterName("Khách không khớp phiếu bán.".into()))}let n=db.execute("UPDATE warranty_serials SET status='sold',sale_id=?1,customer_id=?2,sale_time=?3 WHERE serial=?4 AND status='available'",params![sale_id,customer,time,serial.trim()])?;if n==0{return Err(rusqlite::Error::InvalidParameterName("Serial không tồn tại hoặc không còn ở trạng thái có thể bán.".into()))}Ok(())}
pub fn lookup_serial(db:&Connection,serial:&str)->rusqlite::Result<Option<WarrantySerial>>{db.query_row("SELECT ws.serial,p.code,ws.status,w.code,ws.sale_id,c.name,ws.sale_time FROM warranty_serials ws JOIN products p ON p.id=ws.product_id LEFT JOIN warehouses w ON w.id=ws.warehouse_id LEFT JOIN customers c ON c.id=ws.customer_id WHERE ws.serial=?1",[serial.trim()],|r|Ok(WarrantySerial{serial:r.get(0)?,product_code:r.get(1)?,status:r.get(2)?,warehouse_code:r.get(3)?,sale_id:r.get(4)?,customer_name:r.get(5)?,sale_time:r.get(6)?})).optional()}

#[cfg(test)] mod tests {
 use super::*; use crate::{catalog,purchasing,sales};
 fn db()->(Connection,i64,i64,i64,i64){let d=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();catalog::migrate(&d).unwrap();purchasing::migrate(&d).unwrap();sales::migrate(&d).unwrap();crate::sync::migrate(&d).unwrap();migrate(&d).unwrap();let a=catalog::save_warehouse(&d,None,"A","Kho A giả").unwrap();let b=catalog::save_warehouse(&d,None,"B","Kho B giả").unwrap();let p=catalog::save_product(&d,None,"P","Hàng giả","",None,None,Some(a),"cái").unwrap();let u=catalog::units(&d,p).unwrap()[0].id;let sup=purchasing::save_supplier(&d,None,"S","NCC giả").unwrap();let mut d=d;purchasing::create_purchase(&mut d,sup,1,"quantity",0,0,0,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:a,paid_quantity:10_000,free_quantity:0,goods_value:1_000_003,value_weight:1_000_003}]).unwrap();(d,a,b,p,u)}
 #[test]fn transfer_keeps_transit_visible_adds_exact_freight_and_cancel_reverses(){let(mut d,a,b,p,_)=db();let id=create_transfer(&mut d,"g1",2,7,vec![TransferLine{product_id:p,source_warehouse_id:a,receiving_warehouse_id:b,quantity_milli:4_000}]).unwrap();assert_eq!(purchasing::balance(&d,p,a).unwrap(),(6_000,600_002));let transit:i64=d.query_row("SELECT SUM(quantity) FROM stock_balances WHERE product_id=?1 AND warehouse_id=(SELECT transit_warehouse_id FROM transfer_lines WHERE transfer_id=?2)",params![p,id],|r|r.get(0)).unwrap();assert_eq!(transit,4_000);confirm_receipt(&mut d,id,3).unwrap();assert_eq!(purchasing::balance(&d,p,a).unwrap().1+purchasing::balance(&d,p,b).unwrap().1,1_000_010);assert_eq!(purchasing::balance(&d,p,b).unwrap(),(4_000,400_008));let id2=create_transfer(&mut d,"g2",4,0,vec![TransferLine{product_id:p,source_warehouse_id:a,receiving_warehouse_id:b,quantity_milli:1_000}]).unwrap();cancel_transfer(&mut d,id2,5).unwrap();assert_eq!(purchasing::balance(&d,p,a).unwrap(),(6_000,600_002));assert_eq!(list_transfers(&d).unwrap().iter().find(|x|x.id==id2).unwrap().status,"cancelled");}
 #[test]fn returns_trace_exact_cost_or_use_average_and_damage_is_separate(){let(mut d,a,_b,p,u)=db();let sale=sales::create_sale(&mut d,1,"retail",2,0,0,vec![sales::SaleInputLine{product_id:p,warehouse_id:a,unit_id:u,quantity_milli:2_000,unit_price:1_000}]).unwrap();let line:i64=d.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale],|r|r.get(0)).unwrap();let original:i64=d.query_row("SELECT cost_value FROM sale_lines WHERE id=?1",[line],|r|r.get(0)).unwrap();create_return(&mut d,"r1",3,Some(1),"customer",vec![ReturnLine{product_id:p,warehouse_id:a,quantity_milli:1_000,original_sale_line_id:Some(line),damaged:false}]).unwrap();assert_eq!(purchasing::balance(&d,p,a).unwrap().1,1_000_003-original+(original+1)/2);create_return(&mut d,"r2",4,Some(1),"customer",vec![ReturnLine{product_id:p,warehouse_id:a,quantity_milli:1_000,original_sale_line_id:None,damaged:false}]).unwrap();let bad_before=purchasing::balance(&d,p,a).unwrap();create_return(&mut d,"r3",5,Some(1),"customer",vec![ReturnLine{product_id:p,warehouse_id:a,quantity_milli:500,original_sale_line_id:None,damaged:true}]).unwrap();let bad:i64=d.query_row("SELECT warehouse_id FROM return_lines WHERE return_id=(SELECT MAX(id) FROM returns)",[],|r|r.get(0)).unwrap();assert_eq!(purchasing::balance(&d,p,bad).unwrap().0,500);assert_eq!(purchasing::balance(&d,p,a).unwrap().0,bad_before.0);}
 #[test]fn warranty_serial_is_unique_and_lookup_returns_sale_customer_date(){let(d,a,_b,p,_u)=db();register_serial(&d,"SERIAL-X",p,a,1).unwrap();assert!(register_serial(&d,"SERIAL-X",p,a,2).is_err());d.execute("INSERT INTO sales(customer_id,tier,document_time,subtotal,discount,total,paid,status) VALUES(1,'retail',8,0,0,0,0,'posted')",[]).unwrap();let sale=d.last_insert_rowid();d.execute("INSERT INTO sale_lines(sale_id,product_id,warehouse_id,unit_name,quantity_milli,base_quantity,unit_price,line_total,cost_value,below_cost,negative_stock) VALUES(?1,?2,?3,'cái',1000,1000,0,0,0,0,0)",params![sale,p,a]).unwrap();sell_serial(&d,"SERIAL-X",sale,1,8).unwrap();let s=lookup_serial(&d,"SERIAL-X").unwrap().unwrap();assert_eq!((s.sale_id,s.customer_name.as_deref(),s.sale_time),(Some(1),Some("Khách lẻ vãng lai"),Some(8)));}
 #[test]fn serial_sale_rejects_product_mismatch(){let(d,a,_b,p,_u)=db();let other=catalog::save_product(&d,None,"P2","Hàng giả 2","",None,None,Some(a),"cái").unwrap();register_serial(&d,"SERIAL-P",p,a,1).unwrap();d.execute("INSERT INTO sales(customer_id,tier,document_time,subtotal,discount,total,paid,status) VALUES(1,'retail',8,0,0,0,0,'posted')",[]).unwrap();let sale=d.last_insert_rowid();d.execute("INSERT INTO sale_lines(sale_id,product_id,warehouse_id,unit_name,quantity_milli,base_quantity,unit_price,line_total,cost_value,below_cost,negative_stock) VALUES(?1,?2,?3,'cái',1000,1000,0,0,0,0,0)",params![sale,other,a]).unwrap();assert!(sell_serial(&d,"SERIAL-P",sale,1,8).is_err());assert_eq!(lookup_serial(&d,"SERIAL-P").unwrap().unwrap().status,"available");}
 #[test]fn serial_sale_rejects_warehouse_mismatch(){let(d,a,b,p,_u)=db();register_serial(&d,"SERIAL-W",p,a,1).unwrap();d.execute("INSERT INTO sales(customer_id,tier,document_time,subtotal,discount,total,paid,status) VALUES(1,'retail',8,0,0,0,0,'posted')",[]).unwrap();let sale=d.last_insert_rowid();d.execute("INSERT INTO sale_lines(sale_id,product_id,warehouse_id,unit_name,quantity_milli,base_quantity,unit_price,line_total,cost_value,below_cost,negative_stock) VALUES(?1,?2,?3,'cái',1000,1000,0,0,0,0,0)",params![sale,p,b]).unwrap();assert!(sell_serial(&d,"SERIAL-W",sale,1,8).is_err());assert_eq!(lookup_serial(&d,"SERIAL-W").unwrap().unwrap().status,"available");}
 #[test]fn duplicate_sync_transfer_and_return_are_idempotent_and_offline_queue_persists(){let(d,_a,_b,_p,_u)=db();let doc=crate::sync::QueuedDocument{global_id:"G".into(),printed_number:"BH-A-1".into(),device_id:"LOCAL".into(),document_type:"transfer".into(),payload:serde_json::json!({}),document_time:1};crate::sync::enqueue(&d,&doc,true).unwrap();assert!(crate::sync::post_json("127.0.0.1:1".parse().unwrap(),"/api/v1/sync/push","{}").is_err());assert_eq!(crate::sync::pending(&d).unwrap().len(),1);assert!(crate::sync::enqueue(&d,&doc,true).is_err());}
 #[test]fn transfer_and_receipt_push_are_idempotent_and_confirmation_is_explicit(){let(mut server,swp,_swb,_sproduct,_)=db();server.execute("UPDATE sync_state SET value='SERVER' WHERE key='device_id'",[]).unwrap();let(mut client,ca,cb,cp,_)=db();client.execute("UPDATE sync_state SET value='CLIENT' WHERE key='device_id'",[]).unwrap();let code=crate::sync::create_pairing_code(&server,100).unwrap();let token=crate::sync::pair_device(&server,&code,"CLIENT","Local director","director",101).unwrap();crate::sync::store_device_token(&client,&token).unwrap();let id=crate::sync::create_transfer_and_enqueue(&mut client,2,9,vec![TransferLine{product_id:cp,source_warehouse_id:ca,receiving_warehouse_id:cb,quantity_milli:2_000}]).unwrap();let doc=crate::sync::pending(&client).unwrap();assert_eq!(list_transfers(&client).unwrap()[0].status,"awaiting_receipt");assert_eq!(purchasing::balance(&client,cp,ca).unwrap().0,8_000);let req=crate::sync::PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token:token.clone(),documents:doc.clone()};assert!(crate::sync::apply_push(&mut server,&req,200).unwrap().acks[0].accepted);assert!(crate::sync::apply_push(&mut server,&req,201).unwrap().acks[0].already_present);assert_eq!(server.query_row("SELECT COUNT(*) FROM transfers",[],|r|r.get::<_,i64>(0)).unwrap(),1);assert_eq!(purchasing::balance(&server,swp,crate::catalog::products(&server).unwrap()[0].id).unwrap().0,8_000);assert_eq!(crate::sync::pending(&client).unwrap().len(),1);crate::sync::confirm_transfer_receipt_and_enqueue(&mut client,id,3).unwrap();let receipt=crate::sync::pending(&client).unwrap().into_iter().find(|d|d.document_type=="transfer_receipt").unwrap();let rr=crate::sync::PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token,documents:vec![receipt.clone()]};assert!(crate::sync::apply_push(&mut server,&rr,202).unwrap().acks[0].accepted);assert!(crate::sync::apply_push(&mut server,&rr,203).unwrap().acks[0].already_present);let t=crate::sync::pull_snapshot(&server,204).unwrap();assert!(t.confirmations.iter().any(|(g,c)|g==&doc[0].global_id&&c=="confirmed"));assert_eq!(purchasing::balance(&server,crate::catalog::products(&server).unwrap()[0].id,crate::catalog::warehouses(&server).unwrap().iter().find(|w|w.code=="B").unwrap().id).unwrap().0,2_000);}
 #[test]fn duplicate_return_sync_restores_traceable_sale_cost_once(){let(mut server,_a,_b,_p,_u)=db();server.execute("UPDATE sync_state SET value='SERVER' WHERE key='device_id'",[]).unwrap();let(mut client,ca,_cb,cp,cu)=db();client.execute("UPDATE sync_state SET value='CLIENT' WHERE key='device_id'",[]).unwrap();let code=crate::sync::create_pairing_code(&server,100).unwrap();let token=crate::sync::pair_device(&server,&code,"CLIENT","Local director","director",101).unwrap();crate::sync::store_device_token(&client,&token).unwrap();let sale=crate::sync::create_sale_and_enqueue(&mut client,1,"retail",2,0,0,vec![sales::SaleInputLine{product_id:cp,warehouse_id:ca,unit_id:cu,quantity_milli:1_000,unit_price:1_000}]).unwrap();let sale_line:i64=client.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale],|r|r.get(0)).unwrap();crate::sync::create_return_and_enqueue(&mut client,3,Some(1),"customer",vec![ReturnLine{product_id:cp,warehouse_id:ca,quantity_milli:1_000,original_sale_line_id:Some(sale_line),damaged:false}]).unwrap();let docs=crate::sync::pending(&client).unwrap();let req=crate::sync::PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:"CLIENT".into(),token,documents:docs.clone()};let response=crate::sync::apply_push(&mut server,&req,200).unwrap();assert!(response.acks.iter().all(|a|a.accepted),"{response:?}");let dup=crate::sync::apply_push(&mut server,&req,201).unwrap();assert!(dup.acks.iter().all(|a|a.already_present));assert_eq!(server.query_row("SELECT COUNT(*) FROM returns",[],|r|r.get::<_,i64>(0)).unwrap(),1);let server_p=crate::catalog::products(&server).unwrap()[0].id;let server_a=crate::catalog::warehouses(&server).unwrap().iter().find(|w|w.code=="A").unwrap().id;assert_eq!(purchasing::balance(&server,server_p,server_a).unwrap(),(10_000,1_000_003));}
 // ---- Gate 3 (mục 2/14): trả hàng quy đổi 1 cuộn = 100m, giá 1.000.000đ ----
 fn gate3_db() -> (Connection, i64, i64, i64, i64) {
  let mut d = Connection::open_in_memory().unwrap();
  crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
  catalog::migrate(&d).unwrap(); purchasing::migrate(&d).unwrap(); sales::migrate(&d).unwrap();
  crate::sync::migrate(&d).unwrap(); migrate(&d).unwrap(); crate::ledgers::migrate(&d).unwrap();
  let w = catalog::save_warehouse(&d, None, "W", "Kho giả").unwrap();
  // Đơn vị gốc là mét; 1 cuộn = 100 mét. Giá bán 10.000đ/mét => 1 cuộn = 1.000.000đ.
  let product = catalog::save_product(&d, None, "DAY-GIA", "Dây giả", "", None, None, Some(w), "mét").unwrap();
  let cuon = catalog::add_unit(&d, product, "cuộn", 100, 1, false).unwrap();
  let supplier = purchasing::save_supplier(&d, None, "S", "Nhà cung cấp giả").unwrap();
  // Nhập đúng 100m, giá vốn 600.000đ (6.000đ/mét).
  purchasing::create_purchase(&mut d, supplier, 1, "value", 0, 0, 0,
   vec![purchasing::PurchaseInputLine{product_id:product, warehouse_id:w, paid_quantity:100_000, free_quantity:0, goods_value:600_000, value_weight:600_000}]).unwrap();
  (d, w, product, cuon, supplier)
 }
 fn gate3_sale(d: &mut Connection, w: i64, product: i64, cuon: i64, paid: i64) -> (i64, i64) {
  let sale = sales::create_sale(d, 1, "retail", 10, 0, paid,
   vec![sales::SaleInputLine{product_id:product, warehouse_id:w, unit_id:cuon, quantity_milli:1_000, unit_price:10_000}]).unwrap();
  let line: i64 = d.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale], |r| r.get(0)).unwrap();
  (sale, line)
 }
 fn gate3_return(d: &mut Connection, global: &str, time: i64, w: i64, product: i64, line: i64, metres_milli: i64) {
  create_return(d, global, time, Some(1), "customer",
   vec![ReturnLine{product_id:product, warehouse_id:w, quantity_milli:metres_milli, original_sale_line_id:Some(line), damaged:false}]).unwrap();
 }

 #[test]
 fn gate3_partial_return_20m_then_rest_reverses_revenue_debt_stock_cost_exactly() {
  let (mut d, w, product, cuon, _s) = gate3_db();
  let (sale, line) = gate3_sale(&mut d, w, product, cuon, 0);
  let sold = sales::list_sales(&d).unwrap().into_iter().find(|s| s.id == sale).unwrap();
  assert_eq!((sold.total, sold.lines[0].quantity_milli, sold.lines[0].base_quantity, sold.lines[0].cost_value),
             (1_000_000, 1_000, 100_000, 600_000));
  assert_eq!(purchasing::balance(&d, product, w).unwrap(), (0, 0));
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 1_000_000);

  // Trả 20m = 20%: doanh thu và nợ giảm đúng 200.000đ, tồn hoàn 20m, giá vốn hoàn 120.000đ.
  gate3_return(&mut d, "gate3-ret-20", 20, w, product, line, 20_000);
  assert_eq!(purchasing::balance(&d, product, w).unwrap(), (20_000, 120_000), "hoàn tồn 20m và 20% giá vốn gốc");
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 800_000, "nợ giảm đúng 200.000đ");
  let profit = crate::ledgers::profit_for_period(&d, 0, 100).unwrap();
  assert_eq!((profit.revenue, profit.returns, profit.cost_of_goods, profit.profit),
             (1_000_000, 200_000, 480_000, 320_000), "doanh thu trả hàng và giá vốn thuần phải theo mét gốc");
  let revenue = crate::reports::revenue_by_product(&d, 0, 100).unwrap();
  assert_eq!((revenue[0].revenue, revenue[0].returns, revenue[0].net_revenue), (1_000_000, 200_000, 800_000));
  assert_eq!(sales::list_sales(&d).unwrap().into_iter().find(|s| s.id == sale).unwrap().receivable, 800_000);
  // Lịch sử append-only: phiếu bán gốc và bút toán gốc còn nguyên.
  assert_eq!(d.query_row("SELECT COUNT(*) FROM sales WHERE id=?1 AND status='posted'", [sale], |r| r.get::<_, i64>(0)).unwrap(), 1);
  assert_eq!(d.query_row("SELECT COUNT(*) FROM stock_entries WHERE kind='sale'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
  assert_eq!(d.query_row("SELECT COUNT(*) FROM stock_entries WHERE kind='return'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);

  // Trả nốt 80m: doanh thu thuần, nợ, giá vốn thuần về 0; tồn/giá trị kho về đúng trước bán.
  gate3_return(&mut d, "gate3-ret-80", 21, w, product, line, 80_000);
  assert_eq!(purchasing::balance(&d, product, w).unwrap(), (100_000, 600_000));
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 0);
  let profit = crate::ledgers::profit_for_period(&d, 0, 100).unwrap();
  assert_eq!((profit.revenue, profit.returns, profit.cost_of_goods, profit.profit), (1_000_000, 1_000_000, 0, 0));
  let revenue = crate::reports::revenue_by_product(&d, 0, 100).unwrap();
  assert_eq!(revenue[0].net_revenue, 0);
  assert_eq!(sales::list_sales(&d).unwrap().into_iter().find(|s| s.id == sale).unwrap().receivable, 0);
  // Trả vượt lượng đã bán bị chặn, không ghi thêm.
  assert!(create_return(&mut d, "gate3-ret-over", 22, Some(1), "customer",
   vec![ReturnLine{product_id:product, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:Some(line), damaged:false}]).is_err());
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 0);
 }

 #[test]
 fn gate3_paid_in_full_return_records_refund_payable_not_silent_negative_debt() {
  let (mut d, w, product, cuon, _s) = gate3_db();
  let (sale, line) = gate3_sale(&mut d, w, product, cuon, 1_000_000);
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 0);
  gate3_return(&mut d, "gate3-ret-paid", 20, w, product, line, 20_000);
  // Phải hoàn lại đúng 200.000đ, ghi bút toán rõ ràng; nợ phải thu của phiếu = 0, không âm lặng lẽ.
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), -200_000, "số phải hoàn lại khách");
  assert_eq!(sales::list_sales(&d).unwrap().into_iter().find(|s| s.id == sale).unwrap().receivable, 0);
  let reversal: i64 = d.query_row(
   "SELECT COALESCE(SUM(amount),0) FROM customer_entries WHERE sale_id=?1 AND kind='reversal'", [sale], |r| r.get(0)).unwrap();
  assert_eq!(reversal, -200_000, "bút toán đảo trả hàng phải ghi rõ, append-only");
  let ageing_total: i64 = crate::ledgers::customer_ageing(&d, 1, 20).unwrap().iter().map(|b| b.amount).sum();
  assert_eq!(ageing_total, 0, "phải hoàn lại không được hiện thành nợ quá hạn");
  assert_eq!(purchasing::balance(&d, product, w).unwrap(), (20_000, 120_000));
  let profit = crate::ledgers::profit_for_period(&d, 0, 100).unwrap();
  assert_eq!((profit.returns, profit.cost_of_goods), (200_000, 480_000));
  // Không thu thêm tiền trên phiếu đã trả đủ + đã trả hàng (Gate 1 giữ nguyên).
  assert!(crate::ledgers::create_customer_payment(&mut d, "gate3-pay-after", sale, 21, 1).is_err());
 }

 #[test]
 fn gate3_return_wrong_customer_is_rejected_without_side_effects() {
  let (mut d, w, product, cuon, _s) = gate3_db();
  let (_sale, line) = gate3_sale(&mut d, w, product, cuon, 0);
  let other = sales::save_customer(&d, None, "KH-GIA-2", "Khách giả 2", "retail").unwrap();
  assert!(create_return(&mut d, "gate3-ret-wrong", 20, Some(other), "customer",
   vec![ReturnLine{product_id:product, warehouse_id:w, quantity_milli:20_000, original_sale_line_id:Some(line), damaged:false}]).is_err(),
   "trả hàng truy được phiếu gốc phải đúng khách của phiếu gốc");
  assert_eq!(purchasing::balance(&d, product, w).unwrap(), (0, 0));
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 1_000_000);
  assert_eq!(d.query_row("SELECT COUNT(*) FROM returns", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
 }

 #[test]
 fn gate3_synced_return_reverses_server_debt_stock_cost_once() {
  let (mut server, sw, sp, _sc, _ss) = gate3_db();
  let (mut client, cw, cp, ccuon, _cs) = gate3_db();
  client.execute("UPDATE sync_state SET value='CLIENT-GATE3' WHERE key='device_id'", []).unwrap();
  let code = crate::sync::create_pairing_code(&server, 100).unwrap();
  let token = crate::sync::pair_device(&server, &code, "CLIENT-GATE3","Local director","director",101).unwrap();
  let sale = crate::sync::create_sale_and_enqueue(&mut client, 1, "retail", 10, 0, 0,
   vec![sales::SaleInputLine{product_id:cp, warehouse_id:cw, unit_id:ccuon, quantity_milli:1_000, unit_price:10_000}]).unwrap();
  let line: i64 = client.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale], |r| r.get(0)).unwrap();
  crate::sync::create_return_and_enqueue(&mut client, 20, Some(1), "customer",
   vec![ReturnLine{product_id:cp, warehouse_id:cw, quantity_milli:20_000, original_sale_line_id:Some(line), damaged:false}]).unwrap();
  let docs = crate::sync::pending(&client).unwrap();
  for _ in 0..2 {
   let resp = crate::sync::apply_push(&mut server, &crate::sync::PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version: crate::sync::PROTOCOL_VERSION, device_id: "CLIENT-GATE3".into(),
    token: token.clone(), documents: docs.clone()}, 200).unwrap();
   assert!(resp.acks.iter().all(|a| a.accepted), "đẩy phiếu bán + trả hàng phải được nhận");
  }
  assert_eq!(crate::ledgers::customer_balance(&server, 1).unwrap(), 800_000, "server nợ giảm đúng 200.000đ, đẩy lại không đảo hai lần");
  assert_eq!(purchasing::balance(&server, sp, sw).unwrap(), (20_000, 120_000));
  let profit = crate::ledgers::profit_for_period(&server, 0, 100).unwrap();
  assert_eq!((profit.returns, profit.cost_of_goods), (200_000, 480_000));
 }

 #[test]
 fn gate3_refund_payable_and_debt_reduction_are_stored_for_paid_and_unpaid_sales() {
  let (mut paid, w, p, u, _) = gate3_db();
  let (_sale, line) = gate3_sale(&mut paid, w, p, u, 1_000_000);
  gate3_return(&mut paid, "gate3-paid-ledger", 20, w, p, line, 20_000);
  assert_eq!(crate::ledgers::customer_refund_payable(&paid, 1).unwrap(), 200_000);
  assert_eq!(paid.query_row("SELECT debt_reduction FROM return_lines", [], |r|r.get::<_,i64>(0)).unwrap(), 0);
  assert_eq!(paid.query_row("SELECT refund_payable FROM return_lines", [], |r|r.get::<_,i64>(0)).unwrap(), 200_000);

  let (mut unpaid, w, p, u, _) = gate3_db();
  let (_sale, line) = gate3_sale(&mut unpaid, w, p, u, 0);
  gate3_return(&mut unpaid, "gate3-unpaid-ledger", 20, w, p, line, 20_000);
  assert_eq!(crate::ledgers::customer_refund_payable(&unpaid, 1).unwrap(), 0);
  assert_eq!(unpaid.query_row("SELECT debt_reduction FROM return_lines", [], |r|r.get::<_,i64>(0)).unwrap(), 200_000);
  assert_eq!(unpaid.query_row("SELECT refund_payable FROM return_lines", [], |r|r.get::<_,i64>(0)).unwrap(), 0);
 }

 #[test]
 fn gate3_warehouse_report_uses_stored_return_amount_and_legacy_migration_keeps_rows() {
  let (mut d, w, p, u, _) = gate3_db();
  let (_sale, line) = gate3_sale(&mut d, w, p, u, 0);
  gate3_return(&mut d, "gate3-report-migration", 20, w, p, line, 20_000);
  let row=crate::reports::revenue_by_industry(&d,0,100).unwrap().remove(0);
  assert_eq!((row.revenue,row.returns,row.net_revenue),(1_000_000,200_000,800_000));
  d.execute_batch("DROP TRIGGER return_lines_no_update; ALTER TABLE return_lines DROP COLUMN sale_amount; ALTER TABLE return_lines DROP COLUMN debt_reduction; ALTER TABLE return_lines DROP COLUMN refund_payable;").unwrap();
  migrate(&d).unwrap();
  assert_eq!(d.query_row("SELECT sale_amount FROM return_lines",[],|r|r.get::<_,i64>(0)).unwrap(),200_000);
  assert_eq!(d.query_row("SELECT COUNT(*) FROM return_lines",[],|r|r.get::<_,i64>(0)).unwrap(),1);
  assert_eq!(d.query_row("SELECT COUNT(*) FROM customer_entries WHERE kind='reversal'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
 }
 #[test]
 fn gate3_cancel_or_replace_sale_with_dependent_return_is_blocked() {
  let (mut d, w, p, u, _) = gate3_db();
  let (sale, line) = gate3_sale(&mut d, w, p, u, 0);
  gate3_return(&mut d, "gate3-ret-before-cancel", 20, w, p, line, 20_000);
  assert_eq!(purchasing::balance(&d, p, w).unwrap(), (20_000, 120_000));
  assert!(sales::cancel_sale(&mut d, sale, 21).is_err(), "hủy phiếu gốc sau trả hàng phải bị chặn");
  assert!(sales::replace_sale(&mut d, sale, 1, "retail", 22, 0, 0,
   vec![sales::SaleInputLine{product_id:p, warehouse_id:w, unit_id:u, quantity_milli:1_000, unit_price:10_000}]).is_err(),
   "thay thế phiếu gốc sau trả hàng phải bị chặn");
  assert_eq!(purchasing::balance(&d, p, w).unwrap(), (20_000, 120_000), "tồn không được cộng thừa thành 120m");
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 800_000);
  assert_eq!(sales::list_sales(&d).unwrap().into_iter().find(|s| s.id == sale).unwrap().status, "posted");
 }

 #[test]
 fn gate3_refund_payable_follows_ledger_after_payment_cancellation() {
  let (mut d, w, p, u, _) = gate3_db();
  let (sale, line) = gate3_sale(&mut d, w, p, u, 0);
  let payment = crate::ledgers::create_customer_payment(&mut d, "gate3-pay-full", sale, 11, 1_000_000).unwrap();
  gate3_return(&mut d, "gate3-ret-refund", 20, w, p, line, 20_000);
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), -200_000);
  assert_eq!(crate::ledgers::customer_refund_payable(&d, 1).unwrap(), 200_000);
  crate::ledgers::cancel_customer_payment(&mut d, payment).unwrap();
  assert_eq!(crate::ledgers::customer_balance(&d, 1).unwrap(), 800_000, "hủy phiếu thu thì nợ phải thu lại 800k");
  assert_eq!(crate::ledgers::customer_refund_payable(&d, 1).unwrap(), 0, "không còn phải hoàn khi đã thành nợ phải thu");
 }

 #[test]
 fn gate3_reports_two_periods_and_surplus_return_reconcile_with_ledger() {
  let (mut d, w, p, u, _) = gate3_db();
  let (_sale, line) = gate3_sale(&mut d, w, p, u, 0);
  gate3_return(&mut d, "gate3-ret-next-period", 150, w, p, line, 20_000);
  create_return(&mut d, "gate3-surplus", 160, None, "surplus",
   vec![ReturnLine{product_id:p, warehouse_id:w, quantity_milli:10_000, original_sale_line_id:None, damaged:false}]).unwrap();
  let rows = crate::reports::revenue_by_product(&d, 100, 200).unwrap();
  assert_eq!(rows.len(), 1, "kỳ chỉ có trả hàng vẫn phải có dòng báo cáo");
  assert_eq!((rows[0].revenue, rows[0].returns, rows[0].net_revenue, rows[0].returned_quantity_milli),
             (0, 200_000, -200_000, 30_000));
  let industry = crate::reports::revenue_by_industry(&d, 100, 200).unwrap();
  assert_eq!(industry.iter().map(|r| r.returns).sum::<i64>(), 200_000);
  let profit = crate::ledgers::profit_for_period(&d, 100, 200).unwrap();
  assert_eq!((profit.revenue, profit.returns, profit.cost_of_goods, profit.profit),
             (0, 200_000, -120_000, -80_000), "hàng dư không gắn phiếu bán không được trừ giá vốn");
  assert_eq!(rows.iter().map(|r| r.returns).sum::<i64>(), profit.returns, "tổng báo cáo khớp sổ lợi nhuận");
  let first = crate::ledgers::profit_for_period(&d, 0, 100).unwrap();
  assert_eq!((first.revenue, first.returns, first.cost_of_goods), (1_000_000, 0, 600_000));
 }

}

pub fn list_transfers(db:&Connection)->rusqlite::Result<Vec<Transfer>>{let mut s=db.prepare("SELECT id,document_time,freight,status FROM transfers ORDER BY id")?;let hs=s.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;hs.into_iter().map(|(id,time,freight,status)|{let mut q=db.prepare("SELECT product_id,source_warehouse_id,receiving_warehouse_id,quantity_milli FROM transfer_lines WHERE transfer_id=?1 ORDER BY id")?;let lines=q.query_map([id],|r|Ok(TransferLine{product_id:r.get(0)?,source_warehouse_id:r.get(1)?,receiving_warehouse_id:r.get(2)?,quantity_milli:r.get(3)?}))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(Transfer{id,document_time:time,freight,status,lines})}).collect()}
