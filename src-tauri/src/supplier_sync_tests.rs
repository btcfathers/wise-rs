//! Item 5 supplier regressions. Every party, document and amount is invented.
use super::*;
use crate::{catalog, governance, ledgers, purchasing, sales};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

fn fixture(device: &str) -> (Connection, i64, i64) {
    let mut db = Connection::open_in_memory().unwrap();crate::governance::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap();
    for m in [governance::migrate, catalog::migrate, purchasing::migrate, sales::migrate,
        migrate, crate::transfers::migrate, ledgers::migrate, crate::stocktake::migrate] { m(&db).unwrap(); }
    db.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'", [device]).unwrap();
    if device == "FAKE-B" { purchasing::save_supplier(&db, None, "UNRELATED", "NCC giả khác").unwrap(); }
    let s = purchasing::save_supplier(&db, None, "FAKE-S", "NCC giả <test>").unwrap();
    let w = catalog::save_warehouse(&db, None, "FAKE-W", "Kho giả").unwrap();
    let p = catalog::save_product(&db, None, "FAKE-P", "Hàng giả", "", None, None, Some(w), "cái").unwrap();
    let purchase = purchasing::create_purchase(&mut db, s, 1, "value", 0, 0, 0,
        vec![purchasing::PurchaseInputLine { product_id:p, warehouse_id:w, paid_quantity:1_000,
            free_quantity:0, goods_value:100_000, value_weight:100_000 }]).unwrap();
    db.execute("INSERT INTO sync_local_documents VALUES('purchase',?1,'FAKE-PURCHASE')", [purchase]).unwrap();
    (db, s, purchase)
}
fn pair(server: &Connection, client: &Connection) -> String {
    let device = state_value(client, "device_id").unwrap().unwrap();
    let code = create_pairing_code(server, 100).unwrap();
    let token = pair_device(server, &code, &device, "Local director", "director", 101).unwrap();
    store_paired_device(client, &token, "Local director", "director").unwrap(); token
}
fn pull_request(client: &Connection, token: &str) -> PullRequest {
    PullRequest { device_id:state_value(client,"device_id").unwrap().unwrap(), token:token.into(),
        user_name:"Local director".into(), user_role:"director".into(), offset:0, snapshot_id:None,ageing_version:None }
}
fn pull(server: &Connection, client: &mut Connection, token: &str) {
    let mut req = pull_request(client, token); let mut rows = Vec::new();
    loop { let page = apply_pull(server, &req, 200).unwrap(); rows.extend(page.rows);
        if let Some(offset) = page.next_offset {req.offset=offset;req.snapshot_id=Some(page.snapshot_id)}
        else {receive_snapshot(client, &rows, page.snapshot_at).unwrap();break} }
}
fn network(mut server: Connection, client: &mut Connection) -> (Connection, Result<SyncStatus,String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap(); let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap(); let done = Arc::new(AtomicBool::new(false)); let stop=done.clone();
    let thread=std::thread::spawn(move || {while !stop.load(Ordering::SeqCst) {
        match serve_once(&listener,&mut server) {Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(1)),Err(e)=>panic!("{e}")}
    } server});
    let result=sync_now(client,addr);done.store(true,Ordering::SeqCst);(thread.join().unwrap(),result)
}
fn count(d:&Connection,table:&str)->i64 {d.query_row(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap()}
fn balances(d:&Connection,s:i64)->(i64,i64) {(ledgers::supplier_balance(d,s).unwrap(),ledgers::supplier_refund_receivable(d,s).unwrap())}

#[test]
fn supplier_sync_pull_maps_business_code_and_retains_only_unacknowledged_delta() {
    let (mut server,ss,sp)=fixture("FAKE-SERVER");let(mut b,bs,bp)=fixture("FAKE-B");let token=pair(&server,&b);
    ledgers::create_supplier_payment(&mut server,"FAKE-SERVER-PAY",sp,2,20_000).unwrap();
    pull(&server,&mut b,&token);assert_eq!(balances(&b,bs),(80_000,0));
    create_supplier_payment_and_enqueue(&mut b,bp,3,30_000).unwrap();
    pull(&server,&mut b,&token);assert_eq!(balances(&b,bs),(50_000,0));
    pull(&server,&mut b,&token);assert_eq!(balances(&b,bs),(50_000,0));
    let(server,result)=network(server,&mut b);assert_eq!(result.unwrap().pending,0);
    assert_eq!(balances(&b,bs),balances(&server,ss));assert_eq!(balances(&b,bs),(50_000,0));
    assert_eq!(count(&b,"supplier_payment_entries"),1);
}

#[test]
fn supplier_sync_two_tills_keep_evidence_and_reconcile_twenty_thousand_before_after_refund() {
    for reverse in [false,true] {
        let(server,ss,_)=fixture("FAKE-SERVER");let(mut a,sa,pa)=fixture("FAKE-A");let(mut b,sb,pb)=fixture("FAKE-B");
        pair(&server,&a);pair(&server,&b);
        create_supplier_payment_and_enqueue(&mut a,pa,3,60_000).unwrap();
        let bpmt=create_supplier_payment_and_enqueue(&mut b,pb,3,60_000).unwrap();
        if reverse {std::mem::swap(&mut a,&mut b);}
        let doc=pending(&b).unwrap().remove(0);
        let(server,result)=network(server,&mut a);assert_eq!(result.unwrap().pending,0);
        let(mut server,result)=network(server,&mut b);let status=result.unwrap();assert_eq!((status.pending,status.conflicts),(0,1));
        assert_eq!(balances(&server,ss),(40_000,0));
        let c=list_sync_conflicts(&server).unwrap().remove(0);
        assert_eq!((c.amount,c.owed_at_conflict,c.excess),(60_000,40_000,20_000));assert_eq!(c.payload,doc.payload);
        let client_s=if reverse {sa}else{sb};
        assert_eq!(balances(&b,client_s),(40_000,0),"a held payment cannot reduce authoritative debt below zero");
        let display=serde_json::to_value(&status).unwrap();
        assert_eq!(display["payment_conflicts"][0]["global_id"],doc.global_id);
        assert_eq!(display["payment_conflicts"][0]["printed_number"],doc.printed_number);
        assert_eq!(count(&server,"supplier_payments"),1);
        // A duplicate delivery still reports the same unresolved conflict, without posting it.
        let req=PushRequest{protocol_version:PROTOCOL_VERSION,device_id:doc.device_id.clone(),token:state_value(&b,"device_token").unwrap().unwrap(),user_name:"Local director".into(),user_role:"director".into(),documents:vec![doc.clone()]};
        let ack=apply_push(&mut server,&req,9).unwrap().acks.remove(0);assert!(ack.accepted&&ack.already_present&&ack.conflict);
        resolve_sync_conflict(&mut server,&doc.global_id,"apply_partial_refund_excess",10).unwrap();
        assert!(resolve_sync_conflict(&mut server,&doc.global_id,"apply_partial_refund_excess",11).is_err());
        assert_eq!(balances(&server,ss),(0,20_000));
        assert_eq!(server.query_row::<i64,_,_>("SELECT SUM(amount) FROM supplier_payments",[],|r|r.get(0)).unwrap(),100_000);
        let(server,result)=network(server,&mut b);assert_eq!(result.unwrap().conflicts,0);assert_eq!(balances(&b,client_s),(0,20_000));
        assert_eq!(purchasing::suppliers(&b).unwrap().into_iter().find(|s|s.id==client_s).unwrap().payable,0);
        let(mut server,result)=network(server,&mut a);assert!(result.is_ok());assert_eq!(balances(&a,if reverse {sb}else{sa}),(0,20_000));
        mark_sync_refund_paid(&mut server,&doc.global_id,12).unwrap();assert!(mark_sync_refund_paid(&mut server,&doc.global_id,13).is_err());
        let(server,result)=network(server,&mut b);assert!(result.is_ok());assert_eq!(balances(&b,client_s),(0,0));
        let(server,result)=network(server,&mut a);assert!(result.is_ok());assert_eq!(balances(&a,if reverse {sb}else{sa}),(0,0));
        assert_eq!(count(&server,"supplier_payment_entries"),2);assert_eq!(count(&b,"supplier_payment_entries"),1);
        assert_eq!(b.query_row::<i64,_,_>("SELECT amount FROM supplier_payments",[],|r|r.get(0)).unwrap(),60_000);
        assert_eq!(list_sync_conflicts(&b).unwrap()[0].payload,doc.payload);
        assert!(server.execute("DELETE FROM sync_conflicts",[]).is_err());assert!(server.execute("DELETE FROM sync_refunds",[]).is_err());
        assert!(server.execute("UPDATE supplier_payment_entries SET amount=0",[]).is_err());
        let _=bpmt;
    }
}

#[test]
fn supplier_sync_full_refund_selection_is_not_confirmation_of_cash_received() {
    let(server,ss,_)=fixture("FAKE-SERVER");let(mut a,_,pa)=fixture("FAKE-A");let(mut b,sb,pb)=fixture("FAKE-B");pair(&server,&a);pair(&server,&b);
    create_supplier_payment_and_enqueue(&mut a,pa,3,60_000).unwrap();create_supplier_payment_and_enqueue(&mut b,pb,3,60_000).unwrap();
    let(server,r)=network(server,&mut a);r.unwrap();let(mut server,r)=network(server,&mut b);r.unwrap();
    let c=list_sync_conflicts(&server).unwrap().remove(0);
    resolve_sync_conflict(&mut server,&c.global_id,"refund_full",10).unwrap();
    assert_eq!(balances(&server,ss),(40_000,60_000));
    let state:(String,Option<i64>)=server.query_row("SELECT status,paid_at FROM sync_refunds",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();assert_eq!(state,("pending".into(),None));
    let(mut server,r)=network(server,&mut b);r.unwrap();assert_eq!(balances(&b,sb),(40_000,60_000));
    mark_sync_refund_paid(&mut server,&c.global_id,12).unwrap();let(server,r)=network(server,&mut b);r.unwrap();assert_eq!(balances(&b,sb),(40_000,0));
    assert_eq!(count(&server,"supplier_payments"),1);assert_eq!(count(&b,"supplier_payments"),1);
}

#[test]
fn supplier_sync_replay_failure_blocks_other_clients_pull_and_retry_does_not_duplicate() {
    let(server,ss,_)=fixture("FAKE-SERVER");let(mut a,_,pa)=fixture("FAKE-A");let(b,_,_)=fixture("FAKE-B");pair(&server,&a);let tb=pair(&server,&b);
    create_supplier_payment_and_enqueue(&mut a,pa,3,60_000).unwrap();
    server.execute_batch("CREATE TRIGGER fake_replay_failure BEFORE DELETE ON stock_balances BEGIN SELECT RAISE(ABORT,'invented replay failure'); END;").unwrap();
    let(server,result)=network(server,&mut a);assert!(result.unwrap_err().contains("invented replay failure"));
    assert_eq!(count(&server,"supplier_payments"),1);assert_eq!(balances(&server,ss),(40_000,0));
    let before=status(&a,"client").unwrap();assert_eq!(before.pending,1);assert_eq!(before.last_success_at,None);
    assert!(apply_pull(&server,&pull_request(&b,&tb),200).is_err(),"another client must not publish stale cost as a completed snapshot");
    let(server,result)=network(server,&mut a);assert!(result.is_err());assert_eq!(count(&server,"supplier_payments"),1);
    server.execute_batch("DROP TRIGGER fake_replay_failure").unwrap();
    let(server,result)=network(server,&mut a);assert_eq!(result.unwrap().pending,0);
    assert_eq!(count(&server,"supplier_payments"),1);assert_eq!(count(&server,"supplier_payment_entries"),1);assert_eq!(count(&server,"sync_processed"),1);
    assert!(status(&a,"client").unwrap().last_success_at.is_some());
}

#[test]
fn supplier_sync_legacy_pending_payment_keeps_its_delta_after_upgrade() {
    let(server,_,_)=fixture("FAKE-SERVER");let(mut a,sa,pa)=fixture("FAKE-A");let ta=pair(&server,&a);
    create_supplier_payment_and_enqueue(&mut a,pa,3,60_000).unwrap();
    // Simulate the pre-upgrade schema, which had no supplier delta cache.
    a.execute_batch("DROP TABLE sync_outbox_supplier_delta").unwrap();migrate(&a).unwrap();migrate(&a).unwrap();
    pull(&server,&mut a,&ta);assert_eq!(balances(&a,sa),(40_000,0));
    assert_eq!(count(&a,"supplier_payment_entries"),1);assert_eq!(pending(&a).unwrap().len(),1);
}

#[test]
fn supplier_sync_refund_choice_and_receipt_respect_closed_periods() {
    for confirm in [false,true] {
        let(server,ss,_)=fixture("FAKE-SERVER");let(mut a,_,pa)=fixture("FAKE-A");let(mut b,_,pb)=fixture("FAKE-B");pair(&server,&a);pair(&server,&b);
        create_supplier_payment_and_enqueue(&mut a,pa,3,60_000).unwrap();create_supplier_payment_and_enqueue(&mut b,pb,3,60_000).unwrap();
        let(server,r)=network(server,&mut a);r.unwrap();let(mut server,r)=network(server,&mut b);r.unwrap();
        let c=list_sync_conflicts(&server).unwrap().remove(0);
        if confirm {resolve_sync_conflict(&mut server,&c.global_id,"refund_full",5).unwrap();}
        governance::close_period(&server,"FAKE-CLOSED",10,20).unwrap();
        let audit=count(&server,"audit_log");
        let result=if confirm {mark_sync_refund_paid(&mut server,&c.global_id,12)}else{resolve_sync_conflict(&mut server,&c.global_id,"refund_full",12)};
        assert!(result.unwrap_err().to_string().contains("khóa"));assert_eq!(count(&server,"audit_log"),audit);
        assert_eq!(balances(&server,ss),if confirm {(40_000,60_000)}else{(40_000,0)});
        assert_eq!(count(&server,"supplier_payments"),1);
    }
}

#[test]
fn supplier_sync_legacy_purchase_and_correction_deltas_survive_upgrade() {
    for action in ["purchase","purchase_cancel","purchase_replace","supplier_payment_cancel"] {
        let(server,_,_)=fixture("FAKE-SERVER");let(mut a,sa,pa)=fixture("FAKE-A");let ta=pair(&server,&a);
        let p=a.query_row("SELECT id FROM products",[],|r|r.get(0)).unwrap();let w=a.query_row("SELECT id FROM warehouses",[],|r|r.get(0)).unwrap();
        let line=||purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:1_000,free_quantity:0,goods_value:200_000,value_weight:200_000};
        let mut server=server;
        let expected=match action {
            "purchase"=>{create_purchase_and_enqueue(&mut a,sa,2,"value",0,0,0,vec![line()]).unwrap();300_000},
            "purchase_cancel"=>{cancel_purchase_and_enqueue(&mut a,pa,2).unwrap();0},
            "purchase_replace"=>{replace_purchase_and_enqueue(&mut a,pa,sa,2,"value",0,0,0,vec![line()]).unwrap();200_000},
            _=>{let id=create_supplier_payment_and_enqueue(&mut a,pa,2,60_000).unwrap();let(s,r)=network(server,&mut a);r.unwrap();server=s;cancel_supplier_payment_and_enqueue(&mut a,id,3).unwrap();100_000}
        };
        a.execute_batch("DROP TABLE sync_outbox_supplier_delta").unwrap();migrate(&a).unwrap();migrate(&a).unwrap();
        pull(&server,&mut a,&ta);assert_eq!(balances(&a,sa),(expected,0),"{action}");
    }
}

#[test]
fn supplier_sync_opening_debts_stay_local_while_purchase_debt_is_shared() {
    let(mut server,ss,_)=fixture("FAKE-SERVER");let(mut a,sa,_)=fixture("FAKE-A");let ta=pair(&server,&a);
    let csv=|amount|format!("source_id,code,amount,debt_date\nFAKE-OPENING,FAKE-S,{amount},2026-12-01");
    crate::stocktake::import_legacy_csv(&mut server,"supplier_debts",&csv(50_000),false,1).unwrap();
    crate::stocktake::import_legacy_csv(&mut a,"supplier_debts",&csv(70_000),false,1).unwrap();
    pull(&server,&mut a,&ta);assert_eq!(balances(&server,ss),(150_000,0));assert_eq!(balances(&a,sa),(170_000,0));
    assert_eq!(count(&a,"supplier_opening_entries"),1);
}
