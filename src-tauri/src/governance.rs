//! Core authorization, audit and period-closing rules for Task 10.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Actor {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub machine_id: String,
}

pub const DIRECTOR: &str = "director";
pub const ACCOUNTANT: &str = "accountant";

fn schema_sql() -> &'static str {
    "PRAGMA foreign_keys=ON;
    CREATE TABLE IF NOT EXISTS app_users(
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL CHECK(length(trim(name))>0),
        role TEXT NOT NULL CHECK(role IN('director','accountant')),
        machine_id TEXT NOT NULL CHECK(length(trim(machine_id))>0),
        created_at INTEGER NOT NULL,
        active INTEGER NOT NULL DEFAULT 1 CHECK(active IN(0,1)),
        director_pin_hash BLOB,
        director_pin_salt BLOB,
        UNIQUE(name,machine_id)
    );
    CREATE TABLE IF NOT EXISTS current_user(user_id INTEGER PRIMARY KEY CHECK(user_id=1), app_user_id INTEGER NOT NULL REFERENCES app_users(id));
    CREATE TABLE IF NOT EXISTS local_session(id INTEGER PRIMARY KEY CHECK(id=1),needs_login INTEGER NOT NULL CHECK(needs_login IN(0,1)));
    INSERT OR IGNORE INTO local_session VALUES(1,0);
    CREATE TABLE IF NOT EXISTS audit_log(
        id INTEGER PRIMARY KEY,
        actor_user_id INTEGER REFERENCES app_users(id),
        actor_name TEXT NOT NULL,
        actor_role TEXT NOT NULL,
        machine_id TEXT NOT NULL,
        occurred_at INTEGER NOT NULL DEFAULT(unixepoch()),
        action TEXT NOT NULL,
        object_type TEXT NOT NULL,
        object_id TEXT NOT NULL,
        metadata_json TEXT NOT NULL DEFAULT '{}'
    );
    CREATE TABLE IF NOT EXISTS period_closures(
        period_key TEXT PRIMARY KEY,
        from_ts INTEGER NOT NULL,
        to_ts INTEGER NOT NULL CHECK(to_ts>from_ts),
        status TEXT NOT NULL CHECK(status IN('closed','open')),
        closed_at INTEGER,
        closed_by INTEGER REFERENCES app_users(id),
        reopened_at INTEGER,
        reopened_by INTEGER REFERENCES app_users(id)
    );
    CREATE TABLE IF NOT EXISTS sync_period_closures(
        period_key TEXT PRIMARY KEY,
        from_ts INTEGER NOT NULL,
        to_ts INTEGER NOT NULL CHECK(to_ts>from_ts),
        status TEXT NOT NULL CHECK(status IN('closed','open'))
    );
    CREATE TABLE IF NOT EXISTS cancellation_requests(
        id INTEGER PRIMARY KEY,
        document_type TEXT NOT NULL,
        document_id TEXT NOT NULL,
        document_time INTEGER NOT NULL,
        requested_by INTEGER NOT NULL REFERENCES app_users(id),
        requested_at INTEGER NOT NULL DEFAULT(unixepoch()),
        status TEXT NOT NULL CHECK(status IN('pending','approved','rejected')),
        decided_by INTEGER REFERENCES app_users(id),
        decided_at INTEGER,
        reason TEXT,
        action TEXT NOT NULL DEFAULT 'cancel' CHECK(action IN('cancel','replace')),
        replacement_json TEXT
    );
    CREATE TRIGGER IF NOT EXISTS audit_log_no_update BEFORE UPDATE ON audit_log BEGIN SELECT RAISE(ABORT,'audit log is append-only'); END;
    CREATE TRIGGER IF NOT EXISTS audit_log_no_delete BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT,'audit log is append-only'); END;
    CREATE INDEX IF NOT EXISTS audit_log_time_idx ON audit_log(occurred_at,id);
    CREATE INDEX IF NOT EXISTS period_closures_range_idx ON period_closures(from_ts,to_ts,status);"
}

