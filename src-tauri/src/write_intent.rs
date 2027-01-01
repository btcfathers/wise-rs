//! Durable local intent receipts. The outer scope owns both the receipt and posting;
//! existing business transactions become nested savepoints without an early commit.
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{ops::Deref, sync::atomic::{AtomicU64, Ordering}};

pub struct Scope<'a> { db: &'a Connection, name: Option<String>, finished: bool }
pub fn scope(db: &Connection) -> rusqlite::Result<Scope<'_>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = if db.is_autocommit() { None } else { Some(format!("wise_atomic_{}", NEXT.fetch_add(1, Ordering::Relaxed))) };
    db.execute_batch(&name.as_ref().map(|n|format!("SAVEPOINT {n}")).unwrap_or_else(||"BEGIN IMMEDIATE".into()))?;
    Ok(Scope { db, name, finished:false })
}
/// A preview needs a consistent snapshot without acquiring a write reservation.
pub fn read_scope(db:&Connection)->rusqlite::Result<Scope<'_>> {
    if !db.is_autocommit(){return scope(db);}
    db.execute_batch("BEGIN DEFERRED")?;
    Ok(Scope {db,name:None,finished:false})
}
impl Deref for Scope<'_> { type Target=Connection; fn deref(&self)->&Connection { self.db } }
impl Scope<'_> {
    pub fn savepoint(&mut self)->rusqlite::Result<Scope<'_>> { scope(self.db) }
    pub fn commit(mut self)->rusqlite::Result<()> {
        self.db.execute_batch(&self.name.as_ref().map(|n|format!("RELEASE {n}")).unwrap_or_else(||"COMMIT".into()))?;
        self.finished=true; Ok(())
    }
    pub fn rollback(&mut self)->rusqlite::Result<()> {
        self.db.execute_batch(&self.name.as_ref().map(|n|format!("ROLLBACK TO {n}; RELEASE {n}")).unwrap_or_else(||"ROLLBACK".into()))?;
        self.finished=true; Ok(())
    }
}
impl Drop for Scope<'_> { fn drop(&mut self) { if !self.finished { let _=self.rollback(); } } }

