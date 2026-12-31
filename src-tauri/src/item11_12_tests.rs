//! Acceptance items 11/12. Every business fixture is invented.
use super::*;
use std::{net::{TcpListener, TcpStream}, time::Duration};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("wise-item11-12-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn item11_saved_server_restarts_via_desktop_setup() {
    let dir = TempDir::new("restart");
    let path = dir.0.join("server.sqlite3");
    let db = open_database(path.clone()).unwrap();
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    db.execute("INSERT INTO sync_state VALUES('machine_role','server')", []).unwrap();
    db.execute("INSERT INTO sync_state VALUES('server_bind_addr',?1)", [addr.to_string()]).unwrap();
    drop(db);
    drop(probe);
    let db = open_database(path.clone()).unwrap();
    let _runtime = setup_sync_server(&db, path);
    assert!(TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_ok(),
        "saved server must listen after desktop setup without a UI click");
}

fn save_server(db: &Connection, role: &str, address: &str) {
    db.execute("INSERT INTO sync_state VALUES('machine_role',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [role]).unwrap();
    db.execute("INSERT INTO sync_state VALUES('server_bind_addr',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [address]).unwrap();
}

#[test]
fn item11_unconfigured_and_client_never_autostart() {
    let dir = TempDir::new("no-server");
    let path = dir.0.join("client.sqlite3");
    let db = open_database(path.clone()).unwrap();
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    for role in [None, Some("client")] {
        if let Some(role) = role { save_server(&db, role, &addr.to_string()); }
        let runtime = setup_sync_server(&db, path.clone());
        assert!(runtime.status().listening_addr.is_none());
        assert!(runtime.status().error.is_none());
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
    }
}

#[test]
fn item11_manual_success_persists_and_restart_is_idempotent() {
    let dir = TempDir::new("manual");
    let path = dir.0.join("server.sqlite3");
    let db = open_database(path.clone()).unwrap();
    let mut runtime = setup_sync_server(&db, path.clone());
    let bound = runtime.start(&db, path.clone(), "127.0.0.1:0").unwrap();
    assert_eq!(runtime.status().configured_addr.as_deref(), Some(bound.as_str()));
    assert_eq!(runtime.start(&db, path.clone(), &bound).unwrap(), bound);
    assert!(runtime.start(&db, path.clone(), "127.0.0.1:0").unwrap_err().contains("đã chạy tại"));
    assert_eq!(runtime.status().listening_addr.as_deref(), Some(bound.as_str()));
    drop(runtime);
    drop(db);
    let db = open_database(path.clone()).unwrap();
    assert_eq!(db.query_row("SELECT value FROM sync_state WHERE key='machine_role'", [], |r| r.get::<_, String>(0)).unwrap(), "server");
    let mut runtime = setup_sync_server(&db, path.clone());
    assert!(runtime.status().error.is_none());
    assert_eq!(runtime.status().listening_addr.as_deref(), Some(bound.as_str()));
    assert_eq!(runtime.start(&db, path, &bound).unwrap(), bound);
    assert!(TcpStream::connect(bound).is_ok());
}

#[test]
fn item11_busy_port_and_invalid_address_keep_offline_and_allow_retry() {
    let dir = TempDir::new("bind-error");
    let path = dir.0.join("server.sqlite3");
    let mut db = open_database(path.clone()).unwrap();
    seed(&mut db, "FAKE-BIND");
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap().to_string();
    save_server(&db, "server", &address);
    let mut runtime = setup_sync_server(&db, path.clone());
    assert!(runtime.status().listening_addr.is_none());
    assert!(runtime.status().error.as_deref().unwrap().contains("Không tự mở được"));
    assert!(runtime.status().error.as_deref().unwrap().contains("offline"));
    // Startup bind failure does not block a real offline sale/outbox write.
    sell(&mut db);
    assert_eq!(sync::pending(&db).unwrap().len(), 1);
    drop(occupied);
    assert_eq!(runtime.start(&db, path.clone(), &address).unwrap(), address);
    assert!(runtime.status().error.is_none());
    drop(runtime);
    for invalid in ["invalid fixture address", "0.0.0.0:0", "[::]:0"] {
        save_server(&db, "server", invalid);
        let runtime = setup_sync_server(&db, path.clone());
        assert!(runtime.status().listening_addr.is_none());
        assert!(runtime.status().error.as_deref().unwrap().contains("Không tự mở được"));
    }
}

#[test]
fn item11_failed_manual_start_never_saves_server_role() {
    let dir = TempDir::new("save-failure");
    let path = dir.0.join("server.sqlite3");
    let db = open_database(path.clone()).unwrap();
    let mut runtime = setup_sync_server(&db, path.clone());
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    assert!(runtime.start(&db, path.clone(), &occupied.local_addr().unwrap().to_string()).is_err());
    assert_eq!(count(&db, "sync_state WHERE key='machine_role'"), 0);
    // Failure while persisting must roll back role and close the new listener.
    db.execute_batch("CREATE TRIGGER reject_server_setting BEFORE INSERT ON sync_state WHEN NEW.key='server_bind_addr' BEGIN SELECT RAISE(ABORT,'Fixture write failure'); END;").unwrap();
    assert!(runtime.start(&db, path, "127.0.0.1:0").is_err());
    assert_eq!(count(&db, "sync_state WHERE key='machine_role'"), 0);
    assert!(runtime.status().listening_addr.is_none());
}

fn seed(db: &mut Connection, device: &str) {
    governance::set_current_user(db, "Fixture director", "director", "FAKE-TILL", Some("2468")).unwrap();
    db.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'", [device]).unwrap();
    let w = catalog::save_warehouse(db, None, "FAKE-W", "Kho giả",).unwrap();
    let p = catalog::save_product(db, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let s = purchasing::save_supplier(db, None, "FAKE-S", "NCC giả").unwrap();
    purchasing::create_purchase(db, s, 100, "value", 0, 0, 0, vec![purchasing::PurchaseInputLine {
        product_id:p, warehouse_id:w, paid_quantity:10_000, free_quantity:0,
        goods_value:1_000_000, value_weight:1_000_000,
    }]).unwrap();
}

fn sell(db: &mut Connection) -> i64 {
    sync::create_sale_and_enqueue(db, 1, "retail", 200, 0, 50_000,
        vec![sales::SaleInputLine { product_id:1, warehouse_id:1,
            unit_id:catalog::units(db, 1).unwrap()[0].id,
            quantity_milli:2_000, unit_price:150_000 }]).unwrap()
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn state(db: &Connection, key: &str) -> String {
    db.query_row("SELECT value FROM sync_state WHERE key=?1", [key], |r| r.get(0)).unwrap()
}

fn assert_sale_totals(db: &Connection, quantity: i64, value: i64) {
    assert_eq!(count(db, "sales"), 1);
    assert_eq!(count(db, "sale_lines"), 1);
    assert_eq!(ledgers::customer_balance(db, 1).unwrap(), 250_000);
    assert_eq!(purchasing::balance(db, 1, 1).unwrap(), (quantity, value));
    let total: i64 = db.query_row("SELECT total FROM sales", [], |r| r.get(0)).unwrap();
    assert_eq!(total, 300_000);
    assert_eq!(count(db, "customer_entries WHERE kind='receivable' AND amount=300000"), 1);
    assert_eq!(count(db, "customer_entries WHERE kind='payment' AND amount=-50000"), 1);
}

fn verify_backup(artifact: &backup::BackupArtifact, own_device: &str, own_token: &str,
    foreign_token: &str, own_outbox: &str, foreign_outbox: &str) {
    use sha2::{Digest, Sha256};
    let bytes = fs::read(&artifact.path).unwrap();
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(actual, artifact.checksum);
    assert_eq!(fs::read_to_string(&artifact.checksum_path).unwrap().split_whitespace().next(), Some(actual.as_str()));
    assert!(!bytes.windows(foreign_token.len()).any(|w| w == foreign_token.as_bytes()),
        "foreign plaintext token must not appear in the backup bytes");
    let db = Connection::open_with_flags(&artifact.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert!(!db.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
    assert_eq!(state(&db, "device_id"), own_device);
    assert_eq!(state(&db, "device_token"), own_token);
    assert_eq!(db.query_row("SELECT COUNT(*) FROM sync_outbox WHERE device_id<>?1", [own_device], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let outbox_count = |id| db.query_row("SELECT COUNT(*) FROM sync_outbox WHERE global_id=?1", [id], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(outbox_count(own_outbox), 1);
    assert_eq!(outbox_count(foreign_outbox), 0);
}

#[test]
fn item12_two_file_offline_reconnect_replay_and_isolated_backups() {
    let dir = TempDir::new("two-files");
    let server_path = dir.0.join("server.sqlite3");
    let client_path = dir.0.join("client.sqlite3");
    let mut server = open_database(server_path.clone()).unwrap();
    let mut client = open_database(client_path.clone()).unwrap();
    seed(&mut server, "FAKE-SERVER");
    seed(&mut client, "FAKE-CLIENT");
    let code = sync::create_pairing_code(&server, 100).unwrap();
    let client_token = sync::pair_device(&server, &code, "FAKE-CLIENT", "Fixture director", "director", 101).unwrap();
    sync::store_paired_device(&client, &client_token, "Fixture director", "director").unwrap();
    let code = sync::create_pairing_code(&server, 102).unwrap();
    let server_token = sync::pair_device(&server, &code, "FAKE-SERVER", "Fixture director", "director", 103).unwrap();
    sync::store_paired_device(&server, &server_token, "Fixture director", "director").unwrap();
    // A server-only receipt makes pull observably different from local sale state.
    purchasing::create_purchase(&mut server, 1, 150, "value", 0, 0, 0,
        vec![purchasing::PurchaseInputLine { product_id:1, warehouse_id:1,
            paid_quantity:5_000, free_quantity:0, goods_value:500_000, value_weight:500_000 }]).unwrap();
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let offline_addr = probe.local_addr().unwrap();
    drop(probe);
    let sale = sell(&mut client);
    let original = sync::pending(&client).unwrap();
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].printed_number, "BH-FAKE-CLIENT-00000001");
    assert!(sync::sync_now(&mut client, offline_addr).unwrap_err().contains("hàng chờ"));
    assert_eq!(sync::pending(&client).unwrap(), original);
    assert_sale_totals(&client, 8_000, 800_000);
    drop(client);
    let mut client = open_database(client_path).unwrap();
    assert_eq!(sync::pending(&client).unwrap(), original);
    assert_eq!(sales::list_sales(&client).unwrap()[0].id, sale);
    assert_eq!(count(&server, "sales"), 0);
    assert_eq!(count(&server, "sync_processed"), 0);

    let listener = sync::start_server("127.0.0.1:0".parse().unwrap(), server_path).unwrap();
    let result = sync::sync_now(&mut client, listener.addr).unwrap();
    assert_eq!((result.pending, result.conflicts), (0, 0));
    assert!(result.stock_snapshot_at.is_some());
    assert_sale_totals(&server, 13_000, 1_300_000);
    assert_sale_totals(&client, 13_000, 1_300_000);
    assert_eq!(count(&server, "stock_entries"), 3);
    assert_eq!(count(&server, "customer_entries"), 2);
    assert_eq!(count(&server, "sync_processed"), 1);
    assert_eq!(sales::list_sales(&server).unwrap()[0].printed_number.as_deref(), Some(original[0].printed_number.as_str()));
    assert_eq!(sync::cost_adjustment(&server, &original[0].global_id, 0).unwrap(), Some(200_000));
    let replay = sync::PushRequest { protocol_version:sync::PROTOCOL_VERSION,
        device_id:"FAKE-CLIENT".into(), token:client_token.clone(), user_name:"Fixture director".into(),
        user_role:"director".into(), documents:original.clone() };
    for _ in 0..2 {
        let reply = sync::post_json(listener.addr, "/api/v1/sync/push", &serde_json::to_string(&replay).unwrap()).unwrap();
        let response: sync::PushResponse = serde_json::from_str(&reply).unwrap();
        assert_eq!(response.acks.len(), 1);
        assert!(response.acks[0].accepted && response.acks[0].already_present);
        assert_sale_totals(&server, 13_000, 1_300_000);
        assert_eq!(count(&server, "stock_entries"), 3);
        assert_eq!(count(&server, "customer_entries"), 2);
        assert_eq!(count(&server, "sync_processed"), 1);
    }
    assert_eq!(sync::sync_now(&mut client, listener.addr).unwrap().pending, 0);
    assert_sale_totals(&client, 13_000, 1_300_000);
    assert_eq!(sales::list_sales(&client).unwrap()[0].printed_number.as_deref(), Some(original[0].printed_number.as_str()));
    assert_eq!(count(&client, "sales"), 1);
    assert_eq!(count(&client, "stock_entries"), 2);
    assert_eq!(count(&client, "customer_entries"), 2);
    drop(listener);

    // Each machine now has distinct unacknowledged local work to protect in backup.
    for (db, amount, memo) in [(&mut server, 1_234, "Chi phí máy chủ giả"), (&mut client, 2_345, "Chi phí máy trạm giả")] {
        sync::create_expense_and_enqueue(db, ledgers::ExpenseInput { expense_type:"fuel".into(),
            expense_time:250, amount, memo:memo.into() }).unwrap();
    }
    let server_pending = sync::pending(&server).unwrap();
    let client_pending = sync::pending(&client).unwrap();
    assert_eq!(server_pending.len(), 1);
    assert_eq!(client_pending.len(), 1);
    let server_dir = dir.0.join("server-backups");
    let client_dir = dir.0.join("client-backups");
    backup::configure(&server, server_dir.to_str().unwrap(), 60, 7).unwrap();
    backup::configure(&client, client_dir.to_str().unwrap(), 60, 7).unwrap();
    let sb = backup::backup_now(&server, 300).unwrap();
    let cb = backup::backup_now(&client, 300).unwrap();
    assert_eq!(std::path::Path::new(&sb.path).parent(), Some(server_dir.as_path()));
    assert_eq!(std::path::Path::new(&cb.path).parent(), Some(client_dir.as_path()));
    verify_backup(&sb, "FAKE-SERVER", &server_token, &client_token, &server_pending[0].global_id, &original[0].global_id);
    verify_backup(&cb, "FAKE-CLIENT", &client_token, &server_token, &client_pending[0].global_id, &server_pending[0].global_id);
    // Server must retain the client's authorized token HASH, never its local token/outbox.
    assert_eq!(count(&server, "sync_devices WHERE device_id='FAKE-CLIENT'"), 1);

    for (db, artifact, pending, own_device, own_token) in [
        (&mut server, &sb, &server_pending, "FAKE-SERVER", &server_token),
        (&mut client, &cb, &client_pending, "FAKE-CLIENT", &client_token),
    ] {
        let history = count(db, "backup_history");
        let sidecar = fs::read(&artifact.checksum_path).unwrap();
        fs::write(&artifact.checksum_path, "invalid-fixture-checksum").unwrap();
        assert!(backup::restore(db, &artifact.path, None, 301).unwrap_err().to_string().contains("Checksum"));
        assert_eq!(count(db, "backup_history"), history);
        assert_eq!(sync::pending(db).unwrap(), *pending);
        assert_sale_totals(db, 13_000, 1_300_000);
        fs::write(&artifact.checksum_path, sidecar).unwrap();
        let restored = backup::restore(db, &artifact.path, None, 302).unwrap();
        assert_eq!(restored.pre_restore_backup.kind, "pre_restore");
        assert!(std::path::Path::new(&restored.pre_restore_backup.path).is_file());
        assert!(governance::current_actor(db).unwrap_err().to_string().contains("đăng nhập lại"));
        assert_eq!(sync::pending(db).unwrap(), *pending);
        assert_eq!(state(db, "device_id"), own_device);
        assert_eq!(state(db, "device_token"), *own_token);
        assert_sale_totals(db, 13_000, 1_300_000);
        governance::set_current_user(db, "Fixture director", "director", "FAKE-TILL", Some("2468")).unwrap();
        assert!(governance::require_director(db).is_ok());
        assert!(!db.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
    }
}
