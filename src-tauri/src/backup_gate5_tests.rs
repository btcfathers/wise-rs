//! Gate 5 restore regressions. All fixtures, identities and amounts are invented.
use super::*;
use crate::{catalog, governance as g, ledgers, purchasing, sales, stocktake, sync, transfers};
use std::net::TcpListener;

fn fixture(name: &str) -> (Connection, PathBuf) {
    let dir = tests::tempdir(name);
    let db = Connection::open(dir.join("live.sqlite3")).unwrap();
    g::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap();
    for migrate in [g::migrate, catalog::migrate, purchasing::migrate, sales::migrate,
        sync::migrate, transfers::migrate, ledgers::migrate, stocktake::migrate, super::migrate] {
        migrate(&db).unwrap();
    }
    db.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'", [format!("FAKE-{name}")]).unwrap();
    g::set_director_pin(&db, "Local director", "local", "1234").unwrap();
    configure(&db, dir.to_str().unwrap(), 60, 20).unwrap();
    (db, dir)
}

#[test]
fn item9_restore_legacy_sha_snapshot_keeps_current_argon2_pin_and_closed_session() {
    use sha2::{Digest, Sha256};
    let (mut db, _) = fixture("item9-old-pin");
    let salt = vec![7u8; 16];
    let mut sha = Sha256::new(); sha.update(&salt); sha.update(b"1234");
    db.execute("UPDATE app_users SET director_pin_hash=?1,director_pin_salt=?2 WHERE name='Local director'", params![sha.finalize().to_vec(),salt]).unwrap();
    // A real pre-item9 snapshot has neither PHC storage nor the new login principal.
    db.execute_batch("DROP TABLE local_session;
        CREATE TABLE local_session(id INTEGER PRIMARY KEY CHECK(id=1),needs_login INTEGER NOT NULL CHECK(needs_login IN(0,1)));
        INSERT INTO local_session VALUES(1,0);").unwrap();
    let old = backup_now(&db, 800).unwrap();
    login(&db, "1234");
    g::set_director_pin(&db, "Local director", "local", "5678").unwrap();
    let current: Vec<u8> = db.query_row("SELECT director_pin_hash FROM app_users WHERE name='Local director'", [], |r| r.get(0)).unwrap();
    assert!(current.starts_with(b"$argon2id$"));
    restore(&mut db, &old.path, None, 801).unwrap();
    let retained: Vec<u8> = db.query_row("SELECT director_pin_hash FROM app_users WHERE name='Local director'", [], |r| r.get(0)).unwrap();
    assert_eq!(retained, current);
    assert!(g::current_actor(&db).unwrap_err().to_string().contains("đăng nhập lại"));
    assert!(g::set_current_user(&db, "Local director", "director", "local", Some("1234")).is_err());
    assert!(g::set_current_user(&db, "Giám đốc mới giả", "director", "FAKE", Some("1234")).is_err());
    login(&db, "5678");
    assert!(g::require_director(&db).is_ok());
}

fn login(db: &Connection, pin: &str) {
    g::set_current_user(db, "Local director", "director", "local", Some(pin)).unwrap();
}
fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}
fn rows(db: &Connection, table: &str) -> Vec<Vec<rusqlite::types::Value>> {
    let mut st = db.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
    let n = st.column_count();
    let result = st.query_map([], |r| (0..n).map(|i| r.get(i)).collect()).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    result
}
fn pair(server: &Connection, client: &Connection) -> String {
    let device: String = client.query_row("SELECT value FROM sync_state WHERE key='device_id'", [], |r| r.get(0)).unwrap();
    let code = sync::create_pairing_code(server, 100).unwrap();
    let token = sync::pair_device(server, &code, &device, "Local director", "director", 101).unwrap();
    sync::store_paired_device(client, &token, "Local director", "director").unwrap();
    token
}
fn request(device: &str, token: &str, role: &str) -> sync::PushRequest {
    sync::PushRequest { protocol_version: sync::PROTOCOL_VERSION, device_id: device.into(), token: token.into(),
        user_name: "Local director".into(), user_role: role.into(), documents: vec![] }
}
fn rejected(db: &mut Connection, device: &str, token: &str, role: &str) {
    let err = sync::apply_push(db, &request(device, token, role), 110).unwrap_err().to_string();
    assert!(err.contains("thu hồi") || err.contains("không khớp"), "{err}");
    let pull = sync::PullRequest { device_id: device.into(), token: token.into(), user_name: "Local director".into(),
        user_role: role.into(), offset: 0, snapshot_id: None,ageing_version:None };
    assert!(sync::apply_pull(db, &pull, 110).is_err());
}
fn expense(db: &mut Connection, time: i64) {
    sync::create_expense_and_enqueue(db, ledgers::ExpenseInput { expense_type: "fuel".into(),
        expense_time: time, amount: 12_345, memo: "Chi phí giả".into() }).unwrap();
}

