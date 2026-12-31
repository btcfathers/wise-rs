//! Invented regression fixtures for traceable return cost replay.
use super::*;
use crate::{catalog, ledgers, purchasing, reports, sales, transfers};

fn fixture() -> (Connection, i64, i64, i64, i64, String) {
    let mut db = Connection::open_in_memory().unwrap();crate::governance::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap();
    catalog::migrate(&db).unwrap();
    purchasing::migrate(&db).unwrap();
    sales::migrate(&db).unwrap();
    migrate(&db).unwrap();
    transfers::migrate(&db).unwrap();
    ledgers::migrate(&db).unwrap();
    let w = catalog::save_warehouse(&db, None, "W", "Kho giả").unwrap();
    let p = catalog::save_product(&db, None, "P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let u = catalog::units(&db, p).unwrap()[0].id;
    let s = purchasing::save_supplier(&db, None, "S", "Nhà cung cấp giả").unwrap();
    buy(&mut db, s, w, p, 1, 1_000_000);
    let code = create_pairing_code(&db, 100).unwrap();
    let token = pair_device(&db, &code, "INVENTED", "Giám đốc giả", "director", 101).unwrap();
    (db, w, p, u, s, token)
}

fn buy(db: &mut Connection, s: i64, w: i64, p: i64, time: i64, value: i64) {
    purchasing::create_purchase(db, s, time, "value", 0, 0, 0, vec![purchasing::PurchaseInputLine {
        product_id: p, warehouse_id: w, paid_quantity: 10_000, free_quantity: 0,
        goods_value: value, value_weight: value,
    }]).unwrap();
}

fn doc(id: &str, kind: &str, time: i64, payload: serde_json::Value) -> QueuedDocument {
    QueuedDocument { global_id: id.into(), printed_number: format!("BH-INVENTED-{id}"),
        device_id: "INVENTED".into(), document_type: kind.into(), document_time: time, payload }
}

fn late(value: i64) -> QueuedDocument {
    doc("late", "purchase", 2, serde_json::json!({"supplier_code":"S", "lines":[{
        "product_code":"P", "warehouse_code":"W", "paid_quantity":10_000,
        "free_quantity":0, "goods_value":value
    }]}))
}

fn sale_and_returns(sold: i64, parts: &[i64]) -> Vec<QueuedDocument> {
    let mut docs = vec![doc("sale", "sale", 3, serde_json::json!({
        "customer_code":"WALK-IN", "paid":250_000, "lines":[{
            "product_code":"P", "warehouse_code":"W", "unit_name":"cái",
            "quantity_milli":sold, "unit_price":500_000
        }]
    }))];
    for (i, q) in parts.iter().enumerate() {
        docs.push(doc(&format!("return-{i}"), "return", 4 + i as i64, serde_json::json!({
            "kind":"customer", "customer_code":"WALK-IN", "lines":[{
                "product_code":"P", "warehouse_code":"W", "quantity_milli":q,
                "original_sale_global_id":"sale", "original_sale_line_index":0, "damaged":false
            }]
        })));
    }
    docs
}

fn push(db: &mut Connection, token: &str, docs: Vec<QueuedDocument>) -> PushResponse {
    let reply = apply_push(db, &PushRequest { protocol_version: PROTOCOL_VERSION,
        device_id: "INVENTED".into(), token: token.into(), user_name: "Giám đốc giả".into(), user_role: "director".into(), documents: docs }, 200).unwrap();
    assert!(reply.acks.iter().all(|a| a.accepted), "{reply:?}");
    reply
}

fn snapshot(db: &Connection, table: &str) -> Vec<Vec<String>> {
    let columns = db.prepare(&format!("SELECT * FROM {table}")).unwrap()
        .column_names().iter().map(|c| format!("quote({c})")).collect::<Vec<_>>().join(",");
    let mut stmt = db.prepare(&format!("SELECT {columns} FROM {table} ORDER BY 1,2")).unwrap();
    let count = stmt.column_count();
    stmt.query_map([], |r| (0..count).map(|i| r.get(i)).collect::<rusqlite::Result<Vec<String>>>())
        .unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

fn financials(db: &Connection) -> (Vec<Vec<String>>, Vec<Vec<String>>, i64, i64) {
    (snapshot(db, "return_lines"), snapshot(db, "customer_entries"),
     ledgers::customer_balance(db, 1).unwrap(), ledgers::customer_refund_payable(db, 1).unwrap())
}

fn outcomes(db: &Connection, w: i64, p: i64) -> ((i64, i64), Option<i64>, i64, i64) {
    let return_cost = db.query_row("SELECT COALESCE(SUM(a.cost_value),0) FROM sync_cost_adjustments a JOIN returns r ON r.global_id=a.global_id", [], |r| r.get(0)).unwrap();
    (purchasing::balance(db, p, w).unwrap(), cost_adjustment(db, "sale", 0).unwrap(),
     return_cost, ledgers::profit_for_period(db, 0, 100).unwrap().cost_of_goods)
}

#[test]
fn item4supp_full_return_both_arrival_orders_agree() {
    let mut results = Vec::new();
    for late_first in [false, true] {
        let (mut db, w, p, _, _, token) = fixture();
        if late_first { push(&mut db, &token, vec![late(3_000_000)]); }
        push(&mut db, &token, sale_and_returns(1_000, &[1_000]));
        if !late_first { push(&mut db, &token, vec![late(3_000_000)]); }
        let result = outcomes(&db, w, p);
        eprintln!("full late_first={late_first}: {result:?}");
        results.push(result);
    }
    assert_eq!(results[0], ((20_000, 4_000_000), Some(200_000), 200_000, 0));
    assert_eq!(results[0], results[1]);
}

#[test]
fn item4supp_partial_return_both_arrival_orders_agree() {
    let mut results = Vec::new();
    for late_first in [false, true] {
        let (mut db, w, p, _, _, token) = fixture();
        if late_first { push(&mut db, &token, vec![late(3_000_000)]); }
        push(&mut db, &token, sale_and_returns(2_000, &[1_000]));
        if !late_first { push(&mut db, &token, vec![late(3_000_000)]); }
        let result = outcomes(&db, w, p);
        eprintln!("partial late_first={late_first}: {result:?}");
        results.push(result);
    }
    assert_eq!(results[0], ((19_000, 3_800_000), Some(400_000), 200_000, 200_000));
    assert_eq!(results[0], results[1]);
}

#[test]
fn item4supp_multiple_partial_returns_take_exact_cumulative_remainder() {
    let (mut db, w, p, _, _, token) = fixture();
    push(&mut db, &token, sale_and_returns(3_000, &[1_000, 1_000, 1_000]));
    push(&mut db, &token, vec![late(3_000_007)]);
    eprintln!("multiple partials: {:?}", outcomes(&db, w, p));
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (20_000, 4_000_007));
    assert_eq!(cost_adjustment(&db, "sale", 0).unwrap(), Some(600_001));
    let costs: Vec<_> = (0..3).map(|i| cost_adjustment(&db, &format!("return-{i}"), 0).unwrap()).collect();
    assert_eq!(costs, vec![Some(200_000), Some(200_001), Some(200_000)]);
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 0);
}