fn migrate_requests(db:&Connection)->rusqlite::Result<()> {
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='cancellation_requests'",[],|r|r.get(0))?;
    if !sql.contains("replacement_json") {
        let transaction=if db.is_autocommit(){Some(db.unchecked_transaction()?)}else{None};
        db.execute_batch("CREATE TABLE cancellation_requests_item7(
            id INTEGER PRIMARY KEY,document_type TEXT NOT NULL,document_id TEXT NOT NULL,
            document_time INTEGER NOT NULL,requested_by INTEGER NOT NULL REFERENCES app_users(id),
            requested_at INTEGER NOT NULL DEFAULT(unixepoch()),status TEXT NOT NULL CHECK(status IN('pending','approved','rejected')),
            decided_by INTEGER REFERENCES app_users(id),decided_at INTEGER,reason TEXT,
            action TEXT NOT NULL DEFAULT 'cancel' CHECK(action IN('cancel','replace')),replacement_json TEXT);
            INSERT INTO cancellation_requests_item7(id,document_type,document_id,document_time,requested_by,requested_at,status,decided_by,decided_at,reason)
                SELECT id,document_type,document_id,document_time,requested_by,requested_at,status,decided_by,decided_at,reason FROM cancellation_requests;
            DROP TABLE cancellation_requests;
            ALTER TABLE cancellation_requests_item7 RENAME TO cancellation_requests;")?;
        db.execute_batch("CREATE UNIQUE INDEX cancellation_requests_pending_idx ON cancellation_requests(document_type,document_id) WHERE status='pending';")?;
        if let Some(transaction)=transaction {transaction.commit()?;}
    }
    db.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS cancellation_requests_pending_idx ON cancellation_requests(document_type,document_id) WHERE status='pending';")
}

pub fn migrate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(schema_sql())?;
    add_pin_columns(db)?;
    migrate_requests(db)?;
    db.execute("INSERT OR IGNORE INTO app_users(name,role,machine_id,created_at) VALUES('Local director','director','local',unixepoch())", [])?;
    let id: i64 = db.query_row("SELECT id FROM app_users WHERE name='Local director' AND machine_id='local'", [], |r| r.get(0))?;
    db.execute("INSERT OR IGNORE INTO current_user(user_id,app_user_id) VALUES(1,?1)", [id])?;
    Ok(())
}

pub fn migrate_tx(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(schema_sql())?;
    add_pin_columns(tx)?;
    migrate_requests(tx)?;
    tx.execute("INSERT OR IGNORE INTO app_users(name,role,machine_id,created_at) VALUES('Local director','director','local',unixepoch())", [])?;
    let id: i64 = tx.query_row("SELECT id FROM app_users WHERE name='Local director' AND machine_id='local'", [], |r| r.get(0))?;
    tx.execute("INSERT OR IGNORE INTO current_user(user_id,app_user_id) VALUES(1,?1)", [id])?;
    Ok(())
}

fn add_pin_columns(db: &Connection) -> rusqlite::Result<()> {
    let mut columns = std::collections::HashSet::new();
    let mut statement = db.prepare("PRAGMA table_info(app_users)")?;
    for row in statement.query_map([], |row| row.get::<_, String>(1))? {
        columns.insert(row?);
    }
    if !columns.contains("director_pin_hash") {
        db.execute("ALTER TABLE app_users ADD COLUMN director_pin_hash BLOB", [])?;
    }
    if !columns.contains("director_pin_salt") {
        db.execute("ALTER TABLE app_users ADD COLUMN director_pin_salt BLOB", [])?;
    }
    Ok(())
}

pub fn current_actor(db: &Connection) -> rusqlite::Result<Actor> {
    migrate(db)?;
    require_session(db)?;
    actor_without_session(db)
}

fn actor_without_session(db: &Connection) -> rusqlite::Result<Actor> {
    db.query_row("SELECT u.id,u.name,u.role,u.machine_id FROM current_user c JOIN app_users u ON u.id=c.app_user_id WHERE u.active=1", [], |r| {
        Ok(Actor { id:r.get(0)?, name:r.get(1)?, role:r.get(2)?, machine_id:r.get(3)? })
    })
}

fn require_session(db: &Connection) -> rusqlite::Result<()> {
    let needs_login: bool = db.query_row("SELECT needs_login FROM local_session WHERE id=1", [], |r| r.get(0))?;
    if needs_login { return Err(rusqlite::Error::InvalidParameterName("Phiên cũ đã kết thúc sau khôi phục; hãy đăng nhập lại bằng quyền hiện tại.".into())); }
    Ok(())
}

fn pin_digest(pin: &str, salt: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(pin.as_bytes());
    hasher.finalize().to_vec()
}

fn random_salt(db: &Connection) -> rusqlite::Result<Vec<u8>> {
    db.query_row("SELECT randomblob(16)", [], |row| row.get(0))
}

fn pin_matches(pin: &str, hash: &[u8], salt: &[u8]) -> bool {
    let expected = pin_digest(pin, salt);
    expected.len() == hash.len() && expected.iter().zip(hash).fold(0u8, |difference, (a, b)| difference | (a ^ b)) == 0
}

fn failed_director_auth(db: &Connection, object_id: &str) -> rusqlite::Result<()> {
    // Authentication failure must still be auditable while the old session is locked.
    let actor = actor_without_session(db)?;
    db.execute("INSERT INTO audit_log(actor_user_id,actor_name,actor_role,machine_id,action,object_type,object_id,metadata_json) VALUES(?1,?2,?3,?4,'failed_director_auth','app_user',?5,'{\"reason\":\"invalid_pin\"}')",
        params![actor.id,actor.name,actor.role,actor.machine_id,object_id])?;
    Ok(())
}