#[test]
fn gate5b_restore_newer_sale_cancellation_is_atomic_and_cannot_cancel_twice() {
    let (mut newer, _) = fixture("newer-cancel");
    let w = catalog::save_warehouse(&newer, None, "FAKE-W", "Kho giả").unwrap();
    let p = catalog::save_product(&newer, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let u = catalog::units(&newer, p).unwrap()[0].id;
    let supplier = purchasing::save_supplier(&newer, None, "FAKE-S", "NCC giả").unwrap();
    purchasing::create_purchase(&mut newer, supplier, 100, "value", 0, 0, 0,
        vec![purchasing::PurchaseInputLine { product_id: p, warehouse_id: w,
            paid_quantity: 10_000, free_quantity: 0, goods_value: 1_000_000,
            value_weight: 1_000_000 }]).unwrap();
    let sale = sync::create_sale_and_enqueue(&mut newer, 1, "retail", 101, 0, 0,
        vec![sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u,
            quantity_milli: 1_000, unit_price: 150_000 }]).unwrap();
    assert_eq!(ledgers::customer_balance(&newer, 1).unwrap(), 150_000);
    let before_cancel = backup_now(&newer, 102).unwrap();
    let source = validate_source(Path::new(&before_cancel.path)).unwrap();
    let mut current = Connection::open_in_memory().unwrap();
    Backup::new(&source, &mut current).unwrap()
        .run_to_completion(128, Duration::from_millis(1), None).unwrap();
    sync::cancel_sale_and_enqueue(&mut newer, sale, 103).unwrap();
    assert_eq!(sales::list_sales(&newer).unwrap()[0].status, "cancelled");
    assert_eq!(ledgers::customer_balance(&newer, 1).unwrap(), 0);
    assert_eq!(purchasing::balance(&newer, p, w).unwrap(), (10_000, 1_000_000));
    let after_cancel = backup_now(&newer, 104).unwrap();

    // Compare every table, including audit, session, counters, stock, debt,
    // outbox payloads/statuses/deltas and document mappings on any rejection.
    let tables: Vec<String> = current.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap().query_map([], |r| r.get(0)).unwrap()
        .collect::<rusqlite::Result<_>>().unwrap();
    let before: Vec<_> = tables.iter().map(|t| rows(&current, t)).collect();
    let restored = restore(&mut current, &after_cancel.path, None, 105);
    if let Err(error) = restored {
        assert!(error.to_string().contains("xung đột lịch sử tại sales"));
        for (i, table) in tables.iter().enumerate() {
            assert!(rows(&current, table) == before[i], "rejected restore changed {table}");
        }
        assert_eq!(purchasing::balance(&current, p, w).unwrap(), (9_000, 900_000));
        assert_eq!(ledgers::customer_balance(&current, 1).unwrap(), 150_000);
        // A rejected recovery has not cancelled anything. One legitimate
        // local cancellation is still permitted; the next must write nothing.
        sync::cancel_sale_and_enqueue(&mut current, sale, 106).unwrap();
    } else {
        login(&current, "1234");
    }
    let status = sales::list_sales(&current).unwrap()[0].status.clone();
    let before_second: Vec<_> = tables.iter().map(|t| rows(&current, t)).collect();
    let second = sync::cancel_sale_and_enqueue(&mut current, sale, 107);
    assert!(second.is_err(), "second cancellation was accepted: restored status={status}, debt_after_second={}",
        ledgers::customer_balance(&current, 1).unwrap());
    for (i, table) in tables.iter().enumerate() {
        assert!(rows(&current, table) == before_second[i], "second cancellation changed {table}");
    }
    assert_eq!(status, "cancelled");
    assert_eq!(purchasing::balance(&current, p, w).unwrap(), (10_000, 1_000_000));
    assert_eq!(ledgers::customer_balance(&current, 1).unwrap(), 0);
    assert_eq!(count(&current, "sync_outbox"), 2);
    assert_eq!(count(&current, "stock_entries"), 3);
    assert_eq!(count(&current, "customer_entries"), 2);
}

