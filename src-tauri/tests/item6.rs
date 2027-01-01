//! Item 6 / Gate 4 acceptance regressions; every fixture is invented.
use rusqlite::{params, Connection};
use wise_lib::{catalog, ledgers, purchasing, reports, sales, stocktake};

const HEADER: &str = "source_id,code,amount,debt_date\n";

fn db() -> Connection {
    let d = Connection::open_in_memory().unwrap();wise_lib::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
    catalog::migrate(&d).unwrap();
    purchasing::migrate(&d).unwrap();
    sales::migrate(&d).unwrap();
    ledgers::migrate(&d).unwrap();
    stocktake::migrate(&d).unwrap();
    sales::save_customer(&d, None, "0001", "Khách thử A", "retail").unwrap();
    sales::save_customer(&d, None, "0002", "Khách thử B", "dealer").unwrap();
    purchasing::save_supplier(&d, None, "0001", "NCC thử A").unwrap();
    purchasing::save_supplier(&d, None, "0002", "NCC thử B").unwrap();
    d
}

fn import(d: &mut Connection, kind: &str, rows: &str, dry: bool) -> stocktake::ImportReport {
    stocktake::import_legacy_csv(d, kind, &format!("{HEADER}{rows}"), dry, 1).unwrap()
}

fn count(d: &Connection, table: &str) -> i64 {
    d.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

fn balance(d: &Connection, kind: &str) -> i64 {
    let table = if kind == "customer_debts" { "customers" } else { "suppliers" };
    let id = d.query_row(&format!("SELECT id FROM {table} WHERE code='0001'"), [], |r| r.get(0)).unwrap();
    if kind == "customer_debts" { ledgers::customer_balance(d, id) } else { ledgers::supplier_balance(d, id) }.unwrap()
}

#[test]
fn item6_missing_origination_header_is_explicit() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        for csv in ["code,amount\n0001,10", "source_id,code,amount\nx,0001,10"] {
            let e = stocktake::import_legacy_csv(&mut d, kind, csv, false, 1).unwrap_err().to_string();
            assert!(e.contains("debt_date") && e.contains("ngày phát sinh nợ"), "{e}");
        }
    }
}

#[test]
fn item6_missing_source_header_is_explicit() {
    let mut d = db();
    for kind in ["customer_debts", "supplier_debts"] {
        let e = stocktake::import_legacy_csv(&mut d, kind, "code,amount,debt_date\n0001,1,2026-01-01", true, 1).unwrap_err().to_string();
        assert!(e.contains("source_id"), "{e}");
    }
}

#[test]
fn item6_calendar_validation_and_leap_day_utc() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        let rows = "empty,0001,10,\nbad-day,0001,10,2026-02-30\nbad-month,0001,10,2026-13-01\nbad-format,0001,10,29/02/2024\nshort,0001,10,2024-2-29\nnon-leap,0001,10,2023-02-29\ncentury,0001,10,1900-02-29\nleap,0001,17,2024-02-29";
        let dry = import(&mut d, kind, rows, true);
        assert_eq!((dry.accepted_rows, dry.errors.len(), dry.imported_rows), (1, 7, 0));
        assert!(dry.errors[0].message.contains("ngày phát sinh nợ"));
        let real = import(&mut d, kind, rows, false);
        assert_eq!((real.imported_rows, real.errors.len()), (1, 7));
        let table = if kind == "customer_debts" { "customer_opening_entries" } else { "supplier_opening_entries" };
        let t: i64 = d.query_row(&format!("SELECT debt_time FROM {table} WHERE source_id='leap'"), [], |r| r.get(0)).unwrap();
        assert_eq!(t, 1_709_164_800);
        assert_eq!(balance(&d, kind), 17);
    }
}

