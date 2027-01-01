//! Verified SQLite backup, restore and retention primitives for Task 12.

use rusqlite::{backup::Backup, params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fs, path::{Path, PathBuf}, thread, time::{Duration, SystemTime, UNIX_EPOCH}};
use tauri::Manager;

pub const DEFAULT_INTERVAL_SECONDS: i64 = 24 * 60 * 60;
pub const DEFAULT_RETENTION_COUNT: i64 = 7;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct BackupSettings { pub directory: Option<String>, pub interval_seconds: i64, pub retention_count: i64 }

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct BackupArtifact { pub path: String, pub checksum_path: String, pub checksum: String, pub created_at: i64, pub kind: String }

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RestoreResult { pub restored_from: String, pub pre_restore_backup: BackupArtifact, pub restored_at: i64 }

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct BackupStatus { pub settings: BackupSettings, pub last_backup: Option<BackupArtifact> }

pub fn unix_now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64 }

fn invalid(message: impl Into<String>) -> rusqlite::Error { rusqlite::Error::InvalidParameterName(message.into()) }

pub fn migrate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS backup_settings(id INTEGER PRIMARY KEY CHECK(id=1),directory TEXT,interval_seconds INTEGER NOT NULL,retention_count INTEGER NOT NULL);\nCREATE TABLE IF NOT EXISTS backup_history(id INTEGER PRIMARY KEY,path TEXT NOT NULL,checksum_path TEXT NOT NULL,checksum TEXT NOT NULL,created_at INTEGER NOT NULL,kind TEXT NOT NULL,verified INTEGER NOT NULL CHECK(verified IN(0,1)));\nCREATE INDEX IF NOT EXISTS backup_history_time_idx ON backup_history(created_at,id);")?;
    db.execute("INSERT OR IGNORE INTO backup_settings(id,interval_seconds,retention_count) VALUES(1,?1,?2)", params![DEFAULT_INTERVAL_SECONDS, DEFAULT_RETENTION_COUNT])?;
    Ok(())
}

pub fn settings(db: &Connection) -> rusqlite::Result<BackupSettings> {
    migrate(db)?;
    db.query_row("SELECT directory,interval_seconds,retention_count FROM backup_settings WHERE id=1", [], |r| Ok(BackupSettings { directory:r.get(0)?, interval_seconds:r.get(1)?, retention_count:r.get(2)? }))
}

pub fn configure(db: &Connection, directory: &str, interval_seconds: i64, retention_count: i64) -> rusqlite::Result<BackupSettings> {
    migrate(db)?;
    if directory.trim().is_empty() { return Err(invalid("Hãy chọn thư mục sao lưu trước khi bật sao lưu tự động.")); }
    if interval_seconds < 60 { return Err(invalid("Khoảng sao lưu tối thiểu là 60 giây.")); }
    if retention_count < 1 { return Err(invalid("Phải giữ ít nhất một thế hệ sao lưu.")); }
    let path = Path::new(directory.trim());
    fs::create_dir_all(path).map_err(|e| invalid(format!("Không tạo được thư mục sao lưu: {e}")))?;
    db.execute("UPDATE backup_settings SET directory=?1,interval_seconds=?2,retention_count=?3 WHERE id=1", params![path.to_string_lossy().to_string(), interval_seconds, retention_count])?;
    settings(db)
}