#[test]
fn gate5_restore_does_not_resurrect_revocations_roles_pins_or_sessions() {
    let (mut db, _) = fixture("security");
    let code = sync::create_pairing_code(&db, 100).unwrap();
    let revoked = sync::pair_device(&db, &code, "FAKE-REVOKED", "Local director", "director", 101).unwrap();
    let code = sync::create_pairing_code(&db, 100).unwrap();
    let old = sync::pair_device(&db, &code, "FAKE-CHANGED", "Local director", "director", 101).unwrap();
    g::set_current_user(&db, "Fake retired", "accountant", "fake", None).unwrap();
    login(&db, "1234");
    let unused = sync::create_pairing_code(&db, 100).unwrap();
    let backup = backup_now(&db, 102).unwrap();
    sync::revoke_device(&db, "FAKE-REVOKED").unwrap();
    let code = sync::create_pairing_code(&db, 103).unwrap();
    let new = sync::pair_device(&db, &code, "FAKE-CHANGED", "Local director", "accountant", 104).unwrap();
    db.execute("UPDATE app_users SET active=0 WHERE name='Fake retired'", []).unwrap();
    g::set_director_pin(&db, "Local director", "local", "5678").unwrap();
    let audit = rows(&db, "audit_log");
    restore(&mut db, &backup.path, None, 105).unwrap();
    rejected(&mut db, "FAKE-REVOKED", &revoked, "director");
    rejected(&mut db, "FAKE-CHANGED", &old, "director");
    assert!(sync::apply_push(&mut db, &request("FAKE-CHANGED", &new, "accountant"), 110).is_ok());
    assert!(sync::pair_device(&db, &unused, "FAKE-NEW", "Local director", "director", 110).is_err());
    assert_eq!(db.query_row::<i64,_,_>("SELECT active FROM app_users WHERE name='Fake retired'", [], |r| r.get(0)).unwrap(), 0);
    assert!(g::current_actor(&db).unwrap_err().to_string().contains("đăng nhập lại"));
    assert!(g::set_current_user(&db, "Local director", "director", "local", Some("1234")).unwrap_err().to_string().contains("PIN"));
    assert!(g::set_director_pin(&db, "Local director", "local", "1234").is_err());
    login(&db, "5678");
    assert_eq!(g::current_actor(&db).unwrap().role, "director");
    assert_eq!(rows(&db, "audit_log")[..audit.len()], audit);
    assert!(db.execute("DELETE FROM audit_log", []).is_err());
}

#[test]
fn gate5_restore_preserves_outbox_documents_and_lost_ack_retry_over_http() {
    let (mut server, _) = fixture("server");
    let (mut client, _) = fixture("client");
    let token = pair(&server, &client);
    let old_client = backup_now(&client, 102).unwrap();
    let old_server = backup_now(&server, 102).unwrap();
    expense(&mut client, 103);
    let pending = sync::pending(&client).unwrap();
    let mut req = request(&pending[0].device_id, &token, "director");
    req.documents = pending.clone();
    assert!(sync::apply_push(&mut server, &req, 104).unwrap().acks[0].accepted);
    // The response was lost: the client still has no ACK. Restore both ends.
    let evidence: Vec<_> = ["expenses", "expense_entries", "sync_outbox", "sync_local_documents"].iter().map(|t| rows(&client, t)).collect();
    restore(&mut client, &old_client.path, None, 105).unwrap();
    assert_eq!(sync::pending(&client).unwrap(), pending);
    for (i, table) in ["expenses", "expense_entries", "sync_outbox", "sync_local_documents"].iter().enumerate() {
        assert_eq!(rows(&client, table), evidence[i], "{table}");
    }
    restore(&mut server, &old_server.path, None, 105).unwrap();
    login(&server, "1234"); login(&client, "1234");
    let retry = sync::apply_push(&mut server, &req, 106).unwrap();
    assert!(retry.acks[0].accepted && retry.acks[0].already_present);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        for _ in 0..2 { sync::serve_once(&listener, &mut server).unwrap(); }
        server
    });
    assert_eq!(sync::sync_now(&mut client, addr).unwrap().pending, 0);
    let server = thread.join().unwrap();
    assert_eq!((count(&server, "expenses"), count(&server, "expense_entries"), count(&server, "sync_processed")), (1, 1, 1));
    assert_eq!(server.query_row::<i64,_,_>("SELECT SUM(amount) FROM expense_entries", [], |r| r.get(0)).unwrap(), 12_345);
    restore(&mut client, &old_client.path, None, 107).unwrap();
    assert!(sync::pending(&client).unwrap().is_empty());
    assert_eq!(client.query_row::<String,_,_>("SELECT status FROM sync_outbox", [], |r| r.get(0)).unwrap(), "acked");
}