#[test]
fn item4supp_replay_is_idempotent_preserves_refunds_and_immutable_rows() {
    let (mut db, w, p, _, _, token) = fixture();
    push(&mut db, &token, sale_and_returns(1_000, &[1_000]));
    let money = financials(&db);
    assert_eq!((money.2, money.3), (-250_000, 250_000));
    let recorded = snapshot(&db, "stock_entries");
    push(&mut db, &token, vec![late(3_000_000)]);
    assert_eq!(financials(&db), money);
    let after = snapshot(&db, "stock_entries");
    assert!(recorded.iter().all(|row| after.contains(row)));
    assert_eq!(db.query_row("SELECT value_delta FROM stock_entries WHERE kind='return'", [], |r| r.get::<_, i64>(0)).unwrap(), 100_000);
    let adjustments = snapshot(&db, "sync_cost_adjustments");
    let supplier_entries = snapshot(&db, "supplier_entries");
    recompute_cost_adjustments(&db).unwrap();
    recompute_cost_adjustments(&db).unwrap();
    assert!(push(&mut db, &token, vec![late(3_000_000)]).acks[0].already_present);
    assert_eq!(snapshot(&db, "stock_entries"), after);
    assert_eq!(snapshot(&db, "sync_cost_adjustments"), adjustments);
    assert_eq!(snapshot(&db, "supplier_entries"), supplier_entries);
    assert_eq!(financials(&db), money);
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (20_000, 4_000_000));
}