fn sha256_file(path: &Path) -> rusqlite::Result<String> {
    let bytes = fs::read(path).map_err(|e| invalid(format!("Không đọc được bản sao lưu: {e}")))?;
    let mut hasher = Sha256::new(); hasher.update(bytes); Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

fn integrity_check(db: &Connection) -> rusqlite::Result<()> {
    let result:String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if result != "ok" { return Err(invalid(format!("Bản sao SQLite không toàn vẹn: {result}"))); }
    Ok(())
}

fn unique_backup_path(directory: &Path, now: i64, kind: &str) -> PathBuf {
    let prefix = if kind == "manual" { "wise-backup" } else { "wise-pre-restore" };
    let mut path = directory.join(format!("{prefix}-{now}.sqlite3"));
    let mut suffix = 1;
    while path.exists() { path = directory.join(format!("{prefix}-{now}-{suffix}.sqlite3")); suffix += 1; }
    path
}

fn enforce_retention(directory: &Path, retention: i64) -> rusqlite::Result<()> {
    let mut files = fs::read_dir(directory).map_err(|e| invalid(format!("Không đọc được thư mục sao lưu: {e}")))?
        .filter_map(Result::ok).map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("wise-backup-") && n.ends_with(".sqlite3"))).collect::<Vec<_>>();
    files.sort();
    let keep = retention.max(1) as usize;
    if files.len() > keep { let remove_count=files.len()-keep; for path in files.into_iter().take(remove_count) { let _ = fs::remove_file(&path); let _ = fs::remove_file(path.with_extension("sha256")); } }
    Ok(())
}

fn create_snapshot(db: &Connection, directory: &Path, retention: i64, now: i64, kind: &str) -> rusqlite::Result<BackupArtifact> {
    fs::create_dir_all(directory).map_err(|e| invalid(format!("Không tạo được thư mục sao lưu: {e}")))?;
    let path = unique_backup_path(directory, now, kind);
    let mut destination = Connection::open(&path)?;
    Backup::new(db, &mut destination)?.run_to_completion(128, Duration::from_millis(1), None)?;
    integrity_check(&destination)?;
    drop(destination);
    let checksum = sha256_file(&path)?;
    let checksum_path = path.with_extension("sha256");
    fs::write(&checksum_path, format!("{checksum}  {}\n", path.file_name().unwrap_or_default().to_string_lossy())).map_err(|e| invalid(format!("Không ghi được checksum: {e}")))?;
    let artifact = BackupArtifact { path:path.to_string_lossy().to_string(), checksum_path:checksum_path.to_string_lossy().to_string(), checksum, created_at:now, kind:kind.to_string() };
    db.execute("INSERT INTO backup_history(path,checksum_path,checksum,created_at,kind,verified) VALUES(?1,?2,?3,?4,?5,1)", params![artifact.path,artifact.checksum_path,artifact.checksum,artifact.created_at,artifact.kind])?;
    if kind == "manual" { enforce_retention(directory, retention)?; }
    Ok(artifact)
}

pub fn backup_now(db: &Connection, now: i64) -> rusqlite::Result<BackupArtifact> {
    let s = settings(db)?;
    let directory = s.directory.ok_or_else(|| invalid("Chưa chọn thư mục sao lưu."))?;
    create_snapshot(db, Path::new(&directory), s.retention_count, now, "manual")
}

fn validate_source(path: &Path) -> rusqlite::Result<Connection> {
    if !path.is_file() { return Err(invalid("Không tìm thấy bản sao lưu.")); }
    let checksum_path = path.with_extension("sha256");
    let expected = fs::read_to_string(&checksum_path).map_err(|_| invalid("Bản sao lưu thiếu tệp checksum; từ chối khôi phục."))?.split_whitespace().next().unwrap_or("").to_string();
    let actual = sha256_file(path)?;
    if expected.is_empty() || expected != actual { return Err(invalid("Checksum bản sao lưu không khớp; dữ liệu hiện tại chưa bị thay đổi.")); }
    let source = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    integrity_check(&source)?;
    Ok(source)
}

// Restore supplements missing rows instead of rolling back append-only history.
// Both databases are private candidates until every reconciliation check passes.
fn table_exists(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [name], |r| r.get(0))
}

fn migrate_recovery(db: &Connection) -> rusqlite::Result<()> {
    crate::write_intent::migrate(db)?;
    crate::governance::migrate(db)?;
    if table_exists(db, "warehouses")? {
        for migrate in [crate::catalog::migrate, crate::purchasing::migrate,
            crate::sales::migrate, crate::sync::migrate, crate::transfers::migrate,
            crate::ledgers::migrate, crate::stocktake::migrate] { migrate(db)?; }
    }
    migrate(db)
}