#[test]
fn gate5_restore_retries_sent_failed_and_preserves_conflict_evidence() {
    let (mut db, _) = fixture("states");
    let backup = backup_now(&db, 100).unwrap();
    for time in 101..104 { expense(&mut db, time); }
    for (time, status) in [(101, "sent"), (102, "failed"), (103, "conflict")] {
        db.execute("UPDATE sync_outbox SET status=?1,attempts=3,last_error='Lỗi giả giữ nguyên' WHERE document_time=?2", params![status, time]).unwrap();
    }
    let entries = rows(&db, "expense_entries");
    restore(&mut db, &backup.path, None, 105).unwrap();
    assert_eq!(sync::pending(&db).unwrap().len(), 2);
    assert_eq!(count(&db, "expenses"), 3);
    assert_eq!(rows(&db, "expense_entries"), entries);
    assert_eq!(db.query_row::<(String,i64,String),_,_>("SELECT status,attempts,last_error FROM sync_outbox WHERE document_time=103", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap(), ("conflict".into(), 3, "Lỗi giả giữ nguyên".into()));
}

#[test]
fn gate5_restore_never_reuses_printed_numbers_after_acked_or_cancelled_documents() {
    let (mut db, dir) = fixture("numbers");
    expense(&mut db, 100);
    let backup = backup_now(&db, 101).unwrap();
    expense(&mut db, 102);
    // Use the real expense ID, independent of audit inserts.
    let id: i64 = db.query_row("SELECT MAX(id) FROM expenses", [], |r| r.get(0)).unwrap();
    sync::cancel_expense_and_enqueue(&mut db, id, 103).unwrap();
    db.execute("UPDATE sync_outbox SET status='acked'", []).unwrap();
    let printed: Vec<String> = db.prepare("SELECT printed_number FROM sync_outbox ORDER BY printed_number").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    let old_entries = rows(&db, "expense_entries");
    restore(&mut db, &backup.path, None, 104).unwrap();
    login(&db, "1234");
    drop(db);
    let mut db = Connection::open(dir.join("live.sqlite3")).unwrap();
    expense(&mut db, 105);
    let latest = sync::pending(&db).unwrap().pop().unwrap();
    assert!(!printed.contains(&latest.printed_number), "reused {}", latest.printed_number);
    assert_eq!(latest.printed_number, "BH-FAKE-numbers-00000004");
    assert_eq!(rows(&db, "expense_entries")[..old_entries.len()], old_entries);
    restore(&mut db, &backup.path, None, 106).unwrap(); login(&db, "1234");
    expense(&mut db, 107);
    assert_eq!(sync::pending(&db).unwrap().last().unwrap().printed_number, "BH-FAKE-numbers-00000005");
}

#[test]
fn gate5_restore_rejects_divergent_history_without_touching_live_state() {
    let (mut db, _) = fixture("divergent");
    let backup = backup_now(&db, 100).unwrap();
    expense(&mut db, 101);
    let (mut other, _) = fixture("other");
    expense(&mut other, 102);
    let fork = backup_now(&other, 103).unwrap();
    let before = rows(&db, "expense_entries");
    let err = restore(&mut db, &fork.path, None, 104).unwrap_err().to_string();
    assert!(err.contains("xung đột") || err.contains("khác máy"), "{err}");
    assert_eq!(rows(&db, "expense_entries"), before);
    assert_eq!(g::current_actor(&db).unwrap().role, "director");
    assert_eq!(sync::pending(&db).unwrap().len(), 1);
    // A same-lineage backup still remains valid after the failed attempt.
    restore(&mut db, &backup.path, None, 105).unwrap();
    assert_eq!(rows(&db, "expense_entries"), before);
}

#[test]
fn gate5_restore_keeps_sale_stock_debt_and_late_catalogue_dependencies_exact() {
    let (mut db, _) = fixture("sale");
    let backup = backup_now(&db, 100).unwrap();
    // The catalogue dependencies and sale were all created after the backup.
    let w = catalog::save_warehouse(&db, None, "FAKE-W", "Kho giả").unwrap();
    let p = catalog::save_product(&db, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let u = catalog::units(&db, p).unwrap()[0].id;
    let supplier = purchasing::save_supplier(&db, None, "FAKE-S", "NCC giả").unwrap();
    purchasing::create_purchase(&mut db, supplier, 101, "value", 0, 0, 0,
        vec![purchasing::PurchaseInputLine { product_id: p, warehouse_id: w, paid_quantity: 10_000,
            free_quantity: 0, goods_value: 1_000_000, value_weight: 1_000_000 }]).unwrap();
    let sale = sync::create_sale_and_enqueue(&mut db, 1, "retail", 102, 0, 0,
        vec![sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u,
            quantity_milli: 1_000, unit_price: 150_000 }]).unwrap();
    let tables = ["sales", "sale_lines", "stock_entries", "customer_entries", "sync_outbox",
        "sync_local_documents", "sync_outbox_stock_delta", "sync_outbox_customer_delta"];
    let before: Vec<_> = tables.iter().map(|t| rows(&db, t)).collect();
    restore(&mut db, &backup.path, None, 103).unwrap();
    for (i, table) in tables.iter().enumerate() { assert_eq!(rows(&db, table), before[i], "{table}"); }
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (9_000, 900_000));
    assert_eq!(ledgers::customer_balance(&db, 1).unwrap(), 150_000);
    assert_eq!(sales::list_sales(&db).unwrap()[0].id, sale);
    assert_eq!(sales::list_sales(&db).unwrap()[0].total, 150_000);
    // Old-session financial writes fail and roll back, including their identities.
    let err = sync::create_expense_and_enqueue(&mut db, ledgers::ExpenseInput {
        expense_type: "fuel".into(), expense_time: 104, amount: 1, memo: "Giả".into() }).unwrap_err();
    assert!(err.to_string().contains("đăng nhập lại"));
    assert_eq!(count(&db, "expenses"), 0);
    assert_eq!(count(&db, "sync_outbox"), 1);
    assert!(db.execute("UPDATE stock_entries SET value_delta=0", []).is_err());
    assert!(db.execute("DELETE FROM stock_entries", []).is_err());
}

