//! Durable local intent receipts. The outer scope owns both the receipt and posting;
//! existing business transactions become nested savepoints without an early commit.
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::{ops::Deref, sync::atomic::{AtomicU64, Ordering}};

pub struct Scope<'a> { db: &'a Connection, name: Option<String>, finished: bool }
pub fn scope(db: &Connection) -> rusqlite::Result<Scope<'_>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = if db.is_autocommit() { None } else { Some(format!("wise_atomic_{}", NEXT.fetch_add(1, Ordering::Relaxed))) };
    db.execute_batch(&name.as_ref().map(|n|format!("SAVEPOINT {n}")).unwrap_or_else(||"BEGIN IMMEDIATE".into()))?;
    Ok(Scope { db, name, finished:false })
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
      CREATE TRIGGER IF NOT EXISTS write_intents_no_delete BEFORE DELETE ON write_intents BEGIN SELECT RAISE(ABORT,'immutable write intent'); END;")
}
#[derive(Debug,Serialize)]
pub struct Receipt { pub intent_id:String, pub command:String, pub result:Value, pub error:Option<String>, pub voucher_code:String }
pub fn lookup(db:&Connection,id:&str)->rusqlite::Result<Option<Receipt>> {
    db.query_row("SELECT command,result_json,error,voucher_code FROM write_intents WHERE intent_id=?1",[id],|r| {
        let encoded:Option<String>=r.get(1)?;
        Ok(Receipt{intent_id:id.into(),command:r.get(0)?,result:encoded.and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(Value::Null),error:r.get(2)?,voucher_code:r.get(3)?})
    }).optional()
}
pub fn execute<T:Serialize>(db:&Connection,id:&str,command:&str,content:&Value,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<Value,String> {
    if id.len()<16 || id.len()>160 || !id.bytes().all(|c|c.is_ascii_alphanumeric() || b"-_:".contains(&c)) {
        return Err("Mã ý định ghi không hợp lệ; cần mã ổn định trước khi gửi.".into());
    }
    migrate(db).map_err(|e|e.to_string())?;
    let tx=scope(db).map_err(|e|e.to_string())?;
    let content=content.to_string();
    let prior:Option<(String,String)>=tx.query_row("SELECT command,content_json FROM write_intents WHERE intent_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?;
    if let Some((old_command,old_content))=prior {
        if old_command!=command || old_content!=content {return Err("Xung đột: cùng mã ý định ghi nhưng nội dung khác. Tra cứu chứng từ gốc trước khi tiếp tục.".into());}
        let receipt=lookup(&tx,id).map_err(|e|e.to_string())?.unwrap();
        return receipt.error.map_or(Ok(receipt.result),Err);
    }
    let before:i64=tx.query_row("SELECT COALESCE(MAX(rowid),0) FROM sync_outbox",[],|r|r.get(0)).map_err(|e|e.to_string())?;
    let (result,error)=match f(&tx) {
        Ok(value)=>(serde_json::to_value(value).map_err(|e|e.to_string())?,None),
        // Existing accountant API deliberately commits a pending request and returns
        // this status as an error. Persist that outcome too, inside the same scope.
        Err(e) if e.to_string().contains("Đã gửi yêu cầu sửa/hủy; chờ Giám đốc duyệt.")=>(Value::Null,Some(e.to_string())),
        Err(e)=>return Err(e.to_string()),
    };
    let code:Option<String>=tx.query_row("SELECT printed_number FROM sync_outbox WHERE rowid>?1 ORDER BY rowid DESC LIMIT 1",[before],|r|r.get(0)).optional().map_err(|e|e.to_string())?;
    let code=code.unwrap_or_else(||format!("{command} #{} · {id}",if result.is_null(){"đã xử lý".into()}else{result.to_string()}));
    tx.execute("INSERT INTO write_intents(intent_id,command,content_json,result_json,error,voucher_code) VALUES(?1,?2,?3,?4,?5,?6)",params![id,command,content,result.to_string(),error,code]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    error.map_or(Ok(result),Err)
}