fn identifier(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }

fn columns(db: &Connection, table: &str) -> rusqlite::Result<Vec<(String, i64)>> {
    db.prepare(&format!("PRAGMA table_info({})", identifier(table)))?
        .query_map([], |r| Ok((r.get(1)?, r.get(5)?)))?.collect()
}

// The current version wins for mutable state. Immutable content must agree on
// every shared primary key; a divergent fork is never silently overwritten.
fn mutable_column(table: &str, column: &str, incoming: &rusqlite::types::Value, current: &rusqlite::types::Value) -> bool {
    match table {
        "sales" | "purchases" | "expenses" | "transfers" | "returns" |
        "customer_payments" | "supplier_payments" | "customer_opening_payments" |
        "supplier_opening_payments" => {
            // An older snapshot may lag the retained current document. A
            // newer cancellation/receipt cannot be merged while keeping an
            // older status: its appended entries would allow double posting.
            column == "status" && matches!((incoming, current),
                (rusqlite::types::Value::Text(old), rusqlite::types::Value::Text(new))
                if matches!((old.as_str(), new.as_str()),
                    ("posted", "cancelled") | ("awaiting_receipt", "received" | "cancelled") |
                    ("received", "cancelled")))
        },
        "sync_outbox" => matches!(column, "status" | "attempts" | "last_error" | "warehouse_confirmation"),
        "sync_processed" => column == "result_json",
        "sync_cancellations" => column == "applied",
        "sync_conflicts" => matches!(column, "status" | "resolution" | "applied_amount" | "excess_amount" | "resolved_at"),
        "sync_refunds" => {
            // Same rule as documents: an older pending snapshot may lag a
            // retained paid refund, but a newer paid snapshot cannot merge
            // into a pending row or the refund could be confirmed twice.
            match column {
                "status" => matches!((incoming, current),
                    (rusqlite::types::Value::Text(old), rusqlite::types::Value::Text(new))
                    if old == "pending" && new == "paid"),
                "paid_at" => matches!((incoming, current),
                    (rusqlite::types::Value::Null, rusqlite::types::Value::Integer(_))),
                _ => false,
            }
        },
        "cancellation_requests" => matches!(column, "status" | "decided_by" | "decided_at" | "reason"),
        // These tables represent current configuration/derived state, not history.
        "app_users" => !matches!(column, "id" | "name" | "machine_id"),
        "sync_devices" => column != "device_id",
        "warehouses" | "products" | "customers" | "suppliers" => column != "id" && column != "code",
        "product_units" => !matches!(column, "id" | "product_id" | "name" | "numerator" | "denominator" | "is_base"),
        "product_groups" => column != "id",
        "product_prices" | "stock_balances" | "sync_cost_adjustments" |
        "sync_negative_stock" | "sync_stock_adjustments" | "sync_server_stock" |
        "sync_customer_adjustments" | "sync_supplier_adjustments" | "sync_supplier_refunds" |
        "period_closures" | "sync_period_closures" | "warranty_serials" |
        "legacy_import_batches" | "backup_history" => true,
        _ => false,
    }
}