#[test]
fn gate5_restore_uses_backup_and_printed_high_water_and_persists_session_lock() {
    let (mut db, dir) = fixture("floor");
    db.execute("INSERT INTO sync_state VALUES('local_sequence','42')", []).unwrap();
    let backup = backup_now(&db, 100).unwrap();
    // A stale state counter cannot overrule the retained printed evidence.
    expense(&mut db, 101);
    db.execute("UPDATE sync_state SET value='1' WHERE key='local_sequence'", []).unwrap();
    restore(&mut db, &backup.path, None, 102).unwrap();
    drop(db);
    let mut db = Connection::open(dir.join("live.sqlite3")).unwrap();
    g::migrate(&db).unwrap();
    assert!(g::current_actor(&db).unwrap_err().to_string().contains("đăng nhập lại"));
    login(&db, "1234");
    expense(&mut db, 103);
    assert_eq!(sync::pending(&db).unwrap().last().unwrap().printed_number, "BH-FAKE-floor-00000044");
}

#[test]
fn gate5_restore_fresh_installation_never_adopts_old_device_or_token() {
    let (mut old, _) = fixture("old-install");
    expense(&mut old, 100);
    old.execute("UPDATE sync_outbox SET status='acked'", []).unwrap();
    old.execute("INSERT INTO sync_state VALUES('device_token','invented-old-token')", []).unwrap();
    let backup = backup_now(&old, 101).unwrap();
    let (mut fresh, _) = fixture("fresh-install");
    // Force an independent audit-ID collision without changing either history.
    g::audit(&fresh, "fake_new_install", "fixture", "fake", "{}").unwrap();
    let fresh_audit = rows(&fresh, "audit_log");
    restore(&mut fresh, &backup.path, None, 102).unwrap();
    login(&fresh, "1234");
    assert_eq!(fresh.query_row::<String,_,_>("SELECT value FROM sync_state WHERE key='device_id'", [], |r| r.get(0)).unwrap(), "FAKE-fresh-install");
    assert_eq!(fresh.query_row::<i64,_,_>("SELECT COUNT(*) FROM sync_state WHERE key='device_token'", [], |r| r.get(0)).unwrap(), 0);
    expense(&mut fresh, 103);
    assert_eq!(sync::pending(&fresh).unwrap()[0].printed_number, "BH-FAKE-fresh-install-00000001");
    assert_eq!(count(&fresh, "expenses"), 2);
    assert_eq!(rows(&fresh, "audit_log")[..fresh_audit.len()], fresh_audit);
    assert_eq!(fresh.query_row::<i64,_,_>("SELECT COUNT(*) FROM audit_log WHERE action='fake_new_install'", [], |r| r.get(0)).unwrap(), 1);
}