#[test]
fn item6_invalid_source_amount_and_unknown_party_match_dry_run() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        let rows = "  ,0001,1,2026-01-01\nzero,0001,0,2026-01-01\nnegative,0001,-1,2026-01-01\nfraction,0001,1.5,2026-01-01\nunknown,MISSING,7,2026-01-01\nvalid,0001,9,2026-01-01";
        let before = d.total_changes();
        let dry = import(&mut d, kind, rows, true);
        assert_eq!((dry.accepted_rows, dry.errors.len(), dry.imported_rows), (1, 5, 0));
        assert_eq!(d.total_changes(), before);
        assert!(dry.errors[0].message.contains("source_id"));
        assert!(dry.errors[4].message.contains("không tồn tại") && dry.errors[4].message.contains("MISSING"));
        let real = import(&mut d, kind, rows, false);
        assert_eq!((real.accepted_rows, real.imported_rows, real.errors.len()), (1, 1, 5));
        assert_eq!(dry.errors.iter().map(|e| (&e.row, &e.message)).collect::<Vec<_>>(), real.errors.iter().map(|e| (&e.row, &e.message)).collect::<Vec<_>>());
        assert_eq!(balance(&d, kind), 9);
    }
}

#[test]
fn item6_same_party_multiple_sources_and_exact_file_reimport() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        let rows = "001Ab,0001,100,2026-01-01\n001ab,0001,200,2026-02-01";
        let first = import(&mut d, kind, rows, false);
        assert_eq!((first.accepted_rows, first.imported_rows, first.errors.len()), (2, 2, 0));
        assert_eq!(balance(&d, kind), 300);
        let table = if kind == "customer_debts" { "customer_opening_entries" } else { "supplier_opening_entries" };
        let sources = d.prepare(&format!("SELECT source_id FROM {table} ORDER BY id")).unwrap()
            .query_map([], |r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(sources, ["001Ab", "001ab"]);
        let again = import(&mut d, kind, rows, false);
        assert!(again.already_imported);
        assert_eq!((again.accepted_rows, again.imported_rows, again.skipped_rows), (0, 0, 2));
        assert_eq!(balance(&d, kind), 300);
    }
}

#[test]
fn item6_cross_file_duplicate_skips_only_identical_source() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        import(&mut d, kind, "001A,0001,100,2026-01-01", false);
        let r = import(&mut d, kind, " 001A , 0001 ,100,2026-01-01\n002B,0001,50,2026-02-01", false);
        assert_eq!((r.accepted_rows, r.imported_rows, r.skipped_rows, r.errors.len()), (1, 1, 1, 0));
        assert!(!r.already_imported);
        assert_eq!(balance(&d, kind), 150);
    }
}

#[test]
fn item6_source_conflicts_amount_date_and_party_preserve_original() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        import(&mut d, kind, "original,0001,100,2026-01-01", false);
        let (table, parties, party_col) = if kind == "customer_debts" {
            ("customer_opening_entries", "customers", "customer_id")
        } else { ("supplier_opening_entries", "suppliers", "supplier_id") };
        for row in ["original,0001,101,2026-01-01", "original,0001,100,2026-01-02", "original,0002,100,2026-01-01"] {
            let r = import(&mut d, kind, row, false);
            assert_eq!((r.accepted_rows, r.imported_rows, r.errors.len()), (0, 0, 1));
            assert!(r.errors[0].message.contains("xung đột") && r.errors[0].message.contains("original"));
            assert_eq!(balance(&d, kind), 100);
            let original: (String,i64,i64) = d.query_row(&format!(
                "SELECT p.code,o.amount,o.debt_time FROM {table} o JOIN {parties} p ON p.id=o.{party_col} WHERE o.source_id='original'"),
                [], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            assert_eq!(original,("0001".into(),100,1_767_225_600));
        }
        let r = import(&mut d, kind, "original,0001,500,2026-01-01\nnew,0001,25,2026-01-02", false);
        assert_eq!((r.accepted_rows, r.imported_rows, r.errors.len()), (1, 1, 1));
        assert_eq!(balance(&d, kind), 125);
    }
}

#[test]
fn item6_within_file_first_valid_source_wins() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        let rows = "key,0001,-1,2026-01-01\nkey,0001,100,2026-01-01\nkey,0001,100,2026-01-01\nkey,0001,99,2026-01-01\nother,0001,20,2026-01-01";
        let dry = import(&mut d, kind, rows, true);
        assert_eq!((dry.accepted_rows, dry.skipped_rows, dry.errors.len()), (2, 1, 2));
        assert_eq!(count(&d, "legacy_import_batches"), 0);
        let r = import(&mut d, kind, rows, false);
        assert_eq!((r.accepted_rows, r.imported_rows, r.skipped_rows, r.errors.len()), (2, 2, 1, 2));
        assert!(r.errors[1].message.contains("xung đột") && r.errors[1].message.contains("key"));
        assert_eq!(balance(&d, kind), 120);
    }
}