#[test]
fn item4supp_profit_reverses_replayed_sale_cost() {
    let (mut db, _, _, _, _, token) = fixture();
    push(&mut db, &token, sale_and_returns(1_000, &[1_000]));
    push(&mut db, &token, vec![late(3_000_000)]);
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 0);
}

#[test]
fn item4supp_stock_reports_use_replayed_return_cost() {
    let (mut db, w, _, _, _, token) = fixture();
    push(&mut db, &token, sale_and_returns(1_000, &[1_000]));
    push(&mut db, &token, vec![late(3_000_000)]);
    let total = reports::total_warehouse(&db, Some(w), None, 100).unwrap();
    let movement = reports::stock_movement(&db, 0, 100, Some(w), None).unwrap();
    eprintln!("reports: total={}, closing={}", total[0].stock_value, movement[0].closing_value);
    assert_eq!((total[0].quantity_milli, total[0].stock_value), (20_000, 4_000_000));
    assert_eq!((movement[0].closing_quantity_milli, movement[0].closing_value), (20_000, 4_000_000));
}

#[test]
fn item4supp_local_rebuild_and_subsequent_sale_use_corrected_average() {
    let (mut db, w, p, u, s, _) = fixture();
    let input = || sales::SaleInputLine { product_id:p, warehouse_id:w, unit_id:u,
        quantity_milli:1_000, unit_price:500_000 };
    let sale = sales::create_sale(&mut db, 1, "retail", 3, 0, 250_000, vec![input()]).unwrap();
    let line = db.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale], |r| r.get(0)).unwrap();
    transfers::create_return(&mut db, "local-return", 4, Some(1), "customer", vec![transfers::ReturnLine {
        product_id:p, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:Some(line), damaged:false,
    }]).unwrap();
    let money = financials(&db);
    buy(&mut db, s, w, p, 2, 3_000_000);
    purchasing::rebuild_balances(&db).unwrap();
    assert_eq!(financials(&db), money);
    eprintln!("local rebuild: {:?}", purchasing::balance(&db, p, w).unwrap());
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (20_000, 4_000_000));
    recompute_cost_adjustments(&db).unwrap();
    assert_eq!(financials(&db), money);
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 0);
    assert_eq!(reports::total_warehouse(&db, Some(w), None, 100).unwrap()[0].stock_value, 4_000_000);
    // Exercise the sales reader even when a stale balance would otherwise hide it.
    let next = sales::create_sale(&mut db, 1, "retail", 5, 0, 0, vec![input()]).unwrap();
    let next_cost: i64 = db.query_row("SELECT cost_value FROM sale_lines WHERE sale_id=?1", [next], |r| r.get(0)).unwrap();
    assert_eq!(next_cost, 200_000);
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (19_000, 3_800_000));
}

#[test]
fn item4supp_mixed_return_lines_keep_ordinals_and_damaged_target() {
    let (mut db, w, p, u, _, token) = fixture();
    // Local outbox identity differs from the immutable sale:<id> stock ID.
    let sale = create_sale_and_enqueue(&mut db, 1, "retail", 3, 0, 0, vec![
        sales::SaleInputLine { product_id:p, warehouse_id:w, unit_id:u, quantity_milli:1_000, unit_price:500_000 },
        sales::SaleInputLine { product_id:p, warehouse_id:w, unit_id:u, quantity_milli:2_000, unit_price:500_000 },
    ]).unwrap();
    let lines = db.prepare("SELECT id FROM sale_lines WHERE sale_id=?1 ORDER BY id").unwrap()
        .query_map([sale], |r| r.get::<_, i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    transfers::create_return(&mut db, "mixed", 4, Some(1), "customer", vec![
        transfers::ReturnLine { product_id:p, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:None, damaged:false },
        transfers::ReturnLine { product_id:p, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:Some(lines[1]), damaged:false },
        transfers::ReturnLine { product_id:p, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:Some(lines[0]), damaged:true },
    ]).unwrap();
    let recorded = snapshot(&db, "return_lines");
    push(&mut db, &token, vec![late(3_000_000)]);
    assert_eq!(snapshot(&db, "return_lines"), recorded);
    assert_eq!(cost_adjustment(&db, "mixed", 0).unwrap(), None);
    assert_eq!(cost_adjustment(&db, "mixed", 1).unwrap(), Some(200_000));
    assert_eq!(cost_adjustment(&db, "mixed", 2).unwrap(), Some(200_000));
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (19_000, 3_700_000));
    let damaged:i64 = db.query_row("SELECT warehouse_id FROM return_lines WHERE damaged=1", [], |r| r.get(0)).unwrap();
    assert_eq!(purchasing::balance(&db, p, damaged).unwrap(), (1_000, 200_000));
    assert_eq!(reports::total_warehouse(&db, Some(w), None, 100).unwrap()[0].stock_value, 3_700_000);
    assert_eq!(reports::total_warehouse(&db, Some(damaged), None, 100).unwrap()[0].stock_value, 200_000);
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 200_000);
}