fn set_pin_for_user(db: &Connection, user_id: i64, pin: &str) -> rusqlite::Result<()> {
    if pin.is_empty() {
        return Err(rusqlite::Error::InvalidParameterName("PIN không được để trống.".into()));
    }
    let salt = random_salt(db)?;
    let hash = pin_digest(pin, &salt);
    db.execute("UPDATE app_users SET director_pin_hash=?1,director_pin_salt=?2 WHERE id=?3 AND role='director'", params![hash, salt, user_id])?;
    Ok(())
}

pub fn set_current_user(db: &Connection, name: &str, role: &str, machine_id: &str, pin: Option<&str>) -> rusqlite::Result<Actor> {
    if !matches!(role, DIRECTOR | ACCOUNTANT) { return Err(rusqlite::Error::InvalidParameterName("Vai trò không hợp lệ.".into())); }
    migrate(db)?;
    if name.trim().is_empty() || machine_id.trim().is_empty() {
        return Err(rusqlite::Error::InvalidParameterName("Tên và mã máy không được để trống.".into()));
    }
    let current = actor_without_session(db)?;
    let target: Option<(i64, Option<Vec<u8>>, Option<Vec<u8>>)> = db.query_row(
        "SELECT id,director_pin_hash,director_pin_salt FROM app_users WHERE name=?1 AND machine_id=?2 AND role=?3 AND active=1",
        params![name.trim(), machine_id.trim(), role],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional()?;

    let locked: bool = db.query_row("SELECT needs_login FROM local_session WHERE id=1", [], |r| r.get(0))?;
    if locked && target.is_none() {
        return Err(rusqlite::Error::InvalidParameterName("Hồ sơ hoặc quyền cũ không còn hiệu lực; hãy đăng nhập lại bằng hồ sơ hiện tại.".into()));
    }
    if role == DIRECTOR {
        if let Some((id, hash, salt)) = target {
            match (hash.as_deref(), salt.as_deref(), pin) {
                (Some(hash), Some(salt), Some(pin)) if pin_matches(pin, hash, salt) => {}
                _ => {
                    failed_director_auth(db, &id.to_string())?;
                    return Err(rusqlite::Error::InvalidParameterName("PIN Giám đốc không đúng.".into()));
                }
            }
            db.execute("UPDATE current_user SET app_user_id=?1 WHERE user_id=1", [id])?;
            db.execute("UPDATE local_session SET needs_login=0 WHERE id=1", [])?;
            return current_actor(db);
        }

        let first_run = current.role == DIRECTOR && db.query_row("SELECT COUNT(*) FROM app_users WHERE role='director' AND director_pin_hash IS NOT NULL", [], |row| row.get::<_, i64>(0))? == 0;
        if current.role != DIRECTOR && !first_run {
            return Err(rusqlite::Error::InvalidParameterName("Chỉ Giám đốc đã xác thực mới được tạo hoặc sửa hồ sơ Giám đốc.".into()));
        }
        let pin = pin.ok_or_else(|| rusqlite::Error::InvalidParameterName("Phải đặt PIN Giám đốc lần đầu.".into()))?;
        if pin.is_empty() { return Err(rusqlite::Error::InvalidParameterName("PIN không được để trống.".into())); }
        db.execute("INSERT INTO app_users(name,role,machine_id,created_at) VALUES(?1,'director',?2,unixepoch())", params![name.trim(), machine_id.trim()])?;
        let id = db.last_insert_rowid();
        set_pin_for_user(db, id, pin)?;
        db.execute("UPDATE current_user SET app_user_id=?1 WHERE user_id=1", [id])?;
        return current_actor(db);
    }

    let id: i64 = match target {
        Some((id, _, _)) => id,
        None => {
            db.execute("INSERT INTO app_users(name,role,machine_id,created_at) VALUES(?1,'accountant',?2,unixepoch())", params![name.trim(), machine_id.trim()])?;
            db.last_insert_rowid()
        }
    };
    db.execute("UPDATE current_user SET app_user_id=?1 WHERE user_id=1", [id])?;
    db.execute("UPDATE local_session SET needs_login=0 WHERE id=1", [])?;
    current_actor(db)
}

pub fn set_director_pin(db: &Connection, name: &str, machine_id: &str, new_pin: &str) -> rusqlite::Result<()> {
    migrate(db)?;
    let current = current_actor(db)?;
    let user_id: Option<i64> = db.query_row("SELECT id FROM app_users WHERE name=?1 AND machine_id=?2 AND role='director' AND active=1", params![name.trim(), machine_id.trim()], |row| row.get(0)).optional()?;
    let user_id = user_id.ok_or_else(|| rusqlite::Error::InvalidParameterName("Không tìm thấy hồ sơ Giám đốc.".into()))?;
    let has_any_pin: i64 = db.query_row("SELECT COUNT(*) FROM app_users WHERE role='director' AND director_pin_hash IS NOT NULL", [], |row| row.get(0))?;
    if current.role != DIRECTOR && has_any_pin > 0 {
        return Err(rusqlite::Error::InvalidParameterName("Chỉ Giám đốc đã xác thực mới được đổi PIN.".into()));
    }
    set_pin_for_user(db, user_id, new_pin)?;
    audit(db, "change_director_pin", "app_user", &user_id.to_string(), "{}")
}

pub fn require_director(db: &Connection) -> rusqlite::Result<Actor> {
    let actor=current_actor(db)?;
    if actor.role != DIRECTOR { return Err(rusqlite::Error::InvalidParameterName("Chỉ Giám đốc được phép thực hiện thao tác này.".into())); }
    Ok(actor)
}

pub fn require_director_tx(tx: &Transaction<'_>) -> rusqlite::Result<Actor> {
    migrate_tx(tx)?;
    require_session(tx)?;
    let actor: Actor = tx.query_row("SELECT u.id,u.name,u.role,u.machine_id FROM current_user c JOIN app_users u ON u.id=c.app_user_id WHERE u.active=1", [], |r| Ok(Actor{id:r.get(0)?,name:r.get(1)?,role:r.get(2)?,machine_id:r.get(3)?}))?;
    if actor.role != DIRECTOR { return Err(rusqlite::Error::InvalidParameterName("Chỉ Giám đốc được phép thực hiện thao tác này.".into())); }
    Ok(actor)
}

pub fn guard_document_time_tx(tx: &Transaction<'_>, document_time: i64) -> rusqlite::Result<()> {
    migrate_tx(tx)?;
    let table = if paired_client(tx)? { "sync_period_closures" } else { "period_closures" };
    let closed: Option<String> = tx.query_row(&format!("SELECT period_key FROM {table} WHERE status='closed' AND ?1>=from_ts AND ?1<to_ts LIMIT 1"), [document_time], |r| r.get(0)).optional()?;
    if let Some(period) = closed { return Err(rusqlite::Error::InvalidParameterName(format!("Kỳ {period} đã khóa; không thể ghi hoặc hủy phiếu trong kỳ."))); }
    Ok(())
}

pub fn audit_tx(tx: &Transaction<'_>, action: &str, object_type: &str, object_id: &str, metadata: &str) -> rusqlite::Result<()> {
    migrate_tx(tx)?;
    require_session(tx)?;
    let actor: Actor = tx.query_row("SELECT u.id,u.name,u.role,u.machine_id FROM current_user c JOIN app_users u ON u.id=c.app_user_id WHERE u.active=1", [], |r| Ok(Actor{id:r.get(0)?,name:r.get(1)?,role:r.get(2)?,machine_id:r.get(3)?}))?;
    tx.execute("INSERT INTO audit_log(actor_user_id,actor_name,actor_role,machine_id,action,object_type,object_id,metadata_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![actor.id,actor.name,actor.role,actor.machine_id,action,object_type,object_id,metadata])?;
    Ok(())
}

pub fn audit(db: &Connection, action: &str, object_type: &str, object_id: &str, metadata: &str) -> rusqlite::Result<()> {
    migrate(db)?;
    let actor=current_actor(db)?;
    db.execute("INSERT INTO audit_log(actor_user_id,actor_name,actor_role,machine_id,action,object_type,object_id,metadata_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![actor.id,actor.name,actor.role,actor.machine_id,action,object_type,object_id,metadata])?;
    Ok(())
}

pub fn request_cancellation(db: &Connection, document_type: &str, document_id: &str, document_time: i64, reason: &str) -> rusqlite::Result<i64> {
    let id=document_id.parse().map_err(|_|invalid("Mã phiếu không hợp lệ."))?;
    let tx=db.unchecked_transaction()?;
    let request=request_correction_tx(&tx,document_type,id,document_time,None,reason)?;
    tx.commit()?;
    Ok(request)
}

fn invalid(message:&str)->rusqlite::Error {rusqlite::Error::InvalidParameterName(message.into())}

// Only these fixed identifiers may enter the document-time lookup.
pub(crate) fn original_time(db:&Connection,kind:&str,id:i64)->rusqlite::Result<i64> {
    let (table,column)=match kind {
        "sale"=>("sales","document_time"),"purchase"=>("purchases","document_time"),
        "transfer"=>("transfers","document_time"),"expense"=>("expenses","expense_time"),
        "customer_payment"=>("customer_payments","payment_time"),"supplier_payment"=>("supplier_payments","payment_time"),
        "customer_opening_payment"=>("customer_opening_payments","payment_time"),
        "supplier_opening_payment"=>("supplier_opening_payments","payment_time"),
        _=>return Err(invalid("Loại phiếu sửa/hủy chưa được hỗ trợ.")),
    };
    let (time,status):(i64,String)=db.query_row(&format!("SELECT {column},status FROM {table} WHERE id=?1"),[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or_else(||invalid("Không tìm thấy phiếu gốc."))?;
    if status=="cancelled" {return Err(invalid("Phiếu đã hủy."))}
    if kind=="sale" {crate::sales::guard_no_dependent_returns(db,id)?;}
    Ok(time)
}

pub(crate) fn guard_correction_tx(tx:&Transaction<'_>,kind:&str,id:i64,time:i64)->rusqlite::Result<i64> {
    let original=original_time(tx,kind,id)?;
    guard_document_time_tx(tx,original)?;
    guard_document_time_tx(tx,time)?;
    Ok(original)
}
fn request_correction_tx(tx:&Transaction<'_>,kind:&str,id:i64,time:i64,replacement:Option<&serde_json::Value>,reason:&str)->rusqlite::Result<i64> {
    let original=guard_correction_tx(tx,kind,id,time)?;
    let actor=current_actor(tx)?;
    if actor.role!=ACCOUNTANT {return Err(invalid("Giám đốc phải duyệt trực tiếp trong giao dịch hủy."))}
    let pending:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM cancellation_requests WHERE document_type=?1 AND document_id=?2 AND status='pending')",params![kind,id.to_string()],|r|r.get(0))?;
    if pending {return Err(invalid("Phiếu đã có yêu cầu chờ Giám đốc duyệt."))}
    tx.execute("INSERT INTO cancellation_requests(document_type,document_id,document_time,requested_by,status,reason,action,replacement_json) VALUES(?1,?2,?3,?4,'pending',?5,?6,?7)",params![kind,id.to_string(),original,actor.id,reason,if replacement.is_some(){"replace"}else{"cancel"},replacement.map(serde_json::Value::to_string)])?;
    let request=tx.last_insert_rowid();
    audit_tx(tx,"request_cancellation",kind,&id.to_string(),&serde_json::json!({"request_id":request,"action":if replacement.is_some(){"replace"}else{"cancel"}}).to_string())?;
    Ok(request)
}

pub(crate) fn correct_document(db:&mut Connection,kind:&str,id:i64,time:i64,replacement:Option<serde_json::Value>)->rusqlite::Result<Option<i64>> {
    let tx=db.transaction()?;
    let actor=current_actor(&tx)?;
    if actor.role==ACCOUNTANT {
        request_correction_tx(&tx,kind,id,time,replacement.as_ref(),"Kế toán yêu cầu sửa/hủy")?;
        tx.commit()?;
        return Err(invalid("Đã gửi yêu cầu sửa/hủy; chờ Giám đốc duyệt."));
    }
    require_director_tx(&tx)?;
    let original=guard_correction_tx(&tx,kind,id,time)?;
    let result=crate::sync::execute_correction_tx(&tx,kind,id,time,replacement.as_ref())?;
    tx.execute("INSERT INTO cancellation_requests(document_type,document_id,document_time,requested_by,status,decided_by,decided_at,action,replacement_json) VALUES(?1,?2,?3,?4,'approved',?4,?5,?6,?7)",params![kind,id.to_string(),original,actor.id,time,if replacement.is_some(){"replace"}else{"cancel"},replacement.map(|r|r.to_string())])?;
    audit_tx(&tx,"approve_cancellation",kind,&id.to_string(),"{\"direct\":true}")?;
    tx.commit()?;
    Ok(result)
}

pub fn list_cancellation_requests(db: &Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    migrate(db)?;
    let mut s=db.prepare("SELECT r.id,r.document_type,r.document_id,r.document_time,u.name,r.requested_at,r.status,COALESCE(d.name,''),COALESCE(r.decided_at,0),COALESCE(r.reason,''),r.action FROM cancellation_requests r JOIN app_users u ON u.id=r.requested_by LEFT JOIN app_users d ON d.id=r.decided_by ORDER BY r.id")?;
    let rows=s.query_map([],|r| Ok(serde_json::json!({"id":r.get::<_,i64>(0)?,"document_type":r.get::<_,String>(1)?,"document_id":r.get::<_,String>(2)?,"document_time":r.get::<_,i64>(3)?,"requested_by":r.get::<_,String>(4)?,"requested_at":r.get::<_,i64>(5)?,"status":r.get::<_,String>(6)?,"decided_by":r.get::<_,String>(7)?,"decided_at":r.get::<_,i64>(8)?,"reason":r.get::<_,String>(9)?,"action":r.get::<_,String>(10)?})))?.collect(); rows
}

pub fn decide_cancellation(db: &mut Connection, request_id: i64, approve: bool, decision_time: i64) -> rusqlite::Result<()> {
    let tx=db.transaction()?;
    let actor=require_director_tx(&tx)?;
    let (kind,object_id,status,replacement):(String,String,String,Option<String>)=tx.query_row("SELECT document_type,document_id,status,replacement_json FROM cancellation_requests WHERE id=?1",[request_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    if status!="pending" {return Err(invalid("Yêu cầu hủy đã được xử lý."))}
    if approve {
        guard_document_time_tx(&tx,decision_time)?;
        let id=object_id.parse().map_err(|_|invalid("Mã phiếu không hợp lệ."))?;
        let replacement=replacement.map(|r|serde_json::from_str::<serde_json::Value>(&r).map_err(|_|invalid("Dữ liệu thay thế không hợp lệ."))).transpose()?;
        crate::sync::execute_correction_tx(&tx,&kind,id,decision_time,replacement.as_ref())?;
    }
    tx.execute("UPDATE cancellation_requests SET status=?1,decided_by=?2,decided_at=?3 WHERE id=?4",params![if approve{"approved"}else{"rejected"},actor.id,decision_time,request_id])?;
    audit_tx(&tx,if approve{"approve_cancellation"}else{"reject_cancellation"},&kind,&object_id,&serde_json::json!({"request_id":request_id}).to_string())?;
    tx.commit()
}

fn paired_client(db: &Connection) -> rusqlite::Result<bool> {
    let has_sync: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sync_state')", [], |r| r.get(0))?;
    if !has_sync { return Ok(false); }
    db.query_row("SELECT EXISTS(SELECT 1 FROM sync_state WHERE key='device_token')", [], |r| r.get(0))
}

pub fn close_period(db: &Connection, period_key: &str, from_ts: i64, to_ts: i64) -> rusqlite::Result<()> {
    let tx=db.unchecked_transaction()?;
    let actor=require_director_tx(&tx)?;
    if paired_client(&tx)? { return Err(invalid("Chỉ máy chủ được khóa hoặc mở kỳ; máy trạm nhận trạng thái khi đồng bộ.")); }
    if to_ts<=from_ts {return Err(invalid("Khoảng kỳ không hợp lệ."))}
    let conflicting:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM period_closures WHERE period_key=?1 AND status='closed' AND (from_ts!=?2 OR to_ts!=?3))",params![period_key,from_ts,to_ts],|r|r.get(0))?;
    if conflicting {return Err(invalid("Kỳ đã khóa với khoảng ngày khác; phải mở kỳ trước."))}
    tx.execute("INSERT INTO period_closures(period_key,from_ts,to_ts,status,closed_at,closed_by) VALUES(?1,?2,?3,'closed',unixepoch(),?4) ON CONFLICT(period_key) DO UPDATE SET from_ts=excluded.from_ts,to_ts=excluded.to_ts,status='closed',closed_at=unixepoch(),closed_by=excluded.closed_by,reopened_at=NULL,reopened_by=NULL",params![period_key,from_ts,to_ts,actor.id])?;
    audit_tx(&tx,"close_period","period",period_key,&serde_json::json!({"from_ts":from_ts,"to_ts":to_ts}).to_string())?;
    tx.commit()
}

pub fn reopen_period(db: &Connection, period_key: &str) -> rusqlite::Result<()> {
    let tx=db.unchecked_transaction()?;
    let actor=require_director_tx(&tx)?;
    if paired_client(&tx)? { return Err(invalid("Chỉ máy chủ được khóa hoặc mở kỳ; máy trạm nhận trạng thái khi đồng bộ.")); }
    let range:Option<(i64,i64)>=tx.query_row("SELECT from_ts,to_ts FROM period_closures WHERE period_key=?1 AND status='closed'",[period_key],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (from_ts,to_ts)=range.ok_or_else(||invalid("Kỳ không tồn tại hoặc đã mở."))?;
    tx.execute("UPDATE period_closures SET status='open',reopened_at=unixepoch(),reopened_by=?1 WHERE period_key=?2",params![actor.id,period_key])?;
    audit_tx(&tx,"reopen_period","period",period_key,&serde_json::json!({"from_ts":from_ts,"to_ts":to_ts}).to_string())?;
    tx.commit()
}

/// The same source used by the document guard, without migrating or writing.
pub fn period_status(db:&Connection)->rusqlite::Result<serde_json::Value> {
    let paired=paired_client(db)?;
    let table=if paired {"sync_period_closures"}else{"period_closures"};
    let periods=db.prepare(&format!("SELECT period_key,from_ts,to_ts,status FROM {table} ORDER BY from_ts,period_key"))?.query_map([],|r|Ok(serde_json::json!({"period_key":r.get::<_,String>(0)?,"from_ts":r.get::<_,i64>(1)?,"to_ts":r.get::<_,i64>(2)?,"status":r.get::<_,String>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let snapshot_at=if paired {db.query_row("SELECT value FROM sync_state WHERE key='stock_snapshot_at'",[],|r|r.get::<_,String>(0)).optional()?.and_then(|v|v.parse::<i64>().ok())}else{None};
    Ok(serde_json::json!({"source":if paired {"server_cache"}else{"local_server"},"snapshot_at":snapshot_at,"periods":periods}))
}

pub fn list_audit(db: &Connection) -> rusqlite::Result<Vec<serde_json::Value>> {
    migrate(db)?;
    let mut s=db.prepare("SELECT actor_name,actor_role,machine_id,occurred_at,action,object_type,object_id,metadata_json FROM audit_log ORDER BY id")?;
    let rows=s.query_map([],|r| Ok(serde_json::json!({"actor_name":r.get::<_,String>(0)?,"actor_role":r.get::<_,String>(1)?,"machine_id":r.get::<_,String>(2)?,"occurred_at":r.get::<_,i64>(3)?,"action":r.get::<_,String>(4)?,"object_type":r.get::<_,String>(5)?,"object_id":r.get::<_,String>(6)?,"metadata":r.get::<_,String>(7)?})))?.collect(); rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog, purchasing, sales};
    use rusqlite::Connection;

    fn db() -> Connection { let d=Connection::open_in_memory().unwrap(); migrate(&d).unwrap(); d }

    #[test]
    fn accountant_is_blocked_and_director_can_close_period() {
        let d=db(); set_director_pin(&d,"Local director","local","2468").unwrap();
        set_current_user(&d,"Giám đốc giả",DIRECTOR,"máy-1",Some("2468")).unwrap();
        set_current_user(&d,"Kế toán giả",ACCOUNTANT,"máy-1",None).unwrap();
        assert!(close_period(&d,"2026-12",1,10).is_err());
        assert!(require_director(&d).is_err());
        set_current_user(&d,"Giám đốc giả",DIRECTOR,"máy-1",Some("2468")).unwrap();
        close_period(&d,"2026-12",1,10).unwrap();
        assert!(d.execute("DELETE FROM audit_log",[]).is_err());
    }

    #[test]
    fn audit_has_actor_and_log_has_no_update_delete_api() {
        let d=db(); set_director_pin(&d,"Local director","local","2468").unwrap(); set_current_user(&d,"Kế toán giả",ACCOUNTANT,"máy-2",None).unwrap(); audit(&d,"create","sale","BH-GIA","{\"total\":100}").unwrap();
        let row: (String,String,String) = d.query_row("SELECT actor_name,actor_role,machine_id FROM audit_log WHERE action='create'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(row,("Kế toán giả".into(),"accountant".into(),"máy-2".into()));
    }

    #[test]
    fn task10_permissions_cancellation_approval_period_lock_and_cost_view() {
        let mut d=db();
        catalog::migrate(&d).unwrap(); purchasing::migrate(&d).unwrap(); sales::migrate(&d).unwrap();
        set_director_pin(&d,"Local director","local","2468").unwrap();
        set_current_user(&d,"Giám đốc Task10",DIRECTOR,"máy-giám-đốc",Some("2468")).unwrap();
        let warehouse=catalog::save_warehouse(&d,None,"KHO-GIA","Kho giả").unwrap();
        let product=catalog::save_product(&d,None,"SP-GIA","Sản phẩm giả","",None,None,Some(warehouse),"cái").unwrap();
        let unit=catalog::units(&d,product).unwrap()[0].id;
        let supplier=purchasing::save_supplier(&d,None,"NCC-GIA","Nhà cung cấp giả").unwrap();
        purchasing::create_purchase(&mut d,supplier,1,"value",0,0,0,vec![purchasing::PurchaseInputLine{product_id:product,warehouse_id:warehouse,paid_quantity:10_000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();
        set_current_user(&d,"Kế toán Task10",ACCOUNTANT,"máy-kế-toán",None).unwrap();
        assert!(sales::set_prices(&d,product,120_000,110_000,100_000).is_err());
        assert!(close_period(&d,"tháng-đã-khóa",40,50).is_err());
        let sale=sales::create_sale(&mut d,1,"retail",20,0,0,vec![sales::SaleInputLine{product_id:product,warehouse_id:warehouse,unit_id:unit,quantity_milli:1_000,unit_price:100_000}]).unwrap();
        assert!(sales::cancel_sale(&mut d,sale,21).is_err());
        assert_eq!(sales::list_sales(&d).unwrap().iter().find(|s|s.id==sale).unwrap().status,"posted");
        let request: i64=d.query_row("SELECT id FROM cancellation_requests WHERE document_type='sale' AND document_id=?1",[sale.to_string()],|r|r.get(0)).unwrap();
        set_current_user(&d,"Giám đốc Task10",DIRECTOR,"máy-giám-đốc",Some("2468")).unwrap();
        decide_cancellation(&mut d,request,false,22).unwrap();
        assert_eq!(sales::list_sales(&d).unwrap().iter().find(|s|s.id==sale).unwrap().status,"posted");
        let sale2=sales::create_sale(&mut d,1,"retail",30,0,0,vec![sales::SaleInputLine{product_id:product,warehouse_id:warehouse,unit_id:unit,quantity_milli:1_000,unit_price:100_000}]).unwrap();
        set_current_user(&d,"Kế toán Task10",ACCOUNTANT,"máy-kế-toán",None).unwrap();
        assert!(sales::cancel_sale(&mut d,sale2,31).is_err());
        let request2: i64=d.query_row("SELECT id FROM cancellation_requests WHERE document_type='sale' AND document_id=?1",[sale2.to_string()],|r|r.get(0)).unwrap();
        set_current_user(&d,"Giám đốc Task10",DIRECTOR,"máy-giám-đốc",Some("2468")).unwrap();
        decide_cancellation(&mut d,request2,true,32).unwrap();
        assert_eq!(sales::list_sales(&d).unwrap().iter().find(|s|s.id==sale2).unwrap().status,"cancelled");
        close_period(&d,"tháng-đã-khóa",40,50).unwrap();
        assert!(sales::create_sale(&mut d,1,"retail",45,0,0,vec![sales::SaleInputLine{product_id:product,warehouse_id:warehouse,unit_id:unit,quantity_milli:1_000,unit_price:100_000}]).is_err());
        let current=sales::create_sale(&mut d,1,"retail",51,0,0,vec![sales::SaleInputLine{product_id:product,warehouse_id:warehouse,unit_id:unit,quantity_milli:1_000,unit_price:100_000}]).unwrap();
        assert!(sales::list_sales(&d).unwrap().iter().find(|s|s.id==current).unwrap().lines[0].cost_value>=0);
        let actions: Vec<String>=d.prepare("SELECT action FROM audit_log ORDER BY id").unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert!(actions.iter().any(|a|a=="create") && actions.iter().any(|a|a=="approve_cancellation") && actions.iter().any(|a|a=="close_period"));
    }

    #[test]
    fn accountant_cannot_switch_to_director_without_or_with_wrong_pin() {
        let d = db();
        set_director_pin(&d, "Local director", "local", "2468").unwrap();
        set_current_user(&d, "Kế toán bảo vệ", ACCOUNTANT, "máy-kế", None).unwrap();
        assert!(set_current_user(&d, "Local director", DIRECTOR, "local", None).is_err());
        assert!(set_current_user(&d, "Local director", DIRECTOR, "local", Some("0000")).is_err());
        let action: String = d.query_row("SELECT action FROM audit_log WHERE action='failed_director_auth' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap();
        assert_eq!(action, "failed_director_auth");
        assert!(d.query_row::<String, _, _>("SELECT metadata_json FROM audit_log WHERE action='failed_director_auth' ORDER BY id DESC LIMIT 1", [], |row| row.get(0)).unwrap().contains("0000") == false);
    }

    #[test]
    fn correct_pin_switches_to_director_and_clear_pin_is_not_stored() {
        let d = db();
        set_director_pin(&d, "Local director", "local", "1357").unwrap();
        set_current_user(&d, "Kế toán bảo vệ", ACCOUNTANT, "máy-kế", None).unwrap();
        set_current_user(&d, "Local director", DIRECTOR, "local", Some("1357")).unwrap();
        assert_eq!(current_actor(&d).unwrap().role, DIRECTOR);
        let (hash, salt): (Vec<u8>, Vec<u8>) = d.query_row("SELECT director_pin_hash,director_pin_salt FROM app_users WHERE name='Local director'", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert!(!hash.is_empty() && !salt.is_empty());
        let dump: String = d.query_row("SELECT group_concat(CAST(director_pin_hash AS TEXT),'|') FROM app_users", [], |row| row.get(0)).unwrap_or_default();
        assert!(!dump.contains("1357"));
        let audit = serde_json::to_string(&list_audit(&d).unwrap()).unwrap();
        assert!(!audit.contains("1357"));
    }

    #[test]
    fn accountant_cannot_change_director_pin() {
        let d = db();
        set_director_pin(&d, "Local director", "local", "2468").unwrap();
        set_current_user(&d, "Kế toán bảo vệ", ACCOUNTANT, "máy-kế", None).unwrap();
        assert!(set_director_pin(&d, "Local director", "local", "9999").is_err());
        assert!(set_current_user(&d, "Local director", DIRECTOR, "local", Some("2468")).is_ok());
        assert!(set_current_user(&d, "Local director", DIRECTOR, "local", Some("9999")).is_err());
    }
}