#[test]
fn item6_dry_run_classifies_existing_and_in_file_sources_without_writes() {
    for kind in ["customer_debts", "supplier_debts"] {
        let mut d = db();
        import(&mut d, kind, "old,0001,100,2026-01-01", false);
        let rows = "old,0001,100,2026-01-01\nold,0001,101,2026-01-01\nnew,0001,70,2026-01-01\nnew,0001,70,2026-01-01\nnew,0002,70,2026-01-01";
        let before = d.total_changes();
        let dry = import(&mut d, kind, rows, true);
        assert_eq!((dry.accepted_rows, dry.skipped_rows, dry.errors.len(), dry.imported_rows), (1, 2, 2, 0));
        assert_eq!(d.total_changes(), before);
        assert_eq!(balance(&d, kind), 100);
        let real = import(&mut d, kind, rows, false);
        assert_eq!((real.accepted_rows, real.imported_rows, real.skipped_rows, real.errors.len()), (1, 1, 2, 2));
        assert_eq!(balance(&d, kind), 170);
    }
}

#[test]
fn item6_source_namespaces_are_separate_and_walk_in_maps_zero() {
    let mut d = db();
    for kind in ["customer_debts", "supplier_debts"] {
        assert_eq!(import(&mut d, kind, "shared,0001,100,2026-01-01", false).imported_rows, 1);
    }
    assert_eq!(import(&mut d, "customer_debts", "walk,0,15,2026-01-01", false).imported_rows, 1);
    assert_eq!(ledgers::customer_balance(&d, 1).unwrap(), 15);
    assert_eq!(balance(&d, "customer_debts"), 100);
    assert_eq!(balance(&d, "supplier_debts"), 100);
}

#[test]
fn item6_schema_enforces_source_uniqueness_and_openings_are_append_only() {
    let mut d = db();
    for (kind, table, party) in [("customer_debts", "customer_opening_entries", "customer_id"), ("supplier_debts", "supplier_opening_entries", "supplier_id")] {
        import(&mut d, kind, "unique,0001,100,2026-01-01", false);
        let sql = format!("INSERT INTO {table}({party},amount,import_key,source_id,debt_time) SELECT {party},100,'other-key',source_id,debt_time FROM {table} WHERE source_id='unique'");
        assert!(d.execute(&sql, []).is_err());
        assert!(d.execute(&format!("UPDATE {table} SET amount=1"), []).is_err());
        assert!(d.execute(&format!("DELETE FROM {table}"), []).is_err());
        assert_eq!(count(&d, table), 1);
    }
}