#[test]
fn item4supp_return_adjustment_failure_rolls_back_balances_and_sale_adjustments() {
    let (mut db, w, p, _, s, token) = fixture();
    push(&mut db, &token, sale_and_returns(1_000, &[1_000]));
    buy(&mut db, s, w, p, 2, 3_000_000);
    let balances = snapshot(&db, "stock_balances");
    let adjustments = snapshot(&db, "sync_cost_adjustments");
    let stock = snapshot(&db, "stock_entries");
    let money = financials(&db);
    assert_eq!(cost_adjustment(&db, "sale", 0).unwrap(), Some(100_000));
    db.execute_batch("CREATE TRIGGER fixture_fail_return_adjustment BEFORE INSERT ON sync_cost_adjustments
        WHEN NEW.global_id='return-0' AND NEW.cost_value=200000
          AND (SELECT cost_value FROM sync_cost_adjustments WHERE global_id='sale' AND line_index=0)=200000
        BEGIN SELECT RAISE(ABORT,'fixture return adjustment failure'); END;").unwrap();
    let error = recompute_cost_adjustments(&db).unwrap_err();
    assert!(error.to_string().contains("fixture return adjustment failure"), "{error}");
    assert_eq!(snapshot(&db, "stock_balances"), balances);
    assert_eq!(snapshot(&db, "sync_cost_adjustments"), adjustments);
    assert_eq!(snapshot(&db, "stock_entries"), stock);
    assert_eq!(financials(&db), money);
}

#[test]
fn item4supp_local_linkage_and_profit_work_without_sync_tables() {
    let (mut db, w, p, u, s, _) = fixture();
    db.execute_batch("DROP TABLE sync_local_documents; DROP TABLE sync_cost_adjustments;").unwrap();
    let sale = sales::create_sale(&mut db, 1, "retail", 3, 0, 0, vec![sales::SaleInputLine {
        product_id:p, warehouse_id:w, unit_id:u, quantity_milli:1_000, unit_price:500_000,
    }]).unwrap();
    let line = db.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [sale], |r| r.get(0)).unwrap();
    transfers::create_return(&mut db, "no-sync", 4, Some(1), "customer", vec![transfers::ReturnLine {
        product_id:p, warehouse_id:w, quantity_milli:1_000, original_sale_line_id:Some(line), damaged:false,
    }]).unwrap();
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 0);
    buy(&mut db, s, w, p, 2, 3_000_000);
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (20_000, 4_000_000));
    // Without the derived table, profit retains recorded sale/return costs.
    assert_eq!(ledgers::profit_for_period(&db, 0, 100).unwrap().cost_of_goods, 0);
}

#[test]
fn item4supp_unlinked_return_in_purchasing_only_schema_keeps_recorded_value() {
    let db = Connection::open_in_memory().unwrap();
    catalog::migrate(&db).unwrap();
    purchasing::migrate(&db).unwrap();
    let w = catalog::save_warehouse(&db, None, "W", "Kho giả").unwrap();
    let p = catalog::save_product(&db, None, "P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    db.execute("INSERT INTO stock_entries(document_time,document_id,warehouse_id,product_id,quantity_delta,value_delta,kind)
        VALUES(1,'unlinked-return',?1,?2,1000,123456,'return')", params![w,p]).unwrap();
    purchasing::rebuild_balances(&db).unwrap();
    assert_eq!(purchasing::balance(&db, p, w).unwrap(), (1_000, 123_456));
}