pub fn migrate(db:&Connection)->rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS write_intents(
      intent_id TEXT PRIMARY KEY NOT NULL,command TEXT NOT NULL,content_json TEXT NOT NULL,
      result_json TEXT,error TEXT,voucher_code TEXT NOT NULL);
      CREATE TRIGGER IF NOT EXISTS write_intents_no_update BEFORE UPDATE ON write_intents BEGIN SELECT RAISE(ABORT,'immutable write intent'); END;
      CREATE TRIGGER IF NOT EXISTS write_intents_no_delete BEFORE DELETE ON write_intents BEGIN SELECT RAISE(ABORT,'immutable write intent'); END;
      CREATE TABLE IF NOT EXISTS write_context(id INTEGER PRIMARY KEY CHECK(id=1),device TEXT NOT NULL,dataset TEXT NOT NULL,session TEXT NOT NULL);
      INSERT OR IGNORE INTO write_context VALUES(1,lower(hex(randomblob(16))),lower(hex(randomblob(16))),lower(hex(randomblob(16))));")?;
    let columns=db.prepare("PRAGMA table_info(write_intents)")?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (name,definition) in [("scope_digest","TEXT NOT NULL DEFAULT ''"),("outcome","TEXT NOT NULL DEFAULT 'posted'"),("request_id","INTEGER")] {
        if !columns.iter().any(|c|c==name) { db.execute_batch(&format!("ALTER TABLE write_intents ADD COLUMN {name} {definition}"))?; }
    }
    db.execute_batch("CREATE TABLE IF NOT EXISTS write_scope_owners(scope_digest TEXT PRIMARY KEY,principal TEXT NOT NULL,device TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS write_intent_holds(intent_id TEXT PRIMARY KEY,scope_digest TEXT NOT NULL,command TEXT NOT NULL,content_json TEXT,created_at INTEGER NOT NULL DEFAULT(unixepoch()));
      CREATE TABLE IF NOT EXISTS write_intent_reviews(intent_id TEXT PRIMARY KEY,reviewed_by TEXT NOT NULL,note TEXT NOT NULL,reviewed_at INTEGER NOT NULL DEFAULT(unixepoch()));
      CREATE TABLE IF NOT EXISTS write_intent_legacy_recoveries(intent_id TEXT PRIMARY KEY,content_json TEXT NOT NULL,recovered_by TEXT NOT NULL,note TEXT NOT NULL,created_at INTEGER NOT NULL DEFAULT(unixepoch()));")?;
    let owners=db.prepare("PRAGMA table_info(write_scope_owners)")?.query_map([],|r|r.get::<_,String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !owners.iter().any(|c|c=="dataset") {
        db.execute_batch("ALTER TABLE write_scope_owners ADD COLUMN dataset TEXT NOT NULL DEFAULT ''")?;
    }
    for table in ["write_scope_owners","write_intent_holds","write_intent_reviews","write_intent_legacy_recoveries"] {
        for action in ["UPDATE","DELETE"] {
            db.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS {table}_no_{action} BEFORE {action} ON {table} BEGIN SELECT RAISE(ABORT,'immutable recovery evidence'); END;"))?;
        }
    }
    Ok(())
}

fn digest(bytes:&[u8])->String { Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect() }

pub const SCOPE_MESSAGE:&str="Giao dịch đang chờ thuộc hồ sơ, phiên đăng nhập, máy hoặc bộ dữ liệu khác. Không tự gửi lại; hãy kiểm tra giao dịch gốc.";
pub fn current_scope(db:&Connection)->rusqlite::Result<String> {
    let actor=crate::governance::authenticated_actor(db)?;
    let context:(String,String,String)=db.query_row("SELECT device,dataset,session FROM write_context WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let device:Option<String>=db.query_row("SELECT value FROM sync_state WHERE key='device_id'",[],|r|r.get(0)).optional()?;
    let canonical=serde_json::json!([actor.id,actor.role,actor.machine_id,context,device]).to_string();
    Ok(digest(canonical.as_bytes()))
}
pub fn authorize_scope(db:&Connection,expected:&str)->rusqlite::Result<()> {
    if expected!=current_scope(db)? {return Err(rusqlite::Error::InvalidParameterName(SCOPE_MESSAGE.into()));} Ok(())
}

#[derive(Debug)]
pub struct PendingApproval { pub request_id:i64 }
impl std::fmt::Display for PendingApproval {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {f.write_str("Đã gửi yêu cầu sửa/hủy; chờ Giám đốc duyệt.")}
}
impl std::error::Error for PendingApproval {}
pub const PENDING_MESSAGE:&str="Đã gửi yêu cầu · Chờ Giám đốc duyệt; chưa hủy phiếu/chưa đổi sổ.";
#[derive(Debug,Serialize,serde::Deserialize,PartialEq)]
#[serde(rename_all="snake_case")]
pub enum Outcome { Posted, PendingApproval, Rejected, Uncertain }
fn failure(outcome:Outcome,message:&str,request_id:Option<i64>)->String {
    serde_json::json!({"outcome":outcome,"message":message,"request_id":request_id}).to_string()
}

#[derive(Debug,Serialize)]
pub struct Receipt { pub intent_id:String, pub command:String, pub result:Value, pub error:Option<String>, pub voucher_code:String, pub outcome:Outcome, pub request_id:Option<i64> }
pub fn lookup(db:&Connection,id:&str,expected_scope:&str)->rusqlite::Result<Option<Receipt>> {
    authorize_scope(db,expected_scope)?;
    let stored:Option<String>=db.query_row("SELECT scope_digest FROM write_intents WHERE intent_id=?1",[id],|r|r.get(0)).optional()?;
    if stored.as_deref().is_some_and(|s|s!=expected_scope){return Err(rusqlite::Error::InvalidParameterName(SCOPE_MESSAGE.into()));}
    db.query_row("SELECT command,result_json,error,voucher_code,outcome,request_id FROM write_intents WHERE intent_id=?1 AND scope_digest=?2",params![id,expected_scope],|r| {
        let encoded:Option<String>=r.get(1)?;
        Ok(Receipt{intent_id:id.into(),command:r.get(0)?,result:encoded.and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(Value::Null),error:r.get(2)?,voucher_code:r.get(3)?,outcome:{let name:String=r.get(4)?; if r.get::<_,Option<String>>(2)?.is_some() && name=="posted" {Outcome::Uncertain} else {serde_json::from_value(Value::String(name)).unwrap_or(Outcome::Uncertain)}},request_id:r.get(5)?})
    }).optional()
}
pub fn execute<T:Serialize>(db:&Connection,id:&str,expected_scope:&str,command:&str,content:&Value,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<Value,String> {
    execute_inner(db,id,expected_scope,command,content,f).map_err(|error| {
        if serde_json::from_str::<Value>(&error).ok().is_some_and(|v|serde_json::from_value::<Outcome>(v["outcome"].clone()).is_ok()) {error}
        else {failure(Outcome::Uncertain,&error,None)}
    })
}
fn execute_inner<T:Serialize>(db:&Connection,id:&str,expected_scope:&str,command:&str,content:&Value,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<Value,String> {
    if !valid_id(id) {
        return Err("Mã ý định ghi không hợp lệ; cần mã ổn định trước khi gửi.".into());
    }
    migrate(db).map_err(|e|e.to_string())?;
    let tx=scope(db).map_err(|e|e.to_string())?;
    authorize_scope(&tx,expected_scope).map_err(|e|e.to_string())?;
    register_current_scope(&tx).map_err(|e|e.to_string())?;
    let held:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_holds WHERE intent_id=?1)",[id],|r|r.get(0)).map_err(|e|e.to_string())?;
    if held {return Err(HOLD_MESSAGE.into());}
    // Canonical JSON has sorted object keys. Receipts retain a digest, never the raw payload.
    let legacy_content=legacy_fingerprint(command,content).map_err(|e|e.to_string())?;
    let content=receipt_fingerprint(content);
    // A legacy NULL hold is an ID tombstone, never authority to stop a whole command.
    // Director-attested original content can narrow it without editing old evidence.
    let equivalent:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_holds h LEFT JOIN write_intent_legacy_recoveries l ON l.intent_id=h.intent_id WHERE h.command=?1 AND (h.content_json=?2 OR h.content_json=?3 OR l.content_json=?2 OR l.content_json=?3) AND NOT EXISTS(SELECT 1 FROM write_intent_reviews r WHERE r.intent_id=h.intent_id))",params![command,content,legacy_content],|r|r.get(0)).map_err(|e|e.to_string())?;
    if equivalent {return Err(HOLD_MESSAGE.into());}
    let prior:Option<(String,String)>=tx.query_row("SELECT command,content_json FROM write_intents WHERE intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?;
    if let Some((old_command,old_content))=prior {
        if old_command!=command || old_content!=content {return Err("Xung đột: cùng mã ý định ghi nhưng nội dung khác. Tra cứu chứng từ gốc trước khi tiếp tục.".into());}
        let receipt=lookup(&tx,id,expected_scope).map_err(|e|e.to_string())?.unwrap();
        return receipt.error.map_or(Ok(receipt.result),Err);
    }
    let before:i64=tx.query_row("SELECT COALESCE(MAX(rowid),0) FROM sync_outbox",[],|r|r.get(0)).map_err(|e|e.to_string())?;
    let (result,error,request_id)=match f(&tx) {
        Ok(value)=>(serde_json::to_value(value).map_err(|e|e.to_string())?,None,None),
        Err(rusqlite::Error::ToSqlConversionFailure(ref e)) if e.is::<PendingApproval>() => {
            let id=e.downcast_ref::<PendingApproval>().unwrap().request_id;
            (Value::Null,Some(failure(Outcome::PendingApproval,PENDING_MESSAGE,Some(id))),Some(id))
        },
        // The business error rolls back the entire outer transaction; no posting survived.
        Err(e)=>return Err(failure(Outcome::Rejected,&e.to_string(),None)),
    };
    let code:Option<String>=tx.query_row("SELECT printed_number FROM sync_outbox WHERE rowid>?1 ORDER BY rowid DESC LIMIT 1",[before],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
    let code=code.unwrap_or_else(||match result.as_i64() {
        Some(number)=>format!("{command} #{number} · {id}"),
        None=>format!("{command} · {id}"),
    });
    let code=request_id.map(|id|format!("Yêu cầu #{id}")).unwrap_or(code);
    let outcome=if request_id.is_some(){"pending_approval"}else{"posted"};
    tx.execute("INSERT INTO write_intents(intent_id,command,content_json,result_json,error,voucher_code,scope_digest,outcome,request_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![id,command,content,result.to_string(),error,code,expected_scope,outcome,request_id]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    error.map_or(Ok(result),Err)
}

// Recovery authority is independent of write scope. No business payload crosses this API.
const HOLD_MESSAGE:&str="Giao dịch tương đương đang được giữ để đối soát. Hãy kiểm tra giao dịch gốc trước khi ghi mới.";
fn recovery_error()->rusqlite::Error {rusqlite::Error::InvalidParameterName("Chưa đủ bằng chứng hoặc quyền đối soát giao dịch này. Hãy giữ bản gốc; nhờ Giám đốc kiểm tra và khôi phục bản chờ cũ nếu cần.".into())}
fn principal(db:&Connection)->rusqlite::Result<String> {
    let actor=crate::governance::authenticated_actor(db)?;
    let device:String=db.query_row("SELECT device FROM write_context WHERE id=1",[],|r|r.get(0))?;
    Ok(digest(serde_json::json!([actor.id,actor.name,actor.machine_id,device]).to_string().as_bytes()))
}
pub fn register_current_scope(db:&Connection)->rusqlite::Result<()> {
    let current=current_scope(db)?;
    let (device,dataset):(String,String)=db.query_row("SELECT device,dataset FROM write_context WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    db.execute("INSERT OR IGNORE INTO write_scope_owners(scope_digest,principal,device,dataset) VALUES(?1,?2,?3,?4)",params![current,principal(db)?,device,dataset])?;
    Ok(())
}
fn valid_id(id:&str)->bool {
    (16..=160).contains(&id.len()) && id.bytes().all(|c|c.is_ascii_alphanumeric() || b"-_:".contains(&c))
}
fn valid_command(command:&str)->bool {
    matches!(command,
        "save_warehouse" | "retire_warehouse" | "delete_warehouse" | "save_group" |
        "save_product" | "retire_product" | "delete_group" | "delete_product" |
        "add_unit" | "save_supplier" | "create_purchase" | "replace_purchase" |
        "resolve_sync_conflict" | "mark_sync_refund_paid" | "cancel_purchase" |
        "save_customer" | "set_product_prices" | "close_period" | "reopen_period" |
        "approve_cancellation" | "create_sale" | "cancel_sale" | "replace_sale" |
        "confirm_cross_warehouse" | "cancel_transfer" | "create_transfer" |
        "confirm_transfer_receipt" | "create_return" | "register_warranty_serial" |
        "sell_warranty_serial" | "create_customer_payment" | "create_supplier_payment" |
        "create_customer_opening_payment" | "create_supplier_opening_payment" |
        "cancel_customer_opening_payment" | "cancel_supplier_opening_payment" |
        "create_expense" | "cancel_customer_payment" | "cancel_supplier_payment" |
        "cancel_expense" | "create_stocktake" | "import_legacy_csv" | "post_loan")
}
fn receipt_fingerprint(content:&Value)->String {
    serde_json::json!({"sha256":digest(content.to_string().as_bytes())}).to_string()
}
// IPC uses camelCase at the top level, while backend command content uses snake_case.
// Nullable omitted arguments are equivalent; nested domain fields remain untouched.
fn legacy_fingerprint(command:&str,content:&Value)->rusqlite::Result<String> {
    fn without_nulls(value:&Value)->Value {
        match value {
            Value::Object(o)=>Value::Object(o.iter().filter(|(_,v)|!v.is_null()).map(|(k,v)|(k.clone(),without_nulls(v))).collect()),
            Value::Array(a)=>Value::Array(a.iter().map(without_nulls).collect()),
            _=>value.clone(),
        }
    }
    let mut canonical=serde_json::Map::new();
    if let Some(object)=content.as_object() {
        for (key,value) in object {
            let key=key.chars().flat_map(|c|if c.is_ascii_uppercase(){vec!['_',c.to_ascii_lowercase()]}else{vec![c]}).collect::<String>();
            if !value.is_null(){canonical.insert(key,without_nulls(value));}
        }
    }
    // Use the same domain deserialization as registered IPC, including optional
    // fields and loan defaults, before comparing a preserved pre-upgrade draft.
    fn typed<T:serde::de::DeserializeOwned+Serialize>(value:Value)->rusqlite::Result<Value> {
        let parsed:T=serde_json::from_value(value).map_err(|_|recovery_error())?;
        serde_json::to_value(parsed).map_err(|_|recovery_error())
    }
    if let Some(lines)=canonical.get_mut("lines") {
        *lines=match command {
            "create_sale"|"replace_sale"=>typed::<Vec<crate::sales::SaleInputLine>>(lines.clone())?,
            "create_purchase"|"replace_purchase"=>typed::<Vec<crate::purchasing::PurchaseInputLine>>(lines.clone())?,
            "create_transfer"=>typed::<Vec<crate::transfers::TransferLine>>(lines.clone())?,
            "create_return"=>typed::<Vec<crate::transfers::ReturnLine>>(lines.clone())?,
            "create_stocktake"=>typed::<Vec<crate::stocktake::StocktakeLine>>(lines.clone())?,
            _=>return Err(recovery_error()),
        };
    }
    if command=="post_loan" {
        let entry=canonical.get_mut("entry").ok_or_else(recovery_error)?;
        *entry=typed::<crate::loans::Entry>(entry.clone())?;
    }
    Ok(serde_json::json!({"legacy_sha256":digest(without_nulls(&Value::Object(canonical)).to_string().as_bytes())}).to_string())
}
fn validate_legacy_args(command:&str,args:&Value)->rusqlite::Result<()> {
    let fields:&[&str]=match command {
        "save_warehouse"=>&["id","code","name"],
        "retire_warehouse"=>&["id","retired"],
        "delete_warehouse"=>&["id"],
        "save_group"=>&["id","name","default_warehouse_id"],
        "save_product"=>&["id","code","name","specification","barcode","group_id","default_warehouse_id","base_unit"],
        "retire_product"=>&["id","retired"],
        "delete_group"=>&["id"],
        "delete_product"=>&["id"],
        "add_unit"=>&["product_id","name","numerator","denominator"],
        "save_supplier"=>&["id","code","name"],
        "create_purchase"=>&["supplier_id","document_time","basis","freight","discount","paid","lines"],
        "replace_purchase"=>&["purchase_id","supplier_id","document_time","basis","freight","discount","paid","lines"],
        "resolve_sync_conflict"=>&["global_id","resolution","document_time"],
        "mark_sync_refund_paid"=>&["global_id","document_time"],
        "cancel_purchase"=>&["id","document_time"],
        "save_customer"=>&["id","code","name","kind"],
        "set_product_prices"=>&["product_id","retail","trade","project"],
        "close_period"=>&["period_key","from_ts","to_ts"],
        "reopen_period"=>&["period_key"],
        "approve_cancellation"=>&["request_id","approve","decision_time"],
        "create_sale"=>&["customer_id","tier","document_time","discount","paid","lines"],
        "cancel_sale"=>&["id","document_time"],
        "replace_sale"=>&["sale_id","customer_id","tier","document_time","discount","paid","lines"],
        "confirm_cross_warehouse"=>&["global_id"],
        "cancel_transfer"=>&["id","document_time"],
        "create_transfer"=>&["document_time","freight","lines"],
        "confirm_transfer_receipt"=>&["id","document_time"],
        "create_return"=>&["document_time","customer_id","kind","lines"],
        "register_warranty_serial"=>&["serial","product_id","warehouse_id","document_time"],
        "sell_warranty_serial"=>&["serial","sale_id","customer_id","sale_time"],
        "create_customer_payment"=>&["sale_id","payment_time","amount"],
        "create_supplier_payment"=>&["purchase_id","payment_time","amount"],
        "create_customer_opening_payment"=>&["opening_entry_id","payment_time","amount"],
        "create_supplier_opening_payment"=>&["opening_entry_id","payment_time","amount"],
        "cancel_customer_opening_payment"=>&["payment_id"],
        "cancel_supplier_opening_payment"=>&["payment_id"],
        "create_expense"=>&["expense_type","expense_time","amount","memo"],
        "cancel_customer_payment"=>&["id","payment_time"],
        "cancel_supplier_payment"=>&["id","payment_time"],
        "cancel_expense"=>&["id","expense_time"],
        "create_stocktake"=>&["document_id","kind","document_time","reason","lines"],
        "post_loan"=>&["entry"],
        "import_legacy_csv"=>&["kind","csv","dry_run","now"],
        _=>return Err(recovery_error()),
    };
    let object=args.as_object().ok_or_else(recovery_error)?;
    let mut keys=std::collections::HashSet::new();
    for (key,value) in object {
        let key=key.chars().flat_map(|c|if c.is_ascii_uppercase(){vec!['_',c.to_ascii_lowercase()]}else{vec![c]}).collect::<String>();
        if !fields.contains(&key.as_str()) || !keys.insert(key.clone()) {return Err(recovery_error());}
        if !value.is_null() && matches!(key.as_str(),"id"|"product_id"|"warehouse_id"|"group_id"|"default_warehouse_id"|"supplier_id"|"customer_id"|"sale_id"|"purchase_id"|"payment_id"|"opening_entry_id"|"request_id"|"amount"|"expense_time"|"document_time"|"payment_time"|"sale_time"|"decision_time"|"from_ts"|"to_ts"|"now"|"freight"|"discount"|"paid"|"retail"|"trade"|"project"|"numerator"|"denominator") && !value.is_i64(){return Err(recovery_error());}
    }
    for field in fields {
        let optional=matches!(*field,"barcode"|"group_id"|"default_warehouse_id"|"base_unit") || (*field=="id" && matches!(command,"save_warehouse"|"save_group"|"save_product"|"save_supplier"|"save_customer")) || (command=="create_return" && *field=="customer_id");
        if !optional && !keys.contains(*field){return Err(recovery_error());}
    }
    Ok(())
}
fn stored_fingerprint(content:&str)->rusqlite::Result<String> {
    let value:Value=serde_json::from_str(content).map_err(|_|recovery_error())?;
    Ok(if value.get("sha256").is_some(){content.into()}else{receipt_fingerprint(&value)})
}
fn bound_receipt(db:&Connection,id:&str,original_scope:&str,command:&str)->rusqlite::Result<Option<String>> {
    let receipt:Option<(String,String,String)>=db.query_row("SELECT scope_digest,command,content_json FROM write_intents WHERE intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    receipt.map(|(scope,stored_command,content)|{
        if scope!=original_scope || stored_command!=command{return Err(recovery_error());}
        stored_fingerprint(&content)
    }).transpose()
}
fn check_hold_binding(db:&Connection,id:&str,original_scope:&str,command:&str)->rusqlite::Result<bool> {
    let prior:Option<(String,String)>=db.query_row("SELECT scope_digest,command FROM write_intent_holds WHERE intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    if prior.as_ref().is_some_and(|p|p!=&(original_scope.into(),command.into())){return Err(recovery_error());}
    Ok(prior.is_some())
}
pub fn quarantine(db:&Connection,id:&str,original_scope:&str,command:&str)->rusqlite::Result<bool> {
    let actor=crate::governance::authenticated_actor(db)?;
    if !valid_id(id) || !valid_command(command){return Err(recovery_error());}
    let tx=scope(db)?;
    // Verify the complete DB-owned binding and authority even on idempotent repeats.
    let owner:Option<(String,String,String)>=tx.query_row("SELECT principal,device,dataset FROM write_scope_owners WHERE scope_digest=?1",[original_scope],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let (device,dataset):(String,String)=tx.query_row("SELECT device,dataset FROM write_context WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let caller=principal(&tx)?;
    if !owner.is_some_and(|(p,d,s)|d==device && s==dataset && (p==caller || actor.role==crate::governance::DIRECTOR)) {return Err(recovery_error());}
    let content=bound_receipt(&tx,id,original_scope,command)?.ok_or_else(recovery_error)?;
    if check_hold_binding(&tx,id,original_scope,command)? {
        let effective:Option<String>=tx.query_row("SELECT COALESCE(h.content_json,l.content_json) FROM write_intent_holds h LEFT JOIN write_intent_legacy_recoveries l ON l.intent_id=h.intent_id WHERE h.intent_id=?1",[id],|r|r.get(0))?;
        if effective.as_deref()!=Some(&content){return Err(recovery_error());}
        return Ok(true);
    }
    tx.execute("INSERT INTO write_intent_holds(intent_id,scope_digest,command,content_json) VALUES(?1,?2,?3,?4)",params![id,original_scope,command,content])?;
    crate::governance::audit_tx(&tx,"quarantine_write_intent","write_intent",id,"{}")?;
    tx.commit()?;Ok(true)
}
/// Explicit director attestation of the preserved original local archive. This
/// never creates a receipt or a business posting, and never trusts a scope as proof.
pub fn recover_legacy(db:&Connection,id:&str,original_scope:&str,command:&str,args:&Value,note:&str)->rusqlite::Result<bool> {
    crate::governance::require_director(db)?;
    if !valid_id(id) || !valid_command(command) || note.trim().is_empty(){return Err(recovery_error());}
    let tx=scope(db)?;
    let content=match bound_receipt(&tx,id,original_scope,command)? {
        Some(content)=>content,
        None=>{
            validate_legacy_args(command,args)?;
            legacy_fingerprint(command,args)?
        },
    };
    let existing=check_hold_binding(&tx,id,original_scope,command)?;
    let prior:Option<(String,String,String)>=tx.query_row("SELECT content_json,recovered_by,note FROM write_intent_legacy_recoveries WHERE intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    if let Some((old,_,old_note))=prior {
        if old!=content || old_note!=note.trim(){return Err(recovery_error());}
        return Ok(true);
    }
    if !existing {
        tx.execute("INSERT INTO write_intent_holds(intent_id,scope_digest,command,content_json) VALUES(?1,?2,?3,?4)",params![id,original_scope,command,content])?;
    } else {
        let old:Option<String>=tx.query_row("SELECT content_json FROM write_intent_holds WHERE intent_id=?1",[id],|r|r.get(0))?;
        if old.is_some_and(|old|old!=content){return Err(recovery_error());}
    }
    tx.execute("INSERT INTO write_intent_legacy_recoveries(intent_id,content_json,recovered_by,note) VALUES(?1,?2,?3,?4)",params![id,content,principal(&tx)?,note.trim()])?;
    crate::governance::audit_tx(&tx,"recover_legacy_write_intent","write_intent",id,"{\"original_archive_attested\":true}")?;
    tx.commit()?;Ok(true)
}
#[derive(Serialize)]
pub struct RecoveryStatus { pub intent_id:String,pub outcome:String,pub request_id:Option<i64>,pub reviewed:bool,pub can_review:bool }
pub fn inspect_held(db:&Connection,id:&str)->rusqlite::Result<RecoveryStatus> {
    let actor=crate::governance::authenticated_actor(db)?;
    let bound:Option<String>=db.query_row("SELECT o.principal FROM write_intent_holds h LEFT JOIN write_scope_owners o ON o.scope_digest=h.scope_digest WHERE h.intent_id=?1",[id],|r|r.get(0)).optional()?.flatten();
    if actor.role!=crate::governance::DIRECTOR && bound.as_deref()!=Some(&principal(db)?){return Err(recovery_error());}
    let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_holds WHERE intent_id=?1)",[id],|r|r.get(0))?;
    if !exists{return Err(recovery_error());}
    let result:Option<(String,Option<i64>,Option<String>)>=db.query_row("SELECT w.outcome,w.request_id,w.error FROM write_intents w JOIN write_intent_holds h ON h.intent_id=w.intent_id AND h.scope_digest=w.scope_digest AND h.command=w.command WHERE h.intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    // Isolation and posting serialize on the database mutex/transaction. A known
    // same-device scope plus the permanent tombstone makes absence conclusive here.
    let local_origin:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_holds h JOIN write_scope_owners o ON o.scope_digest=h.scope_digest JOIN write_context c ON c.device=o.device WHERE h.intent_id=?1)",[id],|r|r.get(0))?;
    let (outcome,request_id)=match result {
        Some((name,request,error)) if name!="posted" || error.is_none() => (serde_json::from_value::<Outcome>(Value::String(name)).unwrap_or(Outcome::Uncertain),request),
        None if local_origin=>{return recovery_status(db,id,"not_posted".into(),None,actor.role==crate::governance::DIRECTOR);},
        _=>(Outcome::Uncertain,None),
    };
    recovery_status(db,id,serde_json::to_value(outcome).unwrap().as_str().unwrap().into(),request_id,actor.role==crate::governance::DIRECTOR)
}
fn recovery_status(db:&Connection,id:&str,outcome:String,request_id:Option<i64>,director:bool)->rusqlite::Result<RecoveryStatus> {
    let reviewed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_reviews WHERE intent_id=?1)",[id],|r|r.get(0))?;
    let legacy_attested:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM write_intent_legacy_recoveries WHERE intent_id=?1)",[id],|r|r.get(0))?;
    let can_review=director && (outcome!="uncertain" || legacy_attested) && !reviewed;
    Ok(RecoveryStatus{intent_id:id.into(),outcome,request_id,reviewed,can_review})
}
pub fn held_list(db:&Connection)->rusqlite::Result<Vec<RecoveryStatus>> {
    let actor=crate::governance::authenticated_actor(db)?;
    let ids=db.prepare("SELECT h.intent_id FROM write_intent_holds h LEFT JOIN write_scope_owners o ON o.scope_digest=h.scope_digest WHERE ?1 OR o.principal=?2 ORDER BY h.created_at,h.intent_id")?.query_map(params![actor.role==crate::governance::DIRECTOR,principal(db)?],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    ids.into_iter().map(|id|inspect_held(db,&id)).collect()
}
pub fn review_held(db:&Connection,id:&str,note:&str,acknowledge_uncertainty:bool)->rusqlite::Result<()> {
    crate::governance::require_director(db)?;
    let tx=scope(db)?;let status=inspect_held(&tx,id)?;
    if !status.can_review || note.trim().is_empty() || (status.outcome=="uncertain" && !acknowledge_uncertainty){return Err(rusqlite::Error::InvalidParameterName("Chưa đủ bằng chứng để kết thúc đối soát, hoặc thiếu ghi chú kiểm tra giao dịch gốc.".into()));}
    tx.execute("INSERT INTO write_intent_reviews(intent_id,reviewed_by,note) VALUES(?1,?2,?3)",params![id,principal(&tx)?,note.trim()])?;
    crate::governance::audit_tx(&tx,"review_write_intent","write_intent",id,&serde_json::json!({"outcome":status.outcome,"acknowledge_uncertainty":acknowledge_uncertainty}).to_string())?;
    tx.commit()
}
