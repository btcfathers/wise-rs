//! Physical stocktake and deliberately small, CSV-only legacy import boundary.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Deserialize)]
pub struct StocktakeLine {
    pub product_id: i64,
    pub warehouse_id: i64,
    pub quantity_milli: i64,
    pub unit_cost: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct StocktakeResult {
    pub document_id: String,
    pub kind: String,
    pub adjustment_lines: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportRowError { pub row: usize, pub message: String }

#[derive(Clone, Debug, Serialize)]
pub struct ImportReport {
    pub batch_key: String,
    pub dry_run: bool,
    pub total_rows: usize,
    pub accepted_rows: usize,
    pub imported_rows: usize,
    pub skipped_rows: usize,
    pub already_imported: bool,
    pub errors: Vec<ImportRowError>,
}

pub fn migrate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS stocktake_documents(
            id INTEGER PRIMARY KEY, document_id TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL CHECK(kind IN('opening','periodic')),
            document_time INTEGER NOT NULL, reason TEXT NOT NULL,
            actor_user_id INTEGER REFERENCES app_users(id), actor_name TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'posted' CHECK(status='posted')
        );
        CREATE TABLE IF NOT EXISTS stocktake_lines(
            id INTEGER PRIMARY KEY, stocktake_id INTEGER NOT NULL REFERENCES stocktake_documents(id) ON DELETE RESTRICT,
            product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
            warehouse_id INTEGER NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,
            quantity_milli INTEGER NOT NULL CHECK(quantity_milli>=0), unit_cost INTEGER NOT NULL CHECK(unit_cost>=0),
            book_quantity_milli INTEGER NOT NULL, book_value INTEGER NOT NULL,
            quantity_delta INTEGER NOT NULL, value_delta INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS legacy_import_batches(
            batch_key TEXT PRIMARY KEY, import_type TEXT NOT NULL, csv_sha256 TEXT NOT NULL,
            imported_at INTEGER NOT NULL, imported_rows INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS customer_opening_entries(
            id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers(id) ON DELETE RESTRICT,
            amount INTEGER NOT NULL CHECK(amount>=0), import_key TEXT NOT NULL UNIQUE
        );
        CREATE TABLE IF NOT EXISTS supplier_opening_entries(
            id INTEGER PRIMARY KEY, supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,
            amount INTEGER NOT NULL CHECK(amount>=0), import_key TEXT NOT NULL UNIQUE
        );
        CREATE TRIGGER IF NOT EXISTS customer_opening_no_update BEFORE UPDATE ON customer_opening_entries BEGIN SELECT RAISE(ABORT,'customer opening ledger is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS customer_opening_no_delete BEFORE DELETE ON customer_opening_entries BEGIN SELECT RAISE(ABORT,'customer opening ledger is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS supplier_opening_no_update BEFORE UPDATE ON supplier_opening_entries BEGIN SELECT RAISE(ABORT,'supplier opening ledger is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS supplier_opening_no_delete BEFORE DELETE ON supplier_opening_entries BEGIN SELECT RAISE(ABORT,'supplier opening ledger is append-only'); END;
    ")?;
    Ok(())
}

fn error(message: impl Into<String>) -> rusqlite::Error { rusqlite::Error::InvalidParameterName(message.into()) }

fn total_value(quantity_milli: i64, unit_cost: i64) -> Result<i64, rusqlite::Error> {
    if quantity_milli < 0 || unit_cost < 0 { return Err(error("Số lượng và giá vốn không được âm.")); }
    let n = (quantity_milli as i128).checked_mul(unit_cost as i128).ok_or_else(|| error("Giá trị tồn bị tràn số."))?;
    if n % 1000 != 0 { return Err(error("Giá trị tồn phải là số đồng nguyên; không được làm tròn ngầm.")); }
    i64::try_from(n / 1000).map_err(|_| error("Giá trị tồn bị tràn số."))
}

fn actor(db: &Connection) -> rusqlite::Result<crate::governance::Actor> { crate::governance::current_actor(db) }

pub fn create_stocktake(db: &mut Connection, document_id: &str, kind: &str, document_time: i64, reason: &str, lines: Vec<StocktakeLine>) -> rusqlite::Result<StocktakeResult> {
    let tx=db.transaction()?;
    let result=create_stocktake_tx(&tx,document_id,kind,document_time,reason,lines)?;
    tx.commit()?; Ok(result)
}

pub(crate) fn create_stocktake_tx(tx: &rusqlite::Transaction<'_>, document_id: &str, kind: &str, document_time: i64, reason: &str, lines: Vec<StocktakeLine>) -> rusqlite::Result<StocktakeResult> {
    if document_id.trim().is_empty() || reason.trim().is_empty() || !matches!(kind, "opening" | "periodic") || lines.is_empty() {
        return Err(error("Kiểm kê cần mã phiếu, lý do, loại hợp lệ và ít nhất một dòng."));
    }
    let actor = actor(tx)?;
    if kind == "opening" { crate::governance::require_director_tx(tx)?; }
    crate::governance::guard_document_time_tx(&tx, document_time)?;
    if tx.query_row::<Option<i64>,_,_>("SELECT id FROM stocktake_documents WHERE document_id=?1", [document_id], |r| r.get(0)).optional()?.is_some() {
        return Err(error("Phiếu kiểm kê đã tồn tại; không ghi lặp."));
    }
    tx.execute("INSERT INTO stocktake_documents(document_id,kind,document_time,reason,actor_user_id,actor_name) VALUES(?1,?2,?3,?4,?5,?6)", params![document_id.trim(),kind,document_time,reason.trim(),actor.id,actor.name])?;
    let stocktake_id = tx.last_insert_rowid();
    let mut adjustment_lines = 0;
    for line in lines {
        if line.quantity_milli < 0 || line.unit_cost < 0 { return Err(error("Số lượng và giá vốn không được âm.")); }
        let exists: Option<i64> = tx.query_row("SELECT id FROM products WHERE id=?1 AND retired=0", [line.product_id], |r| r.get(0)).optional()?;
        if exists.is_none() { return Err(error("Mặt hàng không tồn tại hoặc đã ngừng dùng.")); }
        let exists: Option<i64> = tx.query_row("SELECT id FROM warehouses WHERE id=?1 AND retired=0", [line.warehouse_id], |r| r.get(0)).optional()?;
        if exists.is_none() { return Err(error("Kho không tồn tại hoặc đã ngừng dùng.")); }
        let counted_value = total_value(line.quantity_milli, line.unit_cost)?;
        let (book_quantity, book_value) = crate::purchasing::balance(&tx, line.product_id, line.warehouse_id)?;
        let (quantity_delta, value_delta) = if kind == "opening" {
            if book_quantity != 0 || book_value != 0 { return Err(error("Tồn đầu kỳ chỉ được ghi vào mặt hàng/kho chưa có số dư.")); }
            (line.quantity_milli, counted_value)
        } else { (line.quantity_milli - book_quantity, counted_value - book_value) };
        tx.execute("INSERT INTO stocktake_lines(stocktake_id,product_id,warehouse_id,quantity_milli,unit_cost,book_quantity_milli,book_value,quantity_delta,value_delta) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![stocktake_id,line.product_id,line.warehouse_id,line.quantity_milli,line.unit_cost,book_quantity,book_value,quantity_delta,value_delta])?;
        if kind == "opening" || quantity_delta != 0 || value_delta != 0 {
            tx.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![document_time,document_id.trim(),line.warehouse_id,line.product_id,quantity_delta,value_delta,if kind == "opening" { "opening" } else { "stocktake_adjustment" }])?;
            adjustment_lines += 1;
        }
    }
    crate::purchasing::rebuild_balances(&tx)?;
    crate::governance::audit_tx(&tx, if kind == "opening" { "create_opening_stocktake" } else { "create_stocktake_adjustment" }, "stocktake", document_id, &format!("{{\"lines\":{adjustment_lines}}}"))?;
    Ok(StocktakeResult { document_id: document_id.into(), kind: kind.into(), adjustment_lines })
}

fn sha256(value: &str) -> String { let mut h=Sha256::new(); h.update(value.as_bytes()); h.finalize().iter().map(|byte|format!("{byte:02x}")).collect() }

fn parse_csv(csv: &str) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let mut rows = Vec::new();
    for raw in csv.lines() {
        if raw.trim().is_empty() { continue; }
        let mut row=Vec::new(); let mut field=String::new(); let mut quoted=false; let mut chars=raw.chars().peekable();
        while let Some(c)=chars.next() { match c { '"' if quoted && chars.peek()==Some(&'"') => { field.push('"'); chars.next(); }, '"' => quoted=!quoted, ',' if !quoted => { row.push(field.clone()); field.clear(); }, _ => field.push(c) } }
        if quoted { return Err("CSV có dấu nháy chưa đóng.".into()); }
        row.push(field); rows.push(row);
    }
    if rows.is_empty() { return Err("CSV phải có dòng tiêu đề.".into()); }
    let headers=rows.remove(0).into_iter().map(|x|x.trim().to_string()).collect();
    Ok((headers,rows))
}

fn required_headers(kind: &str) -> Option<&'static [&'static str]> { match kind {
    "products"=>Some(&["code","name","base_unit"]), "customers"=>Some(&["code","name","kind"]),
    "suppliers"=>Some(&["code","name"]), "customer_debts"|"supplier_debts"=>Some(&["code","amount"]), _=>None,
} }

pub fn import_legacy_csv(db: &mut Connection, kind: &str, csv: &str, dry_run: bool, now: i64) -> rusqlite::Result<ImportReport> {
    let headers_expected=required_headers(kind).ok_or_else(||error("Loại nhập CSV không được hỗ trợ."))?;
    let (headers, rows)=parse_csv(csv).map_err(error)?;
    if headers.iter().map(String::as_str).collect::<Vec<_>>() != headers_expected { return Err(error(format!("Tiêu đề CSV phải là: {}.", headers_expected.join(",")))); }
    let batch_key=format!("{kind}:{}",sha256(csv));
    if !dry_run && db.query_row::<Option<i64>,_,_>("SELECT imported_rows FROM legacy_import_batches WHERE batch_key=?1", [&batch_key], |r| r.get(0)).optional()?.is_some() {
        return Ok(ImportReport{batch_key,dry_run:false,total_rows:rows.len(),accepted_rows:0,imported_rows:0,skipped_rows:rows.len(),already_imported:true,errors:Vec::new()});
    }
    let mut errors=Vec::new(); let mut valid=Vec::new(); let mut seen=std::collections::HashSet::new();
    for (index,row) in rows.iter().enumerate() { let row_no=index+2; let get=|i:usize|row.get(i).map(|s|s.trim()).unwrap_or(""); let raw_code=get(0); let code=if kind=="customers" && raw_code=="0" {"WALK-IN"} else {raw_code};
        let mut problem=None;
        if code.is_empty(){problem=Some("Thiếu mã.".into())} else if !seen.insert(code.to_string()) && !(kind=="customers" && code=="WALK-IN") {problem=Some("Trùng mã trong file.".into())}
        if problem.is_none() && matches!(kind,"products"|"customers"|"suppliers") && get(1).is_empty(){problem=Some("Thiếu tên.".into())}
        if problem.is_none() && kind=="customers" && !matches!(get(2),"dealer"|"retail"){problem=Some("Loại khách phải là dealer hoặc retail.".into())}
        if problem.is_none() && matches!(kind,"customer_debts"|"supplier_debts") {match get(1).parse::<i64>(){Ok(value) if value>=0=>{}, _=>problem=Some("Công nợ phải là số đồng nguyên không âm.".into())}}
        if let Some(message)=problem {errors.push(ImportRowError{row:row_no,message});} else {valid.push((row_no,row.clone()));}
    }
    let mut report=ImportReport{batch_key:batch_key.clone(),dry_run,total_rows:rows.len(),accepted_rows:valid.len(),imported_rows:0,skipped_rows:0,already_imported:false,errors};
    if dry_run { return Ok(report); }
    let mut tx=db.transaction()?;
    for (row_no,row) in valid { let mut savepoint=tx.savepoint()?; let result={ let db=&savepoint; (||->rusqlite::Result<()> { let get=|i:usize|row.get(i).map(|s|s.trim()).unwrap_or(""); let code=if kind=="customers"&&get(0)=="0"{"WALK-IN"}else{get(0)};
        match kind { "products"=>{db.execute("INSERT INTO products(code,name) VALUES(?1,?2)",params![code,get(1)])?;let id=db.last_insert_rowid();db.execute("INSERT INTO product_units(product_id,name,numerator,denominator,is_base) VALUES(?1,?2,1,1,1)",params![id,get(2)])?;},
        "customers"=>{if code!="WALK-IN"{db.execute("INSERT INTO customers(code,name,kind) VALUES(?1,?2,?3)",params![code,get(1),get(2)])?;}},
        "suppliers"=>{db.execute("INSERT INTO suppliers(code,name) VALUES(?1,?2)",params![code,get(1)])?;},
        "customer_debts"=>{let id:i64=db.query_row("SELECT id FROM customers WHERE code=?1",[code],|r|r.get(0))?;db.execute("INSERT INTO customer_opening_entries(customer_id,amount,import_key) VALUES(?1,?2,?3)",params![id,get(1).parse::<i64>().map_err(|_|error("Công nợ không hợp lệ."))?,format!("{batch_key}:{row_no}")])?;},
        "supplier_debts"=>{let id:i64=db.query_row("SELECT id FROM suppliers WHERE code=?1",[code],|r|r.get(0))?;db.execute("INSERT INTO supplier_opening_entries(supplier_id,amount,import_key) VALUES(?1,?2,?3)",params![id,get(1).parse::<i64>().map_err(|_|error("Công nợ không hợp lệ."))?,format!("{batch_key}:{row_no}")])?;}, _=>unreachable!() } Ok(()) })() };
        match result { Ok(())=>{savepoint.commit()?;report.imported_rows+=1;}, Err(e)=>{savepoint.rollback()?;report.skipped_rows+=1;report.errors.push(ImportRowError{row:row_no,message:e.to_string()});} }
    }
    tx.execute("INSERT INTO legacy_import_batches(batch_key,import_type,csv_sha256,imported_at,imported_rows) VALUES(?1,?2,?3,?4,?5)",params![batch_key,kind,sha256(csv),now,report.imported_rows])?;
    tx.commit()?; Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*; use crate::{catalog,purchasing,sales};
    fn db()->Connection{let d=Connection::open_in_memory().unwrap();crate::governance::migrate(&d).unwrap();catalog::migrate(&d).unwrap();purchasing::migrate(&d).unwrap();sales::migrate(&d).unwrap();migrate(&d).unwrap();d}
    #[test] fn dry_run_reports_missing_duplicate_and_negative_without_writing(){let mut d=db();let csv="code,amount\n0001,100\n0001,200\n,-3";let report=import_legacy_csv(&mut d,"customer_debts",csv,true,1).unwrap();assert_eq!((report.accepted_rows,report.errors.len()),(1,2));assert_eq!(d.query_row::<i64,_,_>("SELECT COUNT(*) FROM legacy_import_batches",[],|r|r.get(0)).unwrap(),0);}
    #[test] fn csv_dry_run_reports_rows_without_writing_and_real_import_is_partial_and_idempotent(){let mut d=db();let csv="code,name,kind\n0007,Khách giả,retail\n,Thiếu mã,retail\n0007,Trùng giả,retail\n0008,Âm giả,retail";let dry=import_legacy_csv(&mut d,"customers",csv,true,1).unwrap();assert_eq!((dry.accepted_rows,dry.errors.len()),(2,2));assert_eq!(d.query_row::<i64,_,_>("SELECT COUNT(*) FROM customers",[],|r|r.get(0)).unwrap(),1);let real=import_legacy_csv(&mut d,"customers",csv,false,2).unwrap();assert_eq!((real.imported_rows,real.skipped_rows),(2,0));assert!(crate::sales::customers(&d).unwrap().iter().any(|c|c.code=="0007"));let again=import_legacy_csv(&mut d,"customers",csv,false,3).unwrap();assert!(again.already_imported);assert_eq!(d.query_row::<i64,_,_>("SELECT COUNT(*) FROM customers WHERE code='0007'",[],|r|r.get(0)).unwrap(),1);}
    #[test] fn leading_zero_codes_walk_in_and_debts_are_exact(){let mut d=db();let products="code,name,base_unit\n00127,Ống giả,mét";import_legacy_csv(&mut d,"products",products,false,1).unwrap();import_legacy_csv(&mut d,"customers","code,name,kind\n0,Khách lẻ,retail\n0002,Khách giả,dealer",false,1).unwrap();import_legacy_csv(&mut d,"suppliers","code,name\n0009,NCC giả",false,1).unwrap();import_legacy_csv(&mut d,"customer_debts","code,amount\n0002,123456",false,2).unwrap();import_legacy_csv(&mut d,"supplier_debts","code,amount\n0009,654321",false,2).unwrap();let c=crate::sales::customers(&d).unwrap();assert!(c.iter().any(|x|x.code=="0002"&&x.receivable==123456));assert!(c.iter().any(|x|x.code=="WALK-IN"));assert!(crate::purchasing::suppliers(&d).unwrap().iter().any(|x|x.code=="0009"&&x.payable==654321));}
    #[test] fn opening_and_periodic_stocktake_append_ledger_and_preserve_old_rows(){let mut d=db();let w=catalog::save_warehouse(&d,None,"W","Kho giả").unwrap();let p=catalog::save_product(&d,None,"001","Hàng giả","",None,None,Some(w),"cái").unwrap();let opening=create_stocktake(&mut d,"ST-OPEN","opening",10,"Tồn đầu kỳ giả",vec![StocktakeLine{product_id:p,warehouse_id:w,quantity_milli:2_000,unit_cost:50_000}]).unwrap();assert_eq!(opening.adjustment_lines,1);assert_eq!(purchasing::balance(&d,p,w).unwrap(),(2_000,100_000));let old:i64=d.query_row("SELECT COUNT(*) FROM stock_entries",[],|r|r.get(0)).unwrap();create_stocktake(&mut d,"ST-CHECK","periodic",20,"Kiểm kê giả",vec![StocktakeLine{product_id:p,warehouse_id:w,quantity_milli:1_500,unit_cost:60_000}]).unwrap();assert_eq!(purchasing::balance(&d,p,w).unwrap(),(1_500,90_000));assert_eq!(d.query_row::<i64,_,_>("SELECT COUNT(*) FROM stock_entries",[],|r|r.get(0)).unwrap(),old+1);assert_eq!(d.query_row::<String,_,_>("SELECT kind FROM stock_entries WHERE document_id='ST-OPEN'",[],|r|r.get(0)).unwrap(),"opening");}
}
