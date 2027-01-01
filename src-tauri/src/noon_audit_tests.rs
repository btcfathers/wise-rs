//! Noon audit regressions, 2026-12-31. All parties and documents are invented.
use super::*;
use crate::{catalog, governance as g, ledgers, purchasing, sales, stocktake};
use serde_json::json;

fn db(device: &str) -> Connection {
    let d = Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
    for migrate in [g::migrate, catalog::migrate, purchasing::migrate, sales::migrate,
        super::migrate, crate::transfers::migrate, ledgers::migrate, stocktake::migrate] {
        migrate(&d).unwrap();
    }
    d.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'", [device]).unwrap();
    d
}

fn count(d: &Connection, table: &str) -> i64 {
    d.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn noon_audit_partial_debt_file_retries_only_failed_sources() {
    for party in ["customer", "supplier"] {
        let mut d = db("FAKE-IMPORT");
        let save = |d: &Connection, code: &str| {
            if party == "customer" { sales::save_customer(d, None, code, "Khách giả", "retail") }
            else { purchasing::save_supplier(d, None, code, "NCC giả") }.unwrap();
        };
        save(&d, "0001");
        let kind = format!("{party}_debts");
        let csv = "source_id,code,amount,debt_date\nfake-001,0001,300000,2026-12-01\nfake-002,0002,700000,2026-12-02";
        let first = stocktake::import_legacy_csv(&mut d, &kind, csv, false, 1).unwrap();
        assert_eq!((first.imported_rows, first.errors.len()), (1, 1));
        assert_eq!(first.errors[0].row, 3);
        // An unchanged retry must keep reporting the unresolved row.
        let unresolved = stocktake::import_legacy_csv(&mut d, &kind, csv, false, 2).unwrap();
        assert!(!unresolved.already_imported, "an incomplete batch is not imported");
        assert_eq!((unresolved.imported_rows, unresolved.skipped_rows, unresolved.errors.len()), (0, 1, 1));
        save(&d, "0002");
        let before = d.total_changes();
        let dry = stocktake::import_legacy_csv(&mut d, &kind, csv, true, 3).unwrap();
        assert_eq!((dry.accepted_rows, dry.skipped_rows, dry.errors.len()), (1, 1, 0));
        assert_eq!(d.total_changes(), before);
        let retry = stocktake::import_legacy_csv(&mut d, &kind, csv, false, 4).unwrap();
        assert_eq!((retry.imported_rows, retry.skipped_rows, retry.errors.len()), (1, 1, 0));
        let table = format!("{party}_opening_entries");
        assert_eq!(count(&d, &table), 2);
        let total: i64 = d.query_row(&format!("SELECT SUM(amount) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(total, 1_000_000);
        let original: i64 = d.query_row(&format!("SELECT amount FROM {table} WHERE source_id='fake-001'"), [], |r| r.get(0)).unwrap();
        assert_eq!(original, 300_000);
        let done = stocktake::import_legacy_csv(&mut d, &kind, csv, false, 5).unwrap();
        assert!(done.already_imported);
        assert_eq!((done.imported_rows, done.skipped_rows, done.errors.len()), (0, 2, 0));
        assert_eq!(count(&d, &table), 2);
        assert_eq!(count(&d, "legacy_import_batches"), 1);
        assert_eq!(d.query_row::<i64, _, _>("SELECT imported_rows FROM legacy_import_batches", [], |r| r.get(0)).unwrap(), 2);
    }
}

#[test]
fn noon_audit_insert_failure_can_retry_same_debt_file() {
    let mut d = db("FAKE-INSERT");
    sales::save_customer(&d, None, "0001", "Khách giả", "retail").unwrap();
    d.execute_batch("CREATE TRIGGER fake_failure BEFORE INSERT ON customer_opening_entries WHEN NEW.source_id='fake-002' BEGIN SELECT RAISE(ABORT,'invented transient failure'); END;").unwrap();
    let csv = "source_id,code,amount,debt_date\nfake-001,0001,300000,2026-12-01\nfake-002,0001,700000,2026-12-02";
    assert_eq!(stocktake::import_legacy_csv(&mut d, "customer_debts", csv, false, 1).unwrap().imported_rows, 1);
    d.execute_batch("DROP TRIGGER fake_failure").unwrap();
    let retry = stocktake::import_legacy_csv(&mut d, "customer_debts", csv, false, 2).unwrap();
    assert_eq!((retry.imported_rows, retry.skipped_rows, retry.errors.len()), (1, 1, 0));
    assert_eq!(ledgers::customer_balance(&d, 2).unwrap(), 1_000_000);
}

fn pair(server: &Connection, client: &Connection) -> String {
    let code = create_pairing_code(server, 100).unwrap();
    let token = pair_device(server, &code, "FAKE-CLIENT", "Local director", "director", 101).unwrap();
    store_paired_device(client, &token, "Local director", "director").unwrap();
    token
}

fn pull(server: &Connection, client: &mut Connection, token: &str, now: i64) {
    let mut request = PullRequest { device_id: "FAKE-CLIENT".into(), token: token.into(),
        user_name: "Local director".into(), user_role: "director".into(), offset: 0, snapshot_id: None,ageing_version:None };
    let mut rows = Vec::new();
    loop {
        let page = apply_pull(server, &request, now).unwrap();
        rows.extend(page.rows);
        if let Some(offset) = page.next_offset { request.offset = offset; request.snapshot_id = Some(page.snapshot_id); }
        else { receive_snapshot(client, &rows, page.snapshot_at).unwrap(); break; }
    }
}

fn can_post(d: &mut Connection, id: &str, time: i64) -> rusqlite::Result<i64> {
    ledgers::create_expense(d, id, &ledgers::ExpenseInput { expense_type: "fuel".into(),
        expense_time: time, amount: 10_000, memo: "Chi phí giả".into() })
}

#[test]
fn noon_audit_server_period_close_and_reopen_reach_client() {
    let server = db("FAKE-SERVER");
    let mut client = db("FAKE-CLIENT");
    let token = pair(&server, &client);
    g::close_period(&server, "fake-month", 10, 20).unwrap();
    pull(&server, &mut client, &token, 200);
    let before = count(&client, "expense_entries");
    assert!(can_post(&mut client, "fake-closed", 10).unwrap_err().to_string().contains("khóa"));
    assert_eq!(count(&client, "expense_entries"), before);
    can_post(&mut client, "fake-upper-bound", 20).unwrap();
    g::reopen_period(&server, "fake-month").unwrap();
    pull(&server, &mut client, &token, 201);
    can_post(&mut client, "fake-reopened", 10).unwrap();
}

#[test]
fn noon_audit_paired_director_cannot_change_period_authority() {
    let server = db("FAKE-SERVER");
    let client = db("FAKE-CLIENT");
    g::close_period(&client, "fake-existing", 1, 2).unwrap();
    pair(&server, &client);
    assert!(g::close_period(&client, "fake-local", 10, 20).unwrap_err().to_string().contains("máy chủ"));
    assert!(g::reopen_period(&client, "fake-existing").unwrap_err().to_string().contains("máy chủ"));
}

fn seed_stock(d: &mut Connection) -> (i64, i64, i64) {
    let w = catalog::save_warehouse(d, None, "FAKE-W", "Kho giả").unwrap();
    let p = catalog::save_product(d, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let u = catalog::units(d, p).unwrap()[0].id;
    let s = purchasing::save_supplier(d, None, "FAKE-S", "NCC giả").unwrap();
    purchasing::create_purchase(d, s, 1, "value", 0, 0, 0, vec![purchasing::PurchaseInputLine {
        product_id: p, warehouse_id: w, paid_quantity: 10_000, free_quantity: 0,
        goods_value: 1_000_000, value_weight: 1_000_000 }]).unwrap();
    (w, p, u)
}

#[test]
fn noon_audit_offline_sale_rejected_on_reconnect_is_visible_conflict_with_evidence() {
    let mut server = db("FAKE-SERVER");
    let mut client = db("FAKE-CLIENT");
    let (sw, sp, _) = seed_stock(&mut server);
    let (w, p, u) = seed_stock(&mut client);
    pair(&server, &client);
    let sale = create_sale_and_enqueue(&mut client, 1, "retail", 12, 0, 0,
        vec![sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u,
            quantity_milli: 1_000, unit_price: 150_000 }]).unwrap();
    let queued = pending(&client).unwrap().remove(0);
    let client_history = count(&client, "stock_entries");
    let server_history = count(&server, "stock_entries");
    g::close_period(&server, "fake-month", 10, 20).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        // One push and one pull, then a second pull. A conflict must not auto-retry.
        for _ in 0..3 { serve_once(&listener, &mut server).unwrap(); }
        server
    });
    let first = sync_now(&mut client, addr).unwrap();
    // Assert evidence before the new status expectation so a bad fixture cannot hide it.
    assert_eq!(count(&client, "stock_entries"), client_history);
    assert_eq!(sales::list_sales(&client).unwrap().iter().find(|s| s.id == sale).unwrap().status, "posted");
    let saved: (String, String, String) = client.query_row("SELECT status,payload_json,last_error FROM sync_outbox WHERE global_id=?1", [&queued.global_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&saved.1).unwrap(), queued.payload);
    assert!(saved.2.contains("khóa"));
    assert_eq!((first.pending, first.conflicts), (0, 1));
    assert_eq!(saved.0, "conflict");
    let display = serde_json::to_value(&first).unwrap();
    assert_eq!(display["rejected_documents"][0]["global_id"], queued.global_id);
    assert_eq!(display["rejected_documents"][0]["printed_number"], queued.printed_number);
    assert!(display["rejected_documents"][0]["reason"].as_str().unwrap().contains("khóa"));
    let second = sync_now(&mut client, addr).unwrap();
    assert_eq!((second.pending, second.conflicts), (0, 1));
    let server = thread.join().unwrap();
    assert_eq!(count(&server, "stock_entries"), server_history);
    assert_eq!(count(&server, "sales"), 0);
    assert_eq!(count(&server, "sync_processed"), 0);
    assert_eq!(purchasing::balance(&server, sp, sw).unwrap(), (10_000, 1_000_000));
    // The offline movement remains explicitly provisional until reconciliation.
    assert_eq!(purchasing::balance(&client, p, w).unwrap(), (9_000, 900_000));
    assert_eq!(ledgers::customer_balance(&client, 1).unwrap(), 150_000);
    assert!(can_post(&mut client, "fake-after-reconnect", 12).is_err());
}

#[test]
fn noon_audit_invalid_period_snapshot_rolls_back_lock_and_stock_together() {
    let server = db("FAKE-SERVER");
    let mut client = db("FAKE-CLIENT");
    let token = pair(&server, &client);
    g::close_period(&server, "fake-month", 10, 20).unwrap();
    pull(&server, &mut client, &token, 200);
    assert!(receive_snapshot(&mut client, &[
        json!({"kind":"period_snapshot","data":{}}),
        json!({"kind":"period","data":{"period_key":"bad","from_ts":30,"to_ts":20,"status":"closed"}}),
    ], 201).is_err());
    assert!(can_post(&mut client, "fake-still-closed", 10).is_err());
    assert_eq!(status(&client, "client").unwrap().stock_snapshot_at, Some(200));
}

#[test]
fn noon_audit_missing_period_state_requires_server_update_without_claiming_freshness() {
    let server = db("FAKE-SERVER");
    let mut client = db("FAKE-CLIENT");
    let token = pair(&server, &client);
    g::close_period(&server, "fake-month", 10, 20).unwrap();
    pull(&server, &mut client, &token, 200);
    let error = receive_snapshot(&mut client, &[
        json!({"kind":"customer","data":{"code":"WALK-IN","receivable":0,"refund":0}}),
    ], 201).unwrap_err().to_string();
    assert!(error.contains("cập nhật") && error.contains("máy chủ"));
    assert!(can_post(&mut client, "fake-no-downgrade", 10).is_err());
    assert_eq!(status(&client, "client").unwrap().stock_snapshot_at, Some(200));
}
