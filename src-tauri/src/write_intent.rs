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
    if id.len()<16 || id.len()>160 || !id.bytes().all(|c|c.is_ascii_alphanumeric() || b"-_:".contains(&c)) {
        return Err("Mã ý định ghi không hợp lệ; cần mã ổn định trước khi gửi.".into());
    }
    migrate(db).map_err(|e|e.to_string())?;
    let tx=scope(db).map_err(|e|e.to_string())?;
    authorize_scope(&tx,expected_scope).map_err(|e|e.to_string())?;
    // Canonical JSON has sorted object keys. Receipts retain a digest, never the raw payload.
    let content=serde_json::json!({"sha256":digest(content.to_string().as_bytes())}).to_string();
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
