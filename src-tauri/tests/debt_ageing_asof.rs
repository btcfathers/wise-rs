//! Historical ageing regressions. All documents and parties are invented.
use rusqlite::{params, Connection};
use wise_lib::{catalog, governance, ledgers, purchasing, reports, sales, sync, transfers};

const DAY: i64 = 86_400;
// 2026-12-01 00:00:00 ICT (UTC+7). Backend timestamps are inclusive Unix seconds.
const START: i64 = 1_796_058_000;
fn end(day: i64) -> i64 { START + day * DAY - 1 }
fn noon(day: i64) -> i64 { START + (day - 1) * DAY + 12 * 3600 }

struct Fixture { db: Connection, customer: bool, party: i64, w: i64, p: i64, u: i64 }
impl Fixture {
    fn new(customer: bool) -> Self {
        let mut db = Connection::open_in_memory().unwrap();
        governance::set_current_user(&db, "Test director", "director", "FAKE", Some("2468")).unwrap();
        catalog::migrate(&db).unwrap();
        purchasing::migrate(&db).unwrap();
        sales::migrate(&db).unwrap();
        sync::migrate(&db).unwrap();
        transfers::migrate(&db).unwrap();
        let w = catalog::save_warehouse(&db, None, "FAKE-W", "Kho giả",).unwrap();
        let p = catalog::save_product(&db, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
        let u = catalog::units(&db, p).unwrap()[0].id;
        let party = if customer { 1 } else { purchasing::save_supplier(&db, None, "FAKE-S", "NCC giả").unwrap() };
        let seed_supplier = purchasing::save_supplier(&db, None, "FAKE-SEED", "NCC vốn giả").unwrap();
        purchasing::create_purchase(&mut db, seed_supplier, START - DAY, "value", 0, 0, 1_000_000,
            vec![purchasing::PurchaseInputLine { product_id: p, warehouse_id: w,
                paid_quantity: 1_000_000, free_quantity: 0, goods_value: 1_000_000, value_weight: 1_000_000 }]).unwrap();
        Self { db, customer, party, w, p, u }
    }
    fn party_name(&self) -> &str { if self.customer { "customer" } else { "supplier" } }
    fn document(&mut self, time: i64, amount: i64, paid: i64) -> i64 {
        if self.customer {
            sales::create_sale(&mut self.db, self.party, "retail", time, 0, paid, vec![sales::SaleInputLine {
                product_id: self.p, warehouse_id: self.w, unit_id: self.u, quantity_milli: 1000, unit_price: amount,
            }]).unwrap()
        } else {
            purchasing::create_purchase(&mut self.db, self.party, time, "value", 0, 0, paid, vec![purchasing::PurchaseInputLine {
                product_id: self.p, warehouse_id: self.w, paid_quantity: 1000, free_quantity: 0, goods_value: amount, value_weight: amount,
            }]).unwrap()
        }
    }
    fn pay(&mut self, document: i64, time: i64, amount: i64) -> i64 {
        let global = format!("fake-payment-{document}-{time}");
        if self.customer { ledgers::create_customer_payment(&mut self.db, &global, document, time, amount) }
        else { ledgers::create_supplier_payment(&mut self.db, &global, document, time, amount) }.unwrap()
    }
    fn cancel_payment(&mut self, payment: i64, time: i64) {
        if self.customer { sync::cancel_customer_payment_and_enqueue(&mut self.db, payment, time) }
        else { sync::cancel_supplier_payment_and_enqueue(&mut self.db, payment, time) }.unwrap();
    }
    fn cancel_document(&mut self, document: i64, time: i64) {
        if self.customer { sales::cancel_sale(&mut self.db, document, time) }
        else { purchasing::cancel_purchase(&mut self.db, document, time) }.unwrap();
    }
    fn opening(&self, time: Option<i64>, amount: i64, key: &str) -> i64 {
        let party = self.party_name();
        self.db.execute(&format!("INSERT INTO {party}_opening_entries({party}_id,amount,import_key,debt_time) VALUES(?1,?2,?3,?4)"), params![self.party, amount, key, time]).unwrap();
        self.db.last_insert_rowid()
    }
    fn pay_opening(&mut self, opening: i64, time: i64, amount: i64) -> i64 {
        if self.customer { ledgers::create_customer_opening_payment(&mut self.db, "fake-opening-payment", opening, time, amount) }
        else { ledgers::create_supplier_opening_payment(&mut self.db, "fake-opening-payment", opening, time, amount) }.unwrap()
    }
    fn assert_at(&self, as_of: i64, expected: i64) {
        let changes = self.db.total_changes();
        let buckets = if self.customer { ledgers::customer_ageing(&self.db, self.party, as_of) }
        else { ledgers::supplier_ageing(&self.db, self.party, as_of) }.unwrap();
        assert_eq!(buckets.iter().map(|b| b.amount).sum::<i64>(), expected, "{} direct at {as_of}", self.party_name());
        let rows = if self.customer { reports::customer_ageing(&self.db, as_of) }
        else { reports::supplier_ageing(&self.db, as_of) }.unwrap();
        let row = rows.iter().find(|r| r.party_id == self.party).unwrap();
        assert_eq!(row.total, expected, "{} summary at {as_of}", self.party_name());
        assert_eq!(row.buckets.iter().map(|b| (&b.label,b.amount)).collect::<Vec<_>>(), buckets.iter().map(|b| (&b.label,b.amount)).collect::<Vec<_>>());
        assert_eq!(self.db.total_changes(), changes, "reports must be read-only");
    }
    fn assert_current(&self, expected: i64) {
        let balance = if self.customer { ledgers::customer_balance(&self.db, self.party) }
        else { ledgers::supplier_balance(&self.db, self.party) }.unwrap();
        assert_eq!(balance, expected);
        self.assert_at(sync::unix_now(), expected);
    }
}

fn timeline(customer: bool) {
    let mut f = Fixture::new(customer);
    let first = f.document(noon(1), 1_000_000, 0);
    f.pay(first, noon(3), 600_000);
    f.document(noon(4), 200_000, 0);
    f.assert_at(end(2), 1_000_000);
    f.assert_at(end(3), 400_000);
    f.assert_at(end(4), 600_000);
    f.assert_current(600_000);
}

fn cancelled_document(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.document(noon(1), 1_000_000, 100_000);
    f.pay(original, noon(2), 200_000);
    f.cancel_document(original, end(3));
    f.assert_at(end(2), 700_000);
    f.assert_at(end(3)-1, 700_000);
    f.assert_at(end(3), 0);
    f.assert_at(end(4), 0);
    // Cancellation's refund side must not offset another outstanding document.
    f.document(noon(4), 300_000, 0);
    f.assert_at(end(4), 300_000);
}

fn cancelled_payment(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.document(noon(1), 1_000_000, 0);
    let payment = f.pay(original, noon(3), 600_000);
    f.cancel_payment(payment, end(4));
    f.assert_at(end(2), 1_000_000);
    f.assert_at(end(3), 400_000);
    f.assert_at(end(4)-1, 400_000);
    f.assert_at(end(4), 1_000_000);
    f.assert_current(1_000_000);
}

fn opening_history(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.opening(Some(noon(1)), 1_000_000, "fake-original");
    f.opening(Some(noon(4)), 200_000, "fake-future");
    f.opening(None, 17, "fake-undated-legacy");
    let payment = f.pay_opening(original, noon(3), 600_000);
    // Exercise the same approved correction path with an explicit effective date.
    governance::set_current_user(&f.db, "Test accountant", "accountant", "FAKE-A", None).unwrap();
    let error = if customer { ledgers::cancel_customer_opening_payment(&mut f.db, payment) }
    else { ledgers::cancel_supplier_opening_payment(&mut f.db, payment) }.unwrap_err();
    assert!(error.to_string().contains("chờ"));
    let request = f.db.query_row("SELECT id FROM cancellation_requests WHERE status='pending'", [], |r|r.get(0)).unwrap();
    governance::set_current_user(&f.db, "Test director", "director", "FAKE", Some("2468")).unwrap();
    governance::decide_cancellation(&mut f.db, request, true, end(4)).unwrap();
    f.assert_at(end(2), 1_000_017);
    f.assert_at(end(3), 400_017);
    f.assert_at(end(4)-1, 600_017);
    f.assert_at(end(4), 1_200_017);
    f.assert_current(1_200_017);
}

fn ict_boundaries(customer: bool) {
    let mut f = Fixture::new(customer);
    let cutoff = end(2);
    // 23:59 ICT, exactly 23:59:59, then 00:01 on the following day.
    let first = f.document(cutoff-59, 1_000_000, 0);
    f.document(cutoff, 20_000, 0);
    f.document(cutoff+61, 200_000, 0);
    f.pay(first, cutoff, 100_000);
    f.pay(first, cutoff+61, 400_000);
    f.assert_at(cutoff-1, 1_000_000);
    f.assert_at(cutoff, 920_000);
    f.assert_at(cutoff+60, 920_000);
    f.assert_at(cutoff+61, 720_000);
    f.assert_current(720_000);
}

fn opening_ict_boundaries(customer: bool) {
    let mut f = Fixture::new(customer);
    let cutoff = end(2);
    let opening = f.opening(Some(cutoff), 1_000_000, "fake-at-cutoff");
    f.opening(Some(cutoff+61), 200_000, "fake-after-cutoff");
    f.pay_opening(opening, cutoff, 600_000);
    f.assert_at(cutoff-1, 0);
    f.assert_at(cutoff, 400_000);
    f.assert_at(cutoff+60, 400_000);
    f.assert_at(cutoff+61, 600_000);
    f.assert_current(600_000);
}

macro_rules! both_parties {
    ($customer:ident, $supplier:ident, $scenario:ident) => {
        #[test] fn $customer() { $scenario(true); }
        #[test] fn $supplier() { $scenario(false); }
    };
}
both_parties!(customer_required_timeline, supplier_required_timeline, timeline);
both_parties!(customer_document_cancel_cutoff, supplier_document_cancel_cutoff, cancelled_document);
both_parties!(customer_payment_cancel_cutoff, supplier_payment_cancel_cutoff, cancelled_payment);
both_parties!(customer_opening_history, supplier_opening_history, opening_history);
both_parties!(customer_ict_boundaries, supplier_ict_boundaries, ict_boundaries);
both_parties!(customer_opening_ict_boundaries, supplier_opening_ict_boundaries, opening_ict_boundaries);

#[test]
fn customer_return_after_cutoff_and_refund_do_not_offset_other_debts() {
    let mut f = Fixture::new(true);
    let original = f.document(noon(1), 1_000_000, 800_000);
    let line = f.db.query_row("SELECT id FROM sale_lines WHERE sale_id=?1", [original], |r|r.get(0)).unwrap();
    transfers::create_return(&mut f.db, "fake-return", noon(3), Some(f.party), "customer", vec![transfers::ReturnLine {
        product_id:f.p, warehouse_id:f.w, quantity_milli:1000, original_sale_line_id:Some(line), damaged:false,
    }]).unwrap();
    f.document(noon(4), 300_000, 0);
    let refund = ledgers::customer_refund_payable(&f.db, f.party).unwrap();
    f.assert_at(end(2), 200_000);
    f.assert_at(end(3), 0);
    f.assert_at(end(4), 300_000);
    assert_eq!(refund, 500_000);
    assert_eq!(ledgers::customer_refund_payable(&f.db, f.party).unwrap(), refund);
}

fn multiple_parties(customer: bool) {
    let mut f = Fixture::new(customer);
    let first_party = f.party;
    let first = f.document(noon(1), 1_000_000, 0);
    f.pay(first, noon(3), 600_000);
    f.party = if customer {
        sales::save_customer(&f.db, None, "FAKE-SECOND", "Khách giả hai", "retail").unwrap()
    } else {
        purchasing::save_supplier(&f.db, None, "FAKE-SECOND", "NCC giả hai").unwrap()
    };
    f.document(noon(4), 200_000, 0);
    for (day, expected) in [(2, 1_000_000), (3, 400_000), (4, 600_000)] {
        let changes = f.db.total_changes();
        let rows = if customer { reports::customer_ageing(&f.db, end(day)) }
            else { reports::supplier_ageing(&f.db, end(day)) }.unwrap();
        assert_eq!(rows.iter().map(|r| r.total).sum::<i64>(), expected);
        for row in rows {
            let direct = if customer { ledgers::customer_ageing(&f.db, row.party_id, end(day)) }
                else { ledgers::supplier_ageing(&f.db, row.party_id, end(day)) }.unwrap();
            assert_eq!(row.total, direct.iter().map(|b| b.amount).sum::<i64>());
        }
        assert_eq!(f.db.total_changes(), changes);
    }
    f.party = first_party;
    f.assert_current(400_000);
}
both_parties!(customer_multiple_party_summary, supplier_multiple_party_summary, multiple_parties);

fn synced_payment_reversal(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.document(noon(1), 1_000_000, 0);
    let payment = f.pay(original, noon(3), 600_000);
    let kind = format!("{}_payment", f.party_name());
    let global = format!("fake-payment-{original}-{}", noon(3));
    f.db.execute("INSERT INTO sync_local_documents(local_type,local_id,global_id) VALUES(?1,?2,?3)",
        params![kind, payment, global]).unwrap();
    let code = sync::create_pairing_code(&f.db, noon(4)).unwrap();
    let token = sync::pair_device(&f.db, &code, "FAKE-CLIENT", "Test director", "director", noon(4)+1).unwrap();
    let request = sync::PushRequest {
        protocol_version: sync::PROTOCOL_VERSION, device_id: "FAKE-CLIENT".into(), token,
        user_name: "Test director".into(), user_role: "director".into(),
        documents: vec![sync::QueuedDocument {
            global_id: "fake-synced-cancellation".into(), printed_number: "FAKE-CANCEL-1".into(),
            device_id: "FAKE-CLIENT".into(), document_type: format!("{kind}_cancel"),
            payload: serde_json::json!({"original_global_id": global}), document_time: end(4),
        }],
    };
    let first = sync::apply_push(&mut f.db, &request, noon(5)).unwrap();
    assert!(first.acks[0].accepted, "{:?}", first.acks);
    assert!(sync::apply_push(&mut f.db, &request, noon(5)+1).unwrap().acks[0].already_present);
    assert_eq!(f.db.query_row("SELECT COUNT(*) FROM cancellation_requests", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
    f.assert_at(end(2), 1_000_000);
    f.assert_at(end(3), 400_000);
    f.assert_at(end(4)-1, 400_000);
    f.assert_at(end(4), 1_000_000);
    f.assert_current(1_000_000);
}
both_parties!(customer_synced_payment_reversal, supplier_synced_payment_reversal, synced_payment_reversal);

fn replacement_effective_time(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.document(noon(1), 1_000_000, 0);
    governance::set_current_user(&f.db, "Test accountant", "accountant", "FAKE-A", None).unwrap();
    let result = if customer {
        sync::replace_sale_and_enqueue(&mut f.db, original, f.party, "retail", noon(3), 0, 0,
            vec![sales::SaleInputLine { product_id:f.p, warehouse_id:f.w, unit_id:f.u, quantity_milli:1000, unit_price:200_000 }])
    } else {
        sync::replace_purchase_and_enqueue(&mut f.db, original, f.party, noon(3), "value", 0, 0, 0,
            vec![purchasing::PurchaseInputLine { product_id:f.p, warehouse_id:f.w, paid_quantity:1000, free_quantity:0, goods_value:200_000, value_weight:200_000 }])
    };
    assert!(result.unwrap_err().to_string().contains("chờ"));
    let request = f.db.query_row("SELECT id FROM cancellation_requests WHERE status='pending'", [], |r| r.get(0)).unwrap();
    governance::set_current_user(&f.db, "Test director", "director", "FAKE", Some("2468")).unwrap();
    governance::decide_cancellation(&mut f.db, request, true, noon(5)).unwrap();
    f.assert_at(end(2), 1_000_000);
    f.assert_at(noon(3)-1, 1_000_000);
    f.assert_at(noon(3), 200_000);
    f.assert_at(end(4), 200_000);
    f.assert_current(200_000);
}
both_parties!(customer_replacement_effective_time, supplier_replacement_effective_time, replacement_effective_time);

fn undated_legacy_reversal(customer: bool) {
    let mut f = Fixture::new(customer);
    let original = f.document(noon(1), 1_000_000, 0);
    let payment = f.pay(original, noon(3), 600_000);
    // Invent a legacy reversal with no local approval or sync effective date.
    let party = f.party_name();
    let link = if customer { "sale_id" } else { "purchase_id" };
    f.db.execute(&format!("INSERT INTO {party}_payment_entries(payment_id,{link},{party}_id,amount,kind)
        VALUES(?1,?2,?3,600000,'reversal')"), params![payment,original,f.party]).unwrap();
    let changes = f.db.total_changes();
    let error = if customer { ledgers::customer_ageing(&f.db, f.party, end(4)) }
        else { ledgers::supplier_ageing(&f.db, f.party, end(4)) }.unwrap_err();
    assert!(error.to_string().contains("ngày hiệu lực"));
    assert_eq!(f.db.total_changes(), changes);
}
both_parties!(customer_undated_reversal_is_explicit, supplier_undated_reversal_is_explicit, undated_legacy_reversal);

fn refund_balance_is_separate(customer: bool) {
    let mut f = Fixture::new(customer);
    f.document(noon(1), 1_000_000, 0);
    f.db.execute("INSERT INTO sync_refunds(global_id,kind,party_id,amount,status,created_at)
        VALUES('fake-refund',?1,?2,50000,'pending',?3)",
        params![format!("{}_payment", f.party_name()), f.party, noon(3)]).unwrap();
    let before = if customer { ledgers::customer_refund_payable(&f.db, f.party) }
        else { ledgers::supplier_refund_receivable(&f.db, f.party) }.unwrap();
    assert_eq!(before, 50_000);
    f.assert_at(end(2), 1_000_000);
    f.assert_at(end(4), 1_000_000);
    f.assert_current(1_000_000);
    let after = if customer { ledgers::customer_refund_payable(&f.db, f.party) }
        else { ledgers::supplier_refund_receivable(&f.db, f.party) }.unwrap();
    assert_eq!(after, before);
}
both_parties!(customer_refund_kept_separate, supplier_refund_kept_separate, refund_balance_is_separate);