fn merge_audit(candidate: &Connection, source: &Connection, cols: &[(String, i64)]) -> rusqlite::Result<()> {
    use rusqlite::{params_from_iter, types::Value};
    // Audit row IDs are local addresses. Match complete events and their
    // multiplicity, retaining every current row and assigning new IDs only to
    // missing events. A repeat restore must not append the same events again.
    let fields: Vec<_> = cols.iter().filter(|(c, _)| c != "id").collect();
    let names = fields.iter().map(|(c, _)| identifier(c)).collect::<Vec<_>>().join(",");
    let predicate = fields.iter().enumerate().map(|(i, (c, _))| format!("{} IS ?{}", identifier(c), i + 1)).collect::<Vec<_>>().join(" AND ");
    let marks = (1..=fields.len()).map(|n| format!("?{n}")).collect::<Vec<_>>().join(",");
    let mut input = source.prepare(&format!("SELECT {names},COUNT(*) FROM audit_log GROUP BY {names}"))?;
    let mut find = candidate.prepare(&format!("SELECT COUNT(*) FROM audit_log WHERE {predicate}"))?;
    let mut insert = candidate.prepare(&format!("INSERT INTO audit_log({names}) VALUES({marks})"))?;
    let mut rows = input.query([])?;
    while let Some(row) = rows.next()? {
        let values: Vec<Value> = (0..fields.len()).map(|i| row.get(i)).collect::<rusqlite::Result<_>>()?;
        let source_count: i64 = row.get(fields.len())?;
        let current_count: i64 = find.query_row(params_from_iter(&values), |r| r.get(0))?;
        for _ in current_count..source_count { insert.execute(params_from_iter(&values))?; }
    }
    Ok(())
}

fn merge_table(candidate: &Connection, source: &Connection, table: &str) -> rusqlite::Result<()> {
    use rusqlite::{params_from_iter, types::Value};
    let cols = columns(source, table)?;
    if cols != columns(candidate, table)? || cols.is_empty() {
        return Err(invalid(format!("Cấu trúc bản sao không tương thích: {table}; dữ liệu hiện tại được giữ nguyên.")));
    }
    if table == "audit_log" { return merge_audit(candidate, source, &cols); }
    let names = cols.iter().map(|(c, _)| identifier(c)).collect::<Vec<_>>().join(",");
    let keys: Vec<usize> = cols.iter().enumerate().filter_map(|(i, (_, pk))| (*pk > 0).then_some(i)).collect();
    // Legacy fixture tables without a PK are matched by their complete row.
    let keys = if keys.is_empty() { (0..cols.len()).collect() } else { keys };
    let predicate = keys.iter().enumerate().map(|(n, i)| format!("{} IS ?{}", identifier(&cols[*i].0), n + 1)).collect::<Vec<_>>().join(" AND ");
    let sql = format!("SELECT {names} FROM {}", identifier(table));
    let mut input = source.prepare(&sql)?;
    let mut find = candidate.prepare(&format!("{sql} WHERE {predicate}"))?;
    let marks = (1..=cols.len()).map(|n| format!("?{n}")).collect::<Vec<_>>().join(",");
    let mut insert = candidate.prepare(&format!("INSERT INTO {}({names}) VALUES({marks})", identifier(table)))?;
    let mut rows = input.query([])?;
    while let Some(row) = rows.next()? {
        let mut incoming: Vec<Value> = (0..cols.len()).map(|i| row.get(i)).collect::<rusqlite::Result<_>>()?;
        let present: Option<Vec<Value>> = find.query_row(params_from_iter(keys.iter().map(|i| &incoming[*i])), |r| {
            (0..cols.len()).map(|i| r.get(i)).collect()
        }).optional()?;
        if let Some(present) = present {
            if cols.iter().enumerate().any(|(i, (col, _))| incoming[i] != present[i] && !mutable_column(table, col, &incoming[i], &present[i])) {
                return Err(invalid(format!("Bản sao xung đột lịch sử tại {table}; không thay đổi dữ liệu hiện tại.")));
            }
        } else {
            // Backup-only identities are history, never a fresh authority grant.
            if let Some(i) = cols.iter().position(|(c, _)| (table == "app_users" && c == "active") || (table == "sync_devices" && c == "revoked")) {
                incoming[i] = Value::Integer(if table == "app_users" { 0 } else { 1 });
            }
            insert.execute(params_from_iter(&incoming)).map_err(|_| invalid(format!("Bản sao xung đột khóa tại {table}; không thay đổi dữ liệu hiện tại.")))?;
        }
    }
    Ok(())
}