#[test]
fn gate5_restore_rolls_back_candidate_on_insert_failure() {
    let (mut db, _) = fixture("atomic");
    let w = catalog::save_warehouse(&db, None, "FAKE-RECOVER", "Kho giả phục hồi").unwrap();
    let backup = backup_now(&db, 100).unwrap();
    catalog::delete_warehouse(&db, w).unwrap();
    db.execute_batch("CREATE TRIGGER fake_recovery_failure BEFORE INSERT ON warehouses BEGIN SELECT RAISE(ABORT,'invented failure'); END;").unwrap();
    let before = rows(&db, "audit_log");
    assert!(restore(&mut db, &backup.path, None, 101).unwrap_err().to_string().contains("xung đột"));
    assert_eq!(rows(&db, "audit_log"), before);
    assert_eq!(count(&db, "warehouses"), 0);
    assert_eq!(g::current_actor(&db).unwrap().role, "director");
    db.execute_batch("DROP TRIGGER fake_recovery_failure").unwrap();
    restore(&mut db, &backup.path, None, 102).unwrap();
    assert_eq!(count(&db, "warehouses"), 1);
}

#[test]
fn gate5_restore_does_not_resurrect_obsolete_server_snapshot_caches() {
    let (mut db, _) = fixture("caches");
    db.execute("INSERT INTO sync_negative_stock VALUES('FAKE-P','FAKE-W',-1000,'Hàng giả','Kho giả')", []).unwrap();
    db.execute("INSERT INTO sync_period_closures VALUES('fake-old',1,2,'closed')", []).unwrap();
    db.execute("INSERT INTO sync_server_stock VALUES('FAKE-P','FAKE-W',1000,12345)", []).unwrap();
    let backup = backup_now(&db, 100).unwrap();
    // Complete pulls replace these derived caches. An older backup must not add
    // removed snapshot rows to a more recent authoritative empty snapshot.
    for table in ["sync_negative_stock", "sync_period_closures", "sync_server_stock"] {
        db.execute(&format!("DELETE FROM {table}"), []).unwrap();
    }
    restore(&mut db, &backup.path, None, 101).unwrap();
    for table in ["sync_negative_stock", "sync_period_closures", "sync_server_stock"] {
        assert_eq!(count(&db, table), 0, "{table}");
    }
}

#[test]
fn gate5_restore_retains_changed_local_user_role_and_rejects_old_director_profile() {
    let (mut db, _) = fixture("local-role");
    g::set_current_user(&db, "Fake demoted", "director", "fake-machine", Some("9999")).unwrap();
    login(&db, "1234");
    let backup = backup_now(&db, 100).unwrap();
    db.execute("UPDATE app_users SET role='accountant' WHERE name='Fake demoted'", []).unwrap();
    restore(&mut db, &backup.path, None, 101).unwrap();
    let err = g::set_current_user(&db, "Fake demoted", "director", "fake-machine", Some("9999")).unwrap_err();
    assert!(err.to_string().contains("không còn hiệu lực"));
    assert!(g::set_current_user(&db, "Invented new director", "director", "fake-machine", Some("9999")).is_err());
    let actor = g::set_current_user(&db, "Fake demoted", "accountant", "fake-machine", None).unwrap();
    assert_eq!(actor.role, "accountant");
    assert!(g::require_director(&db).is_err());
    assert_eq!(count(&db, "app_users"), 2);
}

