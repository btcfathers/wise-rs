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

pub fn restore(db: &mut Connection, backup_path: &str, pre_restore_directory: Option<&str>, now: i64) -> rusqlite::Result<RestoreResult> {
    crate::governance::require_director(db)?;
    let source_path = Path::new(backup_path);
    let source = validate_source(source_path)?;
    let settings = settings(db)?;
    let directory = pre_restore_directory.map(PathBuf::from).or_else(|| settings.directory.map(PathBuf::from)).ok_or_else(|| invalid("Hãy chọn thư mục để tạo bản sao trước khi khôi phục."))?;
    let pre = create_snapshot(db, &directory, settings.retention_count, now, "pre_restore")?;
    let restore_result = (|| {
        Backup::new(&source, db)?.run_to_completion(128, Duration::from_millis(1), None)?;
        integrity_check(db)?;
        migrate(db)?;
        db.execute("INSERT INTO backup_history(path,checksum_path,checksum,created_at,kind,verified) VALUES(?1,?2,?3,?4,?5,1)", params![pre.path,pre.checksum_path,pre.checksum,pre.created_at,pre.kind])?;
        crate::governance::audit(db, "restore", "database", &source_path.to_string_lossy(), "{}")?;
        Ok::<(), rusqlite::Error>(())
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
    fn tempdir(name:&str) -> PathBuf { let path=std::env::temp_dir().join(format!("wise-task12-{name}-{}",std::process::id())); let _=fs::remove_dir_all(&path); fs::create_dir_all(&path).unwrap(); path }

    fn db() -> Connection { let db=Connection::open_in_memory().unwrap(); db.execute_batch("CREATE TABLE products(code TEXT PRIMARY KEY,name TEXT);CREATE TABLE stock_balances(product_code TEXT,quantity INTEGER,value INTEGER);CREATE TABLE customer_debts(customer_code TEXT,amount INTEGER);").unwrap(); db }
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