#[test]
fn item6_old_schema_migrates_in_both_orders_and_preserves_balance_and_null_ageing() {
    for stocktake_first in [true, false] {
        let d = Connection::open_in_memory().unwrap();
        catalog::migrate(&d).unwrap(); sales::migrate(&d).unwrap();
        d.execute_batch("CREATE TABLE suppliers(id INTEGER PRIMARY KEY,code TEXT NOT NULL UNIQUE CHECK(length(trim(code))>0),name TEXT NOT NULL CHECK(length(trim(name))>0));
            CREATE TABLE customer_opening_entries(id INTEGER PRIMARY KEY,customer_id INTEGER NOT NULL REFERENCES customers(id),amount INTEGER NOT NULL CHECK(amount>=0),import_key TEXT NOT NULL UNIQUE);
            CREATE TABLE supplier_opening_entries(id INTEGER PRIMARY KEY,supplier_id INTEGER NOT NULL REFERENCES suppliers(id),amount INTEGER NOT NULL CHECK(amount>=0),import_key TEXT NOT NULL UNIQUE);
            INSERT INTO customer_opening_entries VALUES(42,1,123,'old-c');").unwrap();
        let supplier = purchasing::save_supplier(&d, None, "S", "NCC cũ giả").unwrap();
        d.execute("INSERT INTO supplier_opening_entries VALUES(43,?1,456,'old-s')", [supplier]).unwrap();
        for _ in 0..2 {
            if stocktake_first { stocktake::migrate(&d).unwrap(); } else { ledgers::migrate(&d).unwrap(); }
            for table in ["customer_opening_payments", "supplier_opening_payments", "customer_opening_payment_entries", "supplier_opening_payment_entries"] {
                assert_eq!(count(&d, table), 0);
            }
            for table in ["customer_opening_entries", "supplier_opening_entries"] {
                assert_eq!(d.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE source_id IS NULL AND debt_time IS NULL"), [], |r| r.get::<_, i64>(0)).unwrap(), 1);
            }
        }
        if stocktake_first { ledgers::migrate(&d).unwrap(); } else { stocktake::migrate(&d).unwrap(); }
        purchasing::migrate(&d).unwrap();
        assert_eq!(ledgers::customer_balance(&d, 1).unwrap(), 123);
        assert_eq!(ledgers::supplier_balance(&d, supplier).unwrap(), 456);
        assert_eq!(ledgers::customer_ageing(&d, 1, 2_000_000_000).unwrap().iter().map(|b| b.amount).collect::<Vec<_>>(), [123,0,0,0,0]);
        assert_eq!(ledgers::supplier_ageing(&d, supplier, 2_000_000_000).unwrap().iter().map(|b| b.amount).collect::<Vec<_>>(), [456,0,0,0,0]);
        assert_eq!(reports::customer_ageing(&d, 2_000_000_000).unwrap()[0].total, 123);
        assert_eq!(reports::supplier_ageing(&d, 2_000_000_000).unwrap()[0].total, 456);
        assert_eq!(d.query_row("SELECT id FROM customer_opening_entries WHERE import_key='old-c'", [], |r| r.get::<_,i64>(0)).unwrap(),42);
    }
}

#[test]
fn item6_legacy_null_date_ageing_already_reconciles_without_import() {
    let mut d = db();
    d.execute("INSERT INTO customer_opening_entries(customer_id,amount,import_key) VALUES(1,123,'legacy')", []).unwrap();
    let buckets = ledgers::customer_ageing(&d, 1, 2_000_000_000).unwrap();
    assert_eq!(buckets.iter().map(|b| b.amount).sum::<i64>(), ledgers::customer_balance(&d,1).unwrap());
    assert_eq!(buckets[0].amount, 123);
    let opening = ledgers::list_customer_opening_debts(&d,1).unwrap();
    assert_eq!((opening[0].source_id.clone(),opening[0].debt_time),(None,None));
    let receipt=ledgers::create_customer_opening_payment(&mut d,"legacy-receipt",opening[0].id,1_800_000_000,23).unwrap();
    assert_eq!(ledgers::customer_ageing(&d,1,2_000_000_000).unwrap()[0].amount,100);
    assert_eq!(ledgers::customer_balance(&d,1).unwrap(),100);
    ledgers::cancel_customer_opening_payment(&mut d,receipt).unwrap();
    assert_eq!(ledgers::customer_ageing(&d,1,2_000_000_000).unwrap()[0].amount,123);
}

fn pay(d: &mut Connection, customer: bool, global: &str, opening: i64, amount: i64) -> rusqlite::Result<i64> {
    if customer { ledgers::create_customer_opening_payment(d, global, opening, 1_800_000_000, amount) }
    else { ledgers::create_supplier_opening_payment(d, global, opening, 1_800_000_000, amount) }
}

fn cancel(d: &mut Connection, customer: bool, payment: i64) -> rusqlite::Result<()> {
    if customer { ledgers::cancel_customer_opening_payment(d, payment) }
    else { ledgers::cancel_supplier_opening_payment(d, payment) }
}

fn debts(d: &Connection, customer: bool, party: i64) -> Vec<ledgers::OpeningDebt> {
    if customer { ledgers::list_customer_opening_debts(d, party) }
    else { ledgers::list_supplier_opening_debts(d, party) }.unwrap()
}

fn payment_lifecycle(customer: bool) {
    let mut d = db();
    let (kind, table, parties, entries, payments) = if customer {
        ("customer_debts", "customer_opening_entries", "customers", "customer_opening_payment_entries", "customer_opening_payments")
    } else {
        ("supplier_debts", "supplier_opening_entries", "suppliers", "supplier_opening_payment_entries", "supplier_opening_payments")
    };
    import(&mut d, kind, "opening,0001,1000,2026-01-01\nother,0002,500,2026-01-01", false);
    let party: i64 = d.query_row(&format!("SELECT id FROM {parties} WHERE code='0001'"), [], |r| r.get(0)).unwrap();
    let original = debts(&d, customer, party);
    assert_eq!(original.len(), 1);
    let opening = original[0].id;
    assert_eq!((original[0].party_id, original[0].amount, original[0].remaining), (party, 1000, 1000));
    assert_eq!(original[0].source_id.as_deref(), Some("opening"));
    assert_eq!(original[0].debt_time, Some(1_767_225_600));
    assert!(debts(&d, customer, -1).is_empty());
    for (global, id, amount) in [("zero", opening, 0), ("negative", opening, -1), ("missing", -1, 1), ("over", opening, 1001)] {
        assert!(pay(&mut d, customer, global, id, amount).is_err());
        assert_eq!(count(&d, payments), 0);
        assert_eq!(count(&d, entries), 0);
        assert_eq!(balance(&d, kind), 1000);
    }
    let first = pay(&mut d, customer, "first", opening, 300).unwrap();
    assert_eq!(balance(&d, kind), 700);
    let second = pay(&mut d, customer, "second", opening, 200).unwrap();
    assert_ne!(first, second);
    assert_eq!(balance(&d, kind), 500);
    assert_eq!(debts(&d, customer, party)[0].remaining, 500);
    assert!(pay(&mut d, customer, "too-much", opening, 501).is_err());
    assert!(pay(&mut d, customer, "first", opening, 1).is_err());
    assert_eq!((count(&d, payments), count(&d, entries)), (2,2));
    cancel(&mut d, customer, first).unwrap();
    assert_eq!(balance(&d, kind), 800);
    assert_eq!(debts(&d, customer, party)[0].remaining, 800);
    assert_eq!(d.query_row(&format!("SELECT status FROM {payments} WHERE id=?1"), [first], |r| r.get::<_,String>(0)).unwrap(), "cancelled");
    assert!(cancel(&mut d, customer, first).is_err());
    assert_eq!((count(&d, payments), count(&d, entries)), (2,3));
    pay(&mut d, customer, "restored", opening, 800).unwrap();
    assert_eq!(balance(&d, kind), 0);
    assert_eq!(debts(&d, customer, party)[0].remaining, 0);
    assert!(pay(&mut d, customer, "extra", opening, 1).is_err());
    assert_eq!((count(&d, payments), count(&d, entries)), (3,4));
    let history: Vec<(i64, String)> = d.prepare(&format!("SELECT amount,kind FROM {entries} ORDER BY id")).unwrap().query_map([], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(history, vec![(-300,"payment".into()),(-200,"payment".into()),(300,"reversal".into()),(-800,"payment".into())]);
    for sql in [format!("UPDATE {payments} SET amount=1"), format!("UPDATE {payments} SET payment_time=1"), format!("UPDATE {payments} SET opening_entry_id=-1"), format!("UPDATE {payments} SET global_id='changed'"), format!("DELETE FROM {payments}"), format!("UPDATE {entries} SET amount=1"), format!("DELETE FROM {entries}")] {
        assert!(d.execute(&sql, []).is_err(), "{sql}");
    }
    assert_eq!(d.query_row(&format!("SELECT amount FROM {table} WHERE id=?1"), [opening], |r| r.get::<_,i64>(0)).unwrap(), 1000);
    if customer {
        assert_eq!(sales::customers(&d).unwrap().iter().find(|c| c.id==party).unwrap().receivable,0);
    } else {
        assert_eq!(purchasing::suppliers(&d).unwrap().iter().find(|s| s.id==party).unwrap().payable,0);
    }
}

#[test]
fn item6_customer_partial_receipts_cancel_and_history_are_exact() { payment_lifecycle(true); }

#[test]
fn item6_supplier_partial_payments_cancel_and_history_are_exact() { payment_lifecycle(false); }

#[test]
fn item6_mixed_opening_and_document_ageing_matches_asof_reports() {
    let mut d = db();
    let as_of = 1_775_865_600; // 2026-04-11 00:00 UTC, 100 days after 2026-01-01.
    let w = catalog::save_warehouse(&d, None, "W", "Kho thử").unwrap();
    let p = catalog::save_product(&d, None, "P", "Ống thử", "", None, None, Some(w), "cái").unwrap();
    let u = catalog::units(&d, p).unwrap()[0].id;
    let s: i64 = d.query_row("SELECT id FROM suppliers WHERE code='0001'", [], |r|r.get(0)).unwrap();
    let c: i64 = d.query_row("SELECT id FROM customers WHERE code='0001'", [], |r|r.get(0)).unwrap();
    purchasing::create_purchase(&mut d, s, as_of-30*86_400, "value", 0,0,0, vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:1000,free_quantity:0,goods_value:400,value_weight:400}]).unwrap();
    sales::create_sale(&mut d, c, "retail", as_of-30*86_400, 0,0, vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1000,unit_price:300}]).unwrap();
    for (customer, party, document_net) in [(true,c,300),(false,s,400)] {
        let kind = if customer { "customer_debts" } else { "supplier_debts" };
        import(&mut d, kind, "old,0001,1000,2026-01-01\nfuture,0001,200,2026-04-12", false);
        let openings = debts(&d, customer, party);
        pay(&mut d, customer, "partial", openings[0].id, 150).unwrap();
        let cancelled = pay(&mut d, customer, "cancel-me", openings[1].id, 50).unwrap();
        cancel(&mut d, customer, cancelled).unwrap();
        let buckets = if customer {ledgers::customer_ageing(&d,party,as_of)} else {ledgers::supplier_ageing(&d,party,as_of)}.unwrap();
        assert_eq!(buckets.iter().map(|b| b.amount).collect::<Vec<_>>(), [0,document_net,0,0,1000]);
        // Future opening debt and its payments do not belong to this report.
        assert_eq!(buckets.iter().map(|b| b.amount).sum::<i64>(),document_net+1000);
        assert_eq!(balance(&d,kind),document_net+1050);
        let summary = if customer {reports::customer_ageing(&d,as_of)} else {reports::supplier_ageing(&d,as_of)}.unwrap().into_iter().find(|r|r.party_id==party).unwrap();
        assert_eq!(summary.total,document_net+1000);
        assert_eq!(summary.buckets.iter().map(|b|b.amount).collect::<Vec<_>>(),[0,document_net,0,0,1000]);
    }
}