#[test]
fn gate5_restore_preserves_multiplicity_of_identical_audit_events() {
    let (old, _) = fixture("audit-old");
    let (mut current, _) = fixture("audit-current");
    let insert = "INSERT INTO audit_log(actor_user_id,actor_name,actor_role,machine_id,occurred_at,action,object_type,object_id,metadata_json) VALUES(1,'Local director','director','local',123,'fake_repeated','fixture','fake','{}')";
    old.execute(insert, []).unwrap(); old.execute(insert, []).unwrap();
    current.execute(insert, []).unwrap();
    let before = rows(&current, "audit_log");
    let backup = backup_now(&old, 100).unwrap();
    restore(&mut current, &backup.path, None, 101).unwrap();
    assert_eq!(rows(&current, "audit_log")[..before.len()], before);
    assert_eq!(current.query_row::<i64,_,_>("SELECT COUNT(*) FROM audit_log WHERE action='fake_repeated'", [], |r| r.get(0)).unwrap(), 2);
    login(&current, "1234");
    restore(&mut current, &backup.path, None, 102).unwrap();
    assert_eq!(current.query_row::<i64,_,_>("SELECT COUNT(*) FROM audit_log WHERE action='fake_repeated'", [], |r| r.get(0)).unwrap(), 2);
}

#[test]
fn gate5c_restore_newer_paid_refund_is_atomic_and_cannot_confirm_twice() {
    let (mut newer, _) = fixture("newer-paid-refund");
    let global = "FAKE-REFUND-20000";
    newer.execute("INSERT INTO sync_refunds(global_id,kind,party_id,amount,status,created_at,paid_at) VALUES(?1,'customer_payment',1,20000,'pending',100,NULL)", [global]).unwrap();
    let before_paid = backup_now(&newer, 102).unwrap();
    let source = validate_source(Path::new(&before_paid.path)).unwrap();
    let mut current = Connection::open_in_memory().unwrap();
    Backup::new(&source, &mut current).unwrap()
        .run_to_completion(128, Duration::from_millis(1), None).unwrap();
    login(&current, "1234");
    sync::mark_sync_refund_paid(&mut newer, global, 103).unwrap();
    let after_paid = backup_now(&newer, 104).unwrap();

    let tables: Vec<String> = current.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap().query_map([], |r| r.get(0)).unwrap()
        .collect::<rusqlite::Result<_>>().unwrap();
    let before: Vec<_> = tables.iter().map(|t| rows(&current, t)).collect();
    let restored = restore(&mut current, &after_paid.path, None, 105);
    let state: (String, Option<i64>) = current.query_row(
        "SELECT status,paid_at FROM sync_refunds WHERE global_id=?1", [global],
        |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(restored.is_err(),
        "restore of newer paid refund into pending database was accepted: status={}, paid_at={:?}, audit_rows={}",
        state.0, state.1, count(&current, "audit_log"));
    assert!(restored.unwrap_err().to_string().contains("xung đột lịch sử tại sync_refunds"));
    for (i, table) in tables.iter().enumerate() {
        assert!(rows(&current, table) == before[i], "rejected restore changed {table}");
    }
    assert_eq!(state, ("pending".into(), None));

    // The rejection confirmed nothing: one legitimate confirmation is still
    // permitted, and the next must write nothing anywhere.
    sync::mark_sync_refund_paid(&mut current, global, 106).unwrap();
    let before_second: Vec<_> = tables.iter().map(|t| rows(&current, t)).collect();
    assert!(sync::mark_sync_refund_paid(&mut current, global, 107).is_err(),
        "second refund confirmation was accepted");
    for (i, table) in tables.iter().enumerate() {
        assert!(rows(&current, table) == before_second[i], "second confirmation changed {table}");
    }

    // Reverse direction: an older pending snapshot restored into the paid
    // database must keep paid/paid_at, never resurrect pending, and a repeat
    // restore plus repeat confirmation stay harmless.
    restore(&mut newer, &before_paid.path, None, 108).unwrap();
    login(&newer, "1234");
    restore(&mut newer, &before_paid.path, None, 109).unwrap();
    login(&newer, "1234");
    let state: (String, Option<i64>) = newer.query_row(
        "SELECT status,paid_at FROM sync_refunds WHERE global_id=?1", [global],
        |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(state, ("paid".into(), Some(103)));
    assert!(sync::mark_sync_refund_paid(&mut newer, global, 110).is_err());
}