fn recovery_state(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    if !table_exists(db, "sync_state")? { return Ok(None); }
    db.query_row("SELECT value FROM sync_state WHERE key=?1", [key], |r| r.get(0)).optional()
}

fn preserve_number_floor(candidate: &Connection, source: &Connection) -> rusqlite::Result<()> {
    let Some(device) = recovery_state(candidate, "device_id")? else { return Ok(()); };
    let mut floor = 0i64;
    for db in [candidate, source] {
        if recovery_state(db, "device_id")?.as_deref() == Some(&device) {
            if let Some(sequence) = recovery_state(db, "local_sequence")? {
                let sequence: i64 = sequence.parse().map_err(|_| invalid("Bộ đếm phiếu không hợp lệ; từ chối khôi phục."))?;
                if sequence < 0 { return Err(invalid("Bộ đếm phiếu không hợp lệ; từ chối khôi phục.")); }
                floor = floor.max(sequence);
            }
        }
    }
    let prefix = format!("BH-{device}-");
    let mut stmt = candidate.prepare("SELECT printed_number FROM sync_outbox WHERE device_id=?1")?;
    for number in stmt.query_map([&device], |r| r.get::<_, String>(0))? {
        let number = number?;
        let sequence: i64 = number.strip_prefix(&prefix).and_then(|n| n.parse().ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid("Số phiếu không hợp lệ; từ chối khôi phục."))?;
        floor = floor.max(sequence);
    }
    candidate.execute("INSERT INTO sync_state VALUES('local_sequence',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [floor.to_string()])?;
    Ok(())
}

fn prepare_recovery(db: &Connection, source: &Connection) -> rusqlite::Result<Connection> {
    let mut candidate = Connection::open_in_memory()?;
    Backup::new(db, &mut candidate)?.run_to_completion(128, Duration::from_millis(1), None)?;
    migrate_recovery(&candidate)?;
    let mut archive = Connection::open_in_memory()?;
    Backup::new(source, &mut archive)?.run_to_completion(128, Duration::from_millis(1), None)?;
    migrate_recovery(&archive)?;
    if recovery_state(&candidate, "device_id")? != recovery_state(&archive, "device_id")? && table_exists(&archive, "sync_outbox")? {
        let pending: bool = archive.query_row("SELECT EXISTS(SELECT 1 FROM sync_outbox WHERE status<>'acked')", [], |r| r.get(0))?;
        if pending { return Err(invalid("Bản sao khác máy còn phiếu chưa ACK; phải khôi phục trên máy gốc, không được đổi mã phiếu.")); }
    }
    let tables = archive.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?
        .query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    // Foreign keys are checked over the complete private candidate, allowing
    // parent/child rows to be inserted without disabling any history trigger.
    candidate.execute_batch("PRAGMA foreign_keys=OFF;")?;
    for table in tables {
        if matches!(table.as_str(), "current_user" | "local_session" | "sync_state" | "write_context" |
            "sync_pairing" | "sync_pull_rows" | "sync_pull_sessions" | "backup_settings" |
            "sync_negative_stock" | "sync_cost_adjustments" | "sync_server_stock" |
            "sync_stock_adjustments" | "sync_customer_adjustments" | "sync_supplier_adjustments" |
            "sync_supplier_refunds" | "sync_period_closures" | "sync_ageing_rows") { continue; }
        merge_table(&candidate, &archive, &table)?;
    }
    if table_exists(&candidate, "sync_outbox")? {
        candidate.execute("UPDATE sync_outbox SET status='pending' WHERE status IN('sent','failed')", [])?;
        candidate.execute("UPDATE sync_pairing SET used=1", [])?;
        // Never claim complete debt coverage after recovery changes local history.
        candidate.execute("DELETE FROM sync_ageing_rows", [])?;
        candidate.execute("DELETE FROM sync_state WHERE key IN('ageing_snapshot_id','ageing_snapshot_at','ageing_pull_state')", [])?;
        // Never resume a paged pre-restore snapshot.
        candidate.execute("DELETE FROM sync_pull_rows", [])?;
        if table_exists(&candidate, "sync_pull_sessions")? { candidate.execute("DELETE FROM sync_pull_sessions", [])?; }
        preserve_number_floor(&candidate, &archive)?;
        crate::sync::recompute_cost_adjustments(&candidate)?;
    }
    candidate.execute_batch("PRAGMA foreign_keys=ON;")?;
    let broken = candidate.prepare("PRAGMA foreign_key_check")?.exists([])?;
    if broken { return Err(invalid("Bản sao xung đột liên kết chứng từ; dữ liệu hiện tại được giữ nguyên.")); }
    integrity_check(&candidate)?;
    Ok(candidate)
}

pub fn restore(db: &mut Connection, backup_path: &str, pre_restore_directory: Option<&str>, now: i64) -> rusqlite::Result<RestoreResult> {
    crate::governance::require_director(db)?;
    let source_path = Path::new(backup_path);
    let source = validate_source(source_path)?;
    let candidate = prepare_recovery(db, &source)?;
    let settings = settings(db)?;
    let directory = pre_restore_directory.map(PathBuf::from).or_else(|| settings.directory.map(PathBuf::from)).ok_or_else(|| invalid("Hãy chọn thư mục để tạo bản sao trước khi khôi phục."))?;
    let pre = create_snapshot(db, &directory, settings.retention_count, now, "pre_restore")?;
    candidate.execute("INSERT INTO backup_history(path,checksum_path,checksum,created_at,kind,verified) VALUES(?1,?2,?3,?4,?5,1)", params![pre.path,pre.checksum_path,pre.checksum,pre.created_at,pre.kind])?;
    crate::governance::audit(&candidate, "restore", "database", &source_path.to_string_lossy(), "{}")?;
    candidate.execute("UPDATE local_session SET needs_login=1 WHERE id=1", [])?;
    if table_exists(&candidate,"write_context")? {candidate.execute("UPDATE write_context SET dataset=lower(hex(randomblob(16))),session=lower(hex(randomblob(16))) WHERE id=1",[])?;}
    let restore_result = (|| {
        Backup::new(&candidate, db)?.run_to_completion(128, Duration::from_millis(1), None)?;
        integrity_check(db)
    })();
    if let Err(error) = restore_result {
        let previous = Connection::open(&pre.path)?;
        Backup::new(&previous, db)?.run_to_completion(128, Duration::from_millis(1), None)?;
        integrity_check(db)?;
        return Err(error);
    }
    Ok(RestoreResult { restored_from:source_path.to_string_lossy().to_string(), pre_restore_backup:pre, restored_at:now })
}

pub fn status(db: &Connection) -> rusqlite::Result<BackupStatus> {
    let settings = settings(db)?;
    let last = db.query_row("SELECT path,checksum_path,checksum,created_at,kind FROM backup_history WHERE verified=1 ORDER BY created_at DESC,id DESC LIMIT 1", [], |r| Ok(BackupArtifact{path:r.get(0)?,checksum_path:r.get(1)?,checksum:r.get(2)?,created_at:r.get(3)?,kind:r.get(4)?})).optional()?;
    Ok(BackupStatus { settings, last_backup:last })
}

pub fn spawn_scheduler(app: tauri::AppHandle) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(60));
        let state = app.state::<crate::Database>();
        let Ok(db) = state.0.lock() else { continue };
        let Ok(s) = settings(&db) else { continue };
        let Some(directory) = s.directory else { continue };
        let due = db.query_row("SELECT COALESCE(MAX(created_at),0) FROM backup_history WHERE kind='manual'", [], |r| r.get::<_,i64>(0)).unwrap_or(0);
        if unix_now() - due >= s.interval_seconds { let _ = create_snapshot(&db, Path::new(&directory), s.retention_count, unix_now(), "manual"); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn tempdir(name:&str) -> PathBuf { let path=std::env::temp_dir().join(format!("wise-task12-{name}-{}",std::process::id())); let _=fs::remove_dir_all(&path); fs::create_dir_all(&path).unwrap(); path }

    fn db() -> Connection { let db=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap(); db.execute_batch("CREATE TABLE products(code TEXT PRIMARY KEY,name TEXT);CREATE TABLE stock_balances(product_code TEXT,quantity INTEGER,value INTEGER);CREATE TABLE customer_debts(customer_code TEXT,amount INTEGER);").unwrap(); db }
    fn configured(db:&Connection, dir:&Path) { configure(db,dir.to_str().unwrap(),60,2).unwrap(); }

    #[test]
    fn backup_restore_preserves_fake_products_stock_and_debt() {
        let dir=tempdir("restore"); let mut db=db(); configured(&db,&dir);
        db.execute("INSERT INTO products VALUES('P-FAKE','Ống giả')",[]).unwrap(); db.execute("INSERT INTO stock_balances VALUES('P-FAKE',1250,250000)",[]).unwrap(); db.execute("INSERT INTO customer_debts VALUES('C-FAKE',90000)",[]).unwrap();
        let original=(db.query_row("SELECT * FROM products",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),db.query_row("SELECT * FROM stock_balances",[],|r|Ok((r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).unwrap(),db.query_row("SELECT amount FROM customer_debts",[],|r|r.get::<_,i64>(0)).unwrap());
        let artifact=backup_now(&db,100).unwrap(); db.execute("DELETE FROM products",[]).unwrap(); db.execute("DELETE FROM stock_balances",[]).unwrap(); db.execute("DELETE FROM customer_debts",[]).unwrap();
        restore(&mut db,&artifact.path,Some(dir.to_str().unwrap()),101).unwrap();
        let got=(db.query_row("SELECT * FROM products",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),db.query_row("SELECT * FROM stock_balances",[],|r|Ok((r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).unwrap(),db.query_row("SELECT amount FROM customer_debts",[],|r|r.get::<_,i64>(0)).unwrap()); assert_eq!(got,original);
    }

    #[test]
    fn bad_checksum_is_rejected_without_touching_current_data() { let dir=tempdir("checksum"); let mut db=db(); configured(&db,&dir); db.execute("INSERT INTO products VALUES('CURRENT','Hiện tại')",[]).unwrap(); let artifact=backup_now(&db,200).unwrap(); fs::write(&artifact.path,b"tampered").unwrap(); assert!(restore(&mut db,&artifact.path,None,201).is_err()); assert_eq!(db.query_row("SELECT code FROM products",[],|r|r.get::<_,String>(0)).unwrap(),"CURRENT"); }

    #[test]
    fn restore_creates_pre_restore_backup_and_enforces_roles() { let dir=tempdir("roles"); let mut db=db(); configured(&db,&dir); crate::governance::migrate(&db).unwrap(); crate::governance::set_director_pin(&db,"Local director","local","1234").unwrap(); let artifact=backup_now(&db,300).unwrap(); crate::governance::set_current_user(&db,"Kế toán","accountant","fake-machine",None).unwrap(); assert!(restore(&mut db,&artifact.path,None,301).is_err()); crate::governance::set_current_user(&db,"Local director","director","local",Some("1234")).unwrap(); let result=restore(&mut db,&artifact.path,None,302).unwrap(); assert_eq!(result.pre_restore_backup.kind,"pre_restore"); assert!(Path::new(&result.pre_restore_backup.path).exists()); }

    #[test]
    fn retention_removes_oldest_and_keeps_newest() { let dir=tempdir("retention"); let db=db(); configured(&db,&dir); let a=backup_now(&db,1).unwrap(); let b=backup_now(&db,2).unwrap(); let c=backup_now(&db,3).unwrap(); assert!(!Path::new(&a.path).exists()); assert!(Path::new(&b.path).exists()); assert!(Path::new(&c.path).exists()); }
}

#[cfg(test)]
#[path = "backup_gate5_tests.rs"]
mod gate5_tests;