#[test]
fn item6_opening_ageing_inclusive_boundaries() {
    let d = db();
    let as_of = 1_800_000_000;
    for (table, parties, party_col, customer) in [("customer_opening_entries","customers","customer_id",true), ("supplier_opening_entries","suppliers","supplier_id",false)] {
        let party: i64 = d.query_row(&format!("SELECT id FROM {parties} WHERE code='0001'"), [], |r|r.get(0)).unwrap();
        for (i, days) in [0,1,30,31,60,61,90,91,-1].into_iter().enumerate() {
            d.execute(&format!("INSERT INTO {table}({party_col},amount,import_key,debt_time) VALUES(?1,?2,?3,?4)"),params![party,1_i64<<i,format!("boundary-{i}"),as_of-days*86_400]).unwrap();
        }
        let buckets = if customer {ledgers::customer_ageing(&d,party,as_of)} else {ledgers::supplier_ageing(&d,party,as_of)}.unwrap();
        assert_eq!(buckets.iter().map(|b|b.amount).collect::<Vec<_>>(),[1,6,24,96,128]);
        assert_eq!(buckets.iter().map(|b|b.amount).sum::<i64>(),255);
    }
}

#[test]
fn item6_insert_failure_counts_accepted_and_skipped_without_losing_good_rows() {
    let mut d = db();
    d.execute_batch("CREATE TRIGGER fail_invented_source BEFORE INSERT ON customer_opening_entries WHEN NEW.source_id='fail' BEGIN SELECT RAISE(ABORT,'Lỗi ghi thử nghiệm'); END;").unwrap();
    let rows="fail,0001,10,2026-01-01\ngood,0001,20,2026-01-01";
    let dry=import(&mut d,"customer_debts",rows,true);
    assert_eq!((dry.accepted_rows,dry.skipped_rows,dry.errors.len()),(2,0,0));
    let real=import(&mut d,"customer_debts",rows,false);
    assert_eq!((real.accepted_rows,real.imported_rows,real.skipped_rows,real.errors.len()),(2,1,1,1));
    assert_eq!(balance(&d,"customer_debts"),20);
}
