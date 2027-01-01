//! Item 5 acceptance regressions. All fixtures are invented.
use crate::{catalog, purchasing, sales, ledgers, sync::*};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{net::TcpListener, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

fn fixture(device: &str) -> (Connection,i64,i64,i64,i64) {
    let mut db=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap();
    catalog::migrate(&db).unwrap(); purchasing::migrate(&db).unwrap(); sales::migrate(&db).unwrap(); migrate(&db).unwrap();
    db.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'",[device]).unwrap();
    let w=catalog::save_warehouse(&db,None,"W","Kho thử").unwrap();
    let p=catalog::save_product(&db,None,"P","Hàng thử","",None,None,Some(w),"cái").unwrap();
    let u=catalog::units(&db,p).unwrap()[0].id;
    let s=purchasing::save_supplier(&db,None,"S","NCC thử").unwrap();
    purchasing::create_purchase(&mut db,s,1,"value",0,0,0,vec![buy(p,w,10_000,1_000_000)]).unwrap();
    (db,w,p,u,s)
}
fn buy(p:i64,w:i64,q:i64,v:i64)->purchasing::PurchaseInputLine { purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:q,free_quantity:0,goods_value:v,value_weight:v} }
fn line(p:i64,w:i64,u:i64,q:i64)->sales::SaleInputLine { sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:q,unit_price:100_000} }
fn pair(server:&Connection,client:&Connection,device:&str)->String {
    let code=create_pairing_code(server,100).unwrap(); let token=pair_device(server,&code,device,"Local director","director",101).unwrap();
    store_device_token(client,&token).unwrap(); token
}
fn request(device:&str,token:&str,documents:Vec<QueuedDocument>)->PushRequest { PushRequest{user_name:"Local director".into(),user_role:"director".into(),protocol_version:1,device_id:device.into(),token:token.into(),documents} }
fn network(mut server:Connection,client:&mut Connection)->(Connection,Result<SyncStatus,String>) {
    let listener=TcpListener::bind("127.0.0.1:0").unwrap(); let addr=listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap(); let stop=Arc::new(AtomicBool::new(false)); let done=stop.clone();
    let thread=std::thread::spawn(move || {while !done.load(Ordering::SeqCst) {match serve_once(&listener,&mut server) {Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(1)),Err(e)=>panic!("{e}")}}server});
    let result=sync_now(client,addr); stop.store(true,Ordering::SeqCst); (thread.join().unwrap(),result)
}
fn count(db:&Connection,table:&str)->i64 {db.query_row(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap()}

#[test]
fn item5_500_offline_documents_over_tcp() {
    let(server,_,_,_,_)=fixture("SERVER"); let(mut client,w,p,u,_)=fixture("A"); pair(&server,&client,"A");
    for i in 0..500 {create_sale_and_enqueue(&mut client,1,"retail",10+i,0,0,vec![line(p,w,u,1_000)]).unwrap();}
    let(server,result)=network(server,&mut client); assert_eq!(result.unwrap().pending,0); assert_eq!(count(&server,"sales"),500);
    let(server,result)=network(server,&mut client); assert_eq!(result.unwrap().pending,0); assert_eq!(count(&server,"sales"),500);
}
#[test]
fn item5_pull_updates_stock_and_survives_local_rebuild() {
    let(mut server,sw,sp,_,ss)=fixture("SERVER"); let(mut client,w,p,u,_)=fixture("A"); pair(&server,&client,"A");
    purchasing::create_purchase(&mut server,ss,2,"value",0,0,0,vec![buy(sp,sw,5_000,500_000)]).unwrap();
    create_sale_and_enqueue(&mut client,1,"retail",3,0,0,vec![line(p,w,u,1_000)]).unwrap();
    server.execute_batch("CREATE TRIGGER reject_sale BEFORE INSERT ON sales BEGIN SELECT RAISE(ABORT,'Từ chối thử nghiệm'); END;").unwrap();
    let(_server,result)=network(server,&mut client); assert_eq!(result.unwrap().pending,1);
    assert_eq!(purchasing::balance(&client,p,w).unwrap(),(14_000,1_400_000));
    create_sale_and_enqueue(&mut client,1,"retail",4,0,0,vec![line(p,w,u,1_000)]).unwrap();
    recompute_cost_adjustments(&client).unwrap(); assert_eq!(purchasing::balance(&client,p,w).unwrap(),(13_000,1_300_000));
}
#[test]
fn item5_idempotency_binds_amount_and_type() {
    let(mut server,_,_,_,_)=fixture("SERVER"); let(client,_,_,_,_)=fixture("A"); let token=pair(&server,&client,"A");
    let doc=QueuedDocument{global_id:"A:expense".into(),printed_number:"BH-A-1".into(),device_id:"A".into(),document_type:"expense".into(),payload:json!({"expense_type":"fuel","amount":100,"memo":"Thử","expense_time":10}),document_time:10};
    let req=request("A",&token,vec![doc.clone()]); assert!(apply_push(&mut server,&req,20).unwrap().acks[0].accepted);
    assert!(apply_push(&mut server,&req,21).unwrap().acks[0].already_present);
    for changed in [ {let mut d=doc.clone();d.payload["amount"]=json!(200);d}, {let mut d=doc.clone();d.document_type="sale".into();d} ] {
        let ack=apply_push(&mut server,&request("A",&token,vec![changed]),22).unwrap().acks.remove(0);
        assert!(!ack.accepted,"changed content must be rejected: {ack:?}");
    }
    assert_eq!(count(&server,"expenses"),1);
}
#[test]
fn item5_payment_over_balance_is_recorded_conflict() {
    let(mut server,_,_,_,_)=fixture("SERVER"); let(mut a,w,p,u,_)=fixture("A"); let(mut b,bw,bp,bu,_)=fixture("B");
    let ta=pair(&server,&a,"A"); let tb=pair(&server,&b,"B");
    let sale=create_sale_and_enqueue(&mut a,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();
    let sale_doc=pending(&a).unwrap()[0].clone(); assert!(apply_push(&mut server,&request("A",&ta,vec![sale_doc.clone()]),3).unwrap().acks[0].accepted);
    let bsale=sales::create_sale(&mut b,1,"retail",2,0,0,vec![line(bp,bw,bu,1_000)]).unwrap();
    b.execute("INSERT INTO sync_local_documents VALUES('sale',?1,?2)",params![bsale,sale_doc.global_id]).unwrap();
    create_customer_payment_and_enqueue(&mut a,sale,4,60_000).unwrap(); create_customer_payment_and_enqueue(&mut b,bsale,4,60_000).unwrap();
    let payment=pending(&a).unwrap().into_iter().find(|d|d.document_type=="customer_payment").unwrap();
    assert!(apply_push(&mut server,&request("A",&ta,vec![payment]),5).unwrap().acks[0].accepted);
    let resp=apply_push(&mut server,&request("B",&tb,pending(&b).unwrap()),6).unwrap(); let ack=&resp.acks[0];
    assert!(ack.accepted,"cash evidence must be received as a conflict: {ack:?}");
    assert_eq!(serde_json::to_value(ack).unwrap()["conflict"],true);
    assert_eq!(ledgers::customer_balance(&server,1).unwrap(),40_000); assert_eq!(count(&server,"sync_conflicts"),1);
}

#[test]
fn item5_cancel_replace_and_stocktake_apply_atomically() {
    let(mut server,sw,sp,_,_)=fixture("SERVER"); let(mut c,w,p,u,s)=fixture("A"); let t=pair(&server,&c,"A");
    let old=create_sale_and_enqueue(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();
    let new=replace_sale_and_enqueue(&mut c,old,1,"retail",3,0,0,vec![line(p,w,u,2_000)]).unwrap();
    create_customer_payment_and_enqueue(&mut c,new,4,50_000).unwrap();
    let req=request("A",&t,pending(&c).unwrap()); let r=apply_push(&mut server,&req,10).unwrap();assert!(r.acks.iter().all(|a|a.accepted),"{r:?}");
    assert_eq!(count(&server,"sales"),2);assert_eq!(ledgers::customer_balance(&server,1).unwrap(),150_000);assert_eq!(purchasing::balance(&server,sp,sw).unwrap().0,8_000);
    let cancelled=server.query_row("SELECT COUNT(*) FROM sales WHERE status='cancelled'",[],|r|r.get::<_,i64>(0)).unwrap();assert_eq!(cancelled,1);
    // A failed replacement must not cancel its original or enqueue anything.
    let before=count(&c,"sync_outbox");assert!(replace_sale_and_enqueue(&mut c,new,1,"retail",5,0,0,vec![]).is_err());assert_eq!(count(&c,"sync_outbox"),before);
    let purchase=create_purchase_and_enqueue(&mut c,s,6,"value",0,0,0,vec![buy(p,w,2_000,200_000)]).unwrap();
    let replacement=replace_purchase_and_enqueue(&mut c,purchase,s,7,"value",0,0,0,vec![buy(p,w,3_000,300_000)]).unwrap();
    cancel_purchase_and_enqueue(&mut c,replacement,8).unwrap();
    let r=apply_push(&mut server,&request("A",&t,pending(&c).unwrap()),11).unwrap();assert!(r.acks.iter().all(|a|a.accepted),"{r:?}");assert_eq!(purchasing::balance(&server,sp,sw).unwrap().0,8_000);
    create_stocktake_and_enqueue(&mut c,"COUNT-1","periodic",12,"Đếm thử",vec![crate::stocktake::StocktakeLine{product_id:p,warehouse_id:w,quantity_milli:7_000,unit_cost:100_000}]).unwrap();
    let r=apply_push(&mut server,&request("A",&t,pending(&c).unwrap()),13).unwrap();assert!(r.acks.iter().all(|a|a.accepted),"{r:?}");assert_eq!(purchasing::balance(&server,sp,sw).unwrap(),(7_000,700_000));
}
#[test]
fn item5_cancel_sale_deferred_and_duplicate_are_safe() {
    let(mut server,sw,sp,_,_)=fixture("SERVER");let(mut c,w,p,u,_)=fixture("A");let t=pair(&server,&c,"A");
    let id=create_sale_and_enqueue(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();cancel_sale_and_enqueue(&mut c,id,3).unwrap();
    let docs=pending(&c).unwrap(); let cancel=docs.iter().find(|d|d.document_type=="sale_cancel").unwrap().clone();let original=docs.iter().find(|d|d.document_type=="sale").unwrap().clone();
    let r=apply_push(&mut server,&request("A",&t,vec![cancel.clone()]),4).unwrap();assert!(r.acks[0].accepted);assert!(r.acks[0].reason.as_ref().unwrap().contains("gốc"));
    assert!(apply_push(&mut server,&request("A",&t,vec![original]),5).unwrap().acks[0].accepted);
    let before=count(&server,"stock_entries"); let r=apply_push(&mut server,&request("A",&t,vec![cancel.clone()]),6).unwrap();assert!(r.acks[0].already_present);
    let mut other=cancel;other.global_id.push_str("-again");other.printed_number.push_str("-again");assert!(apply_push(&mut server,&request("A",&t,vec![other]),7).unwrap().acks[0].accepted);
    assert_eq!(count(&server,"stock_entries"),before);assert_eq!(purchasing::balance(&server,sp,sw).unwrap(),(10_000,1_000_000));assert_eq!(ledgers::customer_balance(&server,1).unwrap(),0);
}
#[test]
fn item5_accountant_cancel_requests_and_unmapped_client_guard() {
    let(mut c,w,p,u,s)=fixture("A");let id=create_sale_and_enqueue(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();
    crate::governance::set_current_user(&c,"Kế toán thử","accountant","A",None).unwrap();
    let before=count(&c,"sync_outbox");assert!(cancel_sale_and_enqueue(&mut c,id,3).unwrap_err().to_string().contains("chờ"));assert!(cancel_purchase_and_enqueue(&mut c,1,3).is_err());assert_eq!(count(&c,"sync_outbox"),before);assert_eq!(count(&c,"cancellation_requests"),2);
    let(mut c,w,p,u,_)=fixture("OTHER");let id=sales::create_sale(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();store_device_token(&c,"invented-token").unwrap();assert!(cancel_sale_and_enqueue(&mut c,id,3).unwrap_err().to_string().contains("máy chủ"));let _=s;
}
#[test]
fn item5_bound_identity_device_permissions_and_pull_scope() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(c,_,_,_,_)=fixture("A");
    let code=create_pairing_code(&server,100).unwrap();let token=pair_device(&server,&code,"A","Accountant","accountant",101).unwrap();
    let mut req=request("A",&token,vec![]);req.user_name="Accountant".into();req.user_role="accountant".into();assert!(apply_push(&mut server,&req,200).is_ok());
    req.user_name="Different".into();assert!(apply_push(&mut server,&req,200).unwrap_err().to_string().contains("ghép nối"));req.user_name="Accountant".into();
    let mut d=QueuedDocument{global_id:"deny".into(),printed_number:"BH-A-deny".into(),device_id:"B".into(),document_type:"expense".into(),payload:json!({"amount":10}),document_time:10};req.documents=vec![d.clone()];assert!(!apply_push(&mut server,&req,200).unwrap().acks[0].accepted);
    d.device_id="A".into();d.document_type="sale_cancel".into();req.documents=vec![d];assert!(!apply_push(&mut server,&req,200).unwrap().acks[0].accepted);req.user_role="director".into();assert!(apply_push(&mut server,&req,200).is_err());
    revoke_device(&server,"A").unwrap();req.user_role="accountant".into();assert!(apply_push(&mut server,&req,200).is_err());let _=c;
}
#[test]
fn item5_conflict_resolution_preserves_cash_and_refreshes_client() {
    for resolution in ["apply_partial_refund_excess","refund_full"] {
        let(mut server,_,_,_,_)=fixture("SERVER");let(mut a,w,p,u,_)=fixture("A");let(mut b,bw,bp,bu,_)=fixture("B");let ta=pair(&server,&a,"A");let _tb=pair(&server,&b,"B");
        let sale=create_sale_and_enqueue(&mut a,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();let orig=pending(&a).unwrap()[0].clone();assert!(apply_push(&mut server,&request("A",&ta,vec![orig.clone()]),3).unwrap().acks[0].accepted);acknowledge(&a,&orig.global_id).unwrap();
        let bs=sales::create_sale(&mut b,1,"retail",2,0,0,vec![line(bp,bw,bu,1_000)]).unwrap();b.execute("INSERT INTO sync_local_documents VALUES('sale',?1,?2)",params![bs,orig.global_id]).unwrap();
        create_customer_payment_and_enqueue(&mut a,sale,4,60_000).unwrap();let payment=create_customer_payment_and_enqueue(&mut b,bs,4,60_000).unwrap();
        let(server,result)=network(server,&mut a);assert_eq!(result.unwrap().pending,0);let(mut server,result)=network(server,&mut b);let st=result.unwrap();assert_eq!((st.pending,st.conflicts),(0,1));
        let conflict=list_sync_conflicts(&server).unwrap().remove(0);assert_eq!((conflict.amount,conflict.owed_at_conflict,conflict.excess),(60_000,40_000,20_000));assert_eq!(conflict.status,"pending");
        assert_eq!(ledgers::customer_balance(&server,1).unwrap(),40_000);assert_eq!(list_sync_conflicts(&b).unwrap().len(),1);
        resolve_sync_conflict(&mut server,&conflict.global_id,resolution,10).unwrap();assert!(resolve_sync_conflict(&mut server,&conflict.global_id,resolution,11).is_err());
        let expected=if resolution=="refund_full"{(40_000,60_000,0)}else{(0,100_000,20_000)};
        assert_eq!(ledgers::customer_balance(&server,1).unwrap(),expected.0);assert_eq!(server.query_row("SELECT SUM(amount) FROM customer_payments",[],|r|r.get::<_,i64>(0)).unwrap(),expected.1);assert_eq!(ledgers::customer_refund_payable(&server,1).unwrap(),expected.2);
        let(server,result)=network(server,&mut b);assert_eq!(result.unwrap().conflicts,0);assert_eq!(ledgers::customer_balance(&b,1).unwrap(),expected.0);assert_eq!(sales::customers(&b).unwrap()[0].receivable,expected.0);assert_eq!(ledgers::customer_refund_payable(&b,1).unwrap(),expected.2);
        assert_eq!(b.query_row("SELECT amount FROM customer_payments WHERE id=?1",[payment],|r|r.get::<_,i64>(0)).unwrap(),60_000);assert_eq!(count(&b,"customer_payment_entries"),1);
        let mut server=server;if expected.2>0{mark_sync_refund_paid(&mut server,&conflict.global_id,12).unwrap();let(_server,result)=network(server,&mut b);assert!(result.is_ok());assert_eq!(ledgers::customer_refund_payable(&b,1).unwrap(),0);}
    }
}
#[test]
fn item5_limits_bad_and_single_oversize_do_not_stall() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(mut c,w,p,u,_)=fixture("A");let token=pair(&server,&c,"A");
    create_sale_and_enqueue(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();let good=pending(&c).unwrap()[0].clone();
    let oversized=request("A",&token,vec![good.clone();PUSH_MAX_DOCUMENTS+1]);assert!(apply_push(&mut server,&oversized,10).is_err());assert_eq!(count(&server,"sales"),0);
    let mut huge=good.clone();huge.global_id="huge".into();huge.printed_number="BH-A-HUGE".into();huge.payload["padding"]=json!("x".repeat(PUSH_MAX_BYTES));enqueue(&c,&huge,false).unwrap();
    assert!(apply_push(&mut server,&request("A",&token,vec![huge]),11).is_err());assert_eq!(count(&server,"sales"),0);
    let mut bad=good;bad.global_id="bad".into();bad.printed_number="BH-A-BAD".into();bad.payload["lines"][0]["product_code"]=json!("missing");enqueue(&c,&bad,false).unwrap();
    let(server,result)=network(server,&mut c);assert_eq!(result.unwrap().pending,2);assert_eq!(count(&server,"sales"),1);
    assert_eq!(c.query_row("SELECT status FROM sync_outbox WHERE global_id='huge'",[],|r|r.get::<_,String>(0)).unwrap(),"failed");
    let message:String=c.query_row("SELECT last_error FROM sync_outbox WHERE global_id='huge'",[],|r|r.get(0)).unwrap();assert!(message.contains("giới hạn"));
}

// Transport-neutral companion coverage keeps exercising the complete gates when
// the execution sandbox denies loopback listeners. TCP acceptance tests above remain intact.
fn pull_direct(server:&Connection,client:&mut Connection,device:&str,token:&str) -> Vec<serde_json::Value> {
    let mut req=PullRequest{device_id:device.into(),token:token.into(),user_name:"Local director".into(),user_role:"director".into(),offset:0,snapshot_id:None,ageing_version:None};
    let mut all=Vec::new();
    let at=loop {
        let page=apply_pull(server,&req,50).unwrap();
        assert!(page.rows.len()<=PULL_MAX_ROWS);
        assert!(serde_json::to_vec(&page).unwrap().len()<=PULL_MAX_BYTES);
        all.extend(page.rows);
        match page.next_offset {Some(offset)=>{assert!(offset>req.offset);req.offset=offset;req.snapshot_id=Some(page.snapshot_id)},None=>break page.snapshot_at}
    };
    crate::sync::receive_snapshot(client,&all,at).unwrap();all
}
fn sync_direct(server:&mut Connection,client:&mut Connection,device:&str,token:&str) {
    for batch in pending(client).unwrap().chunks(10) {
        let response=apply_push(server,&request(device,token,batch.to_vec()),30).unwrap();
        for ack in response.acks {
            if ack.conflict {client.execute("UPDATE sync_outbox SET status='conflict' WHERE global_id=?1",[ack.global_id]).unwrap();}
            else if ack.accepted {acknowledge(client,&ack.global_id).unwrap();}
            else {mark_attempt_failed(client,&ack.global_id,ack.reason.as_deref().unwrap()).unwrap();}
        }
    }
    pull_direct(server,client,device,token);
}
#[test]
fn item5_direct_full_payment_conflict_resolution_gate() {
    for resolution in ["apply_partial_refund_excess","refund_full"] {
        let(mut server,_,_,_,_)=fixture("SERVER");let(mut a,w,p,u,_)=fixture("A");let(mut b,bw,bp,bu,_)=fixture("B");
        let ta=pair(&server,&a,"A");let tb=pair(&server,&b,"B");
        let sale=create_sale_and_enqueue(&mut a,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();let original=pending(&a).unwrap()[0].clone();
        sync_direct(&mut server,&mut a,"A",&ta);
        let bs=sales::create_sale(&mut b,1,"retail",2,0,0,vec![line(bp,bw,bu,1_000)]).unwrap();
        b.execute("INSERT INTO sync_local_documents VALUES('sale',?1,?2)",params![bs,original.global_id]).unwrap();
        create_customer_payment_and_enqueue(&mut a,sale,4,60_000).unwrap();let bpmt=create_customer_payment_and_enqueue(&mut b,bs,4,60_000).unwrap();
        let bdoc=pending(&b).unwrap()[0].clone();sync_direct(&mut server,&mut a,"A",&ta);sync_direct(&mut server,&mut b,"B",&tb);
        assert_eq!((status(&b,"client").unwrap().pending,status(&b,"client").unwrap().conflicts),(0,1));
        let again=apply_push(&mut server,&request("B",&tb,vec![bdoc.clone()]),31).unwrap();assert!(again.acks[0].accepted&&again.acks[0].already_present&&again.acks[0].conflict);assert_eq!(again.acks[0].conflict_detail.as_ref().unwrap().owed_at_conflict,40_000);
        assert_eq!(count(&server,"sync_conflicts"),1);
        let c=list_sync_conflicts(&server).unwrap().remove(0);
        assert_eq!((&c.device_id,&c.user_name,&c.original_global_id,&c.party_code),(&"B".to_string(),&"Local director".to_string(),&original.global_id,&"WALK-IN".to_string()));
        assert_eq!((c.amount,c.owed_at_conflict,c.excess),(60_000,40_000,20_000));assert_eq!(c.payload,bdoc.payload);
        assert_eq!(ledgers::customer_balance(&server,1).unwrap(),40_000);
        crate::governance::set_current_user(&server,"Accountant","accountant","SERVER",None).unwrap();
        assert!(resolve_sync_conflict(&mut server,&c.global_id,resolution,40).is_err());
        // Restore the fixture director directly for the remaining resolution assertions.
        server.execute("UPDATE current_user SET app_user_id=(SELECT id FROM app_users WHERE name='Local director' AND machine_id='local')",[]).unwrap();
        resolve_sync_conflict(&mut server,&c.global_id,resolution,40).unwrap();assert!(resolve_sync_conflict(&mut server,&c.global_id,resolution,41).is_err());
        let expected=if resolution=="refund_full"{(40_000,60_000,0)}else{(0,100_000,20_000)};
        assert_eq!(ledgers::customer_balance(&server,1).unwrap(),expected.0);
        assert_eq!(server.query_row("SELECT SUM(amount) FROM customer_payments",[],|r|r.get::<_,i64>(0)).unwrap(),expected.1);
        assert_eq!(ledgers::customer_refund_payable(&server,1).unwrap(),expected.2);
        let resolved=list_sync_conflicts(&server).unwrap().remove(0);assert_eq!((resolved.applied_amount,resolved.excess_amount),if resolution=="refund_full"{(0,60_000)}else{(40_000,20_000)});
        assert_eq!(server.query_row("SELECT amount,status FROM sync_refunds WHERE global_id=?1",[&c.global_id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).unwrap(),if resolution=="refund_full"{(60_000,"paid".into())}else{(20_000,"pending".into())});
        assert!(server.execute("DELETE FROM sync_conflicts",[]).is_err());assert!(server.execute("UPDATE sync_conflicts SET amount=1",[]).is_err());assert!(server.execute("UPDATE sync_refunds SET amount=1",[]).is_err());
        let own_rows=pull_direct(&server,&mut a,"A",&ta);assert!(!own_rows.iter().any(|r|r["kind"]=="conflict"));
        pull_direct(&server,&mut b,"B",&tb);
        assert_eq!(status(&b,"client").unwrap().conflicts,0);assert_eq!(ledgers::customer_balance(&b,1).unwrap(),expected.0);
        assert_eq!(sales::customers(&b).unwrap()[0].receivable,expected.0);assert_eq!(ledgers::customer_refund_payable(&b,1).unwrap(),expected.2);
        assert_eq!(b.query_row("SELECT amount FROM customer_payments WHERE id=?1",[bpmt],|r|r.get::<_,i64>(0)).unwrap(),60_000);assert_eq!(count(&b,"customer_payment_entries"),1);
        assert_eq!(list_sync_conflicts(&server).unwrap()[0].payload,bdoc.payload);
        if expected.2>0 {mark_sync_refund_paid(&mut server,&c.global_id,45).unwrap();pull_direct(&server,&mut b,"B",&tb);assert_eq!(ledgers::customer_refund_payable(&b,1).unwrap(),0);}
        create_sale_and_enqueue(&mut b,1,"retail",60,0,0,vec![line(bp,bw,bu,1_000)]).unwrap();
        assert_eq!(ledgers::customer_balance(&b,1).unwrap(),expected.0+100_000);
        pull_direct(&server,&mut b,"B",&tb);assert_eq!(ledgers::customer_balance(&b,1).unwrap(),expected.0+100_000);
    }
}
#[test]
fn item5_direct_stock_overlay_survives_rebuild_and_absent_snapshot_rows() {
    let(mut server,sw,sp,_,ss)=fixture("SERVER");let(mut c,w,p,u,_)=fixture("A");let token=pair(&server,&c,"A");
    purchasing::create_purchase(&mut server,ss,2,"value",0,0,0,vec![buy(sp,sw,5_000,500_000)]).unwrap();
    create_sale_and_enqueue(&mut c,1,"retail",3,0,0,vec![line(p,w,u,1_000)]).unwrap();
    server.execute_batch("CREATE TRIGGER reject_sale BEFORE INSERT ON sales BEGIN SELECT RAISE(ABORT,'Từ chối thử'); END;").unwrap();
    sync_direct(&mut server,&mut c,"A",&token);assert_eq!(purchasing::balance(&c,p,w).unwrap(),(14_000,1_400_000));
    create_sale_and_enqueue(&mut c,1,"retail",4,0,0,vec![line(p,w,u,1_000)]).unwrap();
    recompute_cost_adjustments(&c).unwrap();assert_eq!(purchasing::balance(&c,p,w).unwrap(),(13_000,1_300_000));
    c.execute("UPDATE sync_outbox SET status='failed'",[]).unwrap();
    server.execute("DELETE FROM stock_balances",[]).unwrap();pull_direct(&server,&mut c,"A",&token);
    assert_eq!(purchasing::balance(&c,p,w).unwrap(),(-2_000,-200_000));
    recompute_cost_adjustments(&c).unwrap();assert_eq!(purchasing::balance(&c,p,w).unwrap(),(-2_000,-200_000));
}
#[test]
fn item5_pull_pages_are_bounded_consistent_and_device_scoped() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(mut a,w,p,u,_)=fixture("A");let(mut b,_,_,_,_)=fixture("B");let ta=pair(&server,&a,"A");let tb=pair(&server,&b,"B");
    set_home_warehouse(&a,"OTHER").unwrap();create_sale_and_enqueue(&mut a,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();
    let doc=pending(&a).unwrap()[0].clone();assert!(apply_push(&mut server,&request("A",&ta,vec![doc.clone()]),3).unwrap().acks[0].accepted);
    for i in 0..230 {sales::save_customer(&server,None,&format!("C-{i:03}-{}","x".repeat(600)),"Khách thử","retail").unwrap();}
    let mut req=PullRequest{device_id:"A".into(),token:ta.clone(),user_name:"Local director".into(),user_role:"director".into(),offset:0,snapshot_id:None,ageing_version:None};
    let first=apply_pull(&server,&req,10).unwrap();assert!(first.next_offset.is_some());assert!(first.rows.len()<PULL_MAX_ROWS);assert!(serde_json::to_vec(&first).unwrap().len()<=PULL_MAX_BYTES);
    // A page sequence retains the snapshot even if the underlying database changes.
    sales::save_customer(&server,None,"AFTER-SNAPSHOT","Khách sau","retail").unwrap();
    req.snapshot_id=Some(first.snapshot_id);req.offset=first.next_offset.unwrap();let mut total=first.rows.len();
    loop {let page=apply_pull(&server,&req,11).unwrap();assert!(page.rows.iter().all(|r|r["data"]["code"]!="AFTER-SNAPSHOT"));assert!(serde_json::to_vec(&page).unwrap().len()<=PULL_MAX_BYTES);total+=page.rows.len();if let Some(n)=page.next_offset{req.offset=n}else{break}}
    assert_eq!(total,234); // stock + own confirmation + 231 customers + 1 supplier
    let brows=pull_direct(&server,&mut b,"B",&tb);assert!(!brows.iter().any(|r|r["kind"]=="confirmation"));
    assert_eq!(brows.iter().filter(|r|r["kind"]=="supplier").count(),1);
    let arows=pull_direct(&server,&mut a,"A",&ta);assert!(arows.iter().any(|r|r["kind"]=="confirmation"&&r["data"][0]==doc.global_id));
    req.user_name="Someone else".into();assert!(apply_pull(&server,&req,12).unwrap_err().to_string().contains("ghép nối"));
    req.user_name="Local director".into();revoke_device(&server,"A").unwrap();assert!(apply_pull(&server,&req,12).is_err());
}
#[test]
fn item5_migrates_legacy_outbox_and_rejects_unbound_token() {
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE sync_outbox(global_id TEXT PRIMARY KEY,device_id TEXT NOT NULL,printed_number TEXT NOT NULL UNIQUE,document_type TEXT NOT NULL,payload_json TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN('pending','sent','acked','failed')),attempts INTEGER NOT NULL DEFAULT 0,last_error TEXT,created_at INTEGER NOT NULL,document_time INTEGER NOT NULL,warehouse_confirmation TEXT NOT NULL DEFAULT 'not_required' CHECK(warehouse_confirmation IN('not_required','awaiting','confirmed')));
        CREATE TABLE sync_devices(device_id TEXT PRIMARY KEY,token_hash TEXT NOT NULL,revoked INTEGER NOT NULL DEFAULT 0,created_at INTEGER NOT NULL);
        CREATE TABLE sync_processed(global_id TEXT PRIMARY KEY,device_id TEXT NOT NULL,received_at INTEGER NOT NULL,result_json TEXT NOT NULL);
        INSERT INTO sync_processed VALUES('old','A',1,'{}');").unwrap();
    for status in ["pending","sent","acked","failed"] {db.execute("INSERT INTO sync_outbox VALUES(?1,'A',?1,'expense','{}',?1,7,'Lỗi cũ',1,2,'awaiting')",[status]).unwrap();}
    migrate(&db).unwrap();migrate(&db).unwrap();assert_eq!(count(&db,"sync_outbox"),4);assert_eq!(count(&db,"sync_processed"),1);
    assert_eq!(db.query_row("SELECT SUM(attempts) FROM sync_outbox",[],|r|r.get::<_,i64>(0)).unwrap(),28);
    db.execute("UPDATE sync_outbox SET status='conflict' WHERE global_id='failed'",[]).unwrap();
    let code=create_pairing_code(&db,1).unwrap();let token=pair_device(&db,&code,"A","Bound","director",2).unwrap();db.execute("UPDATE sync_devices SET user_name='',user_role=''",[]).unwrap();
    let req=PullRequest{device_id:"A".into(),token,user_name:"Bound".into(),user_role:"director".into(),offset:0,snapshot_id:None,ageing_version:None};assert!(apply_pull(&db,&req,3).unwrap_err().to_string().contains("ghép nối"));
}
#[test]
fn item5_supplier_conflict_records_excess_receivable() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(mut a,w,p,_,s)=fixture("A");let(mut b,bw,bp,_,bs)=fixture("B");let ta=pair(&server,&a,"A");let tb=pair(&server,&b,"B");
    let purchase=create_purchase_and_enqueue(&mut a,s,2,"value",0,0,0,vec![buy(p,w,1_000,100_000)]).unwrap();let original=pending(&a).unwrap()[0].clone();sync_direct(&mut server,&mut a,"A",&ta);
    let bpur=purchasing::create_purchase(&mut b,bs,2,"value",0,0,0,vec![buy(bp,bw,1_000,100_000)]).unwrap();b.execute("INSERT INTO sync_local_documents VALUES('purchase',?1,?2)",params![bpur,original.global_id]).unwrap();
    create_supplier_payment_and_enqueue(&mut a,purchase,3,60_000).unwrap();create_supplier_payment_and_enqueue(&mut b,bpur,3,60_000).unwrap();sync_direct(&mut server,&mut a,"A",&ta);sync_direct(&mut server,&mut b,"B",&tb);
    let c=list_sync_conflicts(&server).unwrap().remove(0);assert_eq!(c.kind,"supplier_payment");assert_eq!((c.amount,c.owed_at_conflict,c.excess),(60_000,40_000,20_000));
    resolve_sync_conflict(&mut server,&c.global_id,"apply_partial_refund_excess",40).unwrap();assert_eq!(ledgers::supplier_refund_receivable(&server,s).unwrap(),20_000);
    assert_eq!(server.query_row("SELECT SUM(amount) FROM supplier_payments",[],|r|r.get::<_,i64>(0)).unwrap(),100_000);
    mark_sync_refund_paid(&mut server,&c.global_id,41).unwrap();assert_eq!(ledgers::supplier_refund_receivable(&server,s).unwrap(),0);
}

#[test]
fn item5_production_batch_builder_500_documents_and_bad_large_documents() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(mut c,w,p,u,_)=fixture("A");let token=pair(&server,&c,"A");
    for i in 0..500 {create_sale_and_enqueue(&mut c,1,"retail",10+i,0,0,vec![line(p,w,u,1_000)]).unwrap();}
    let mut bad=pending(&c).unwrap()[0].clone();bad.global_id="bad-batch".into();bad.printed_number="BH-A-00000000".into();bad.payload["lines"][0]["product_code"]=json!("missing");enqueue(&c,&bad,false).unwrap();
    let mut huge=bad.clone();huge.global_id="huge-batch".into();huge.printed_number="BH-A-00000001-HUGE".into();huge.payload["padding"]=json!("x".repeat(PUSH_MAX_BYTES));enqueue(&c,&huge,false).unwrap();
    let batches=crate::sync::pending_batches(&c,request("A",&token,vec![])).unwrap();assert!(batches.len()>10);
    for batch in batches {
        assert!(batch.documents.len()<=PUSH_MAX_DOCUMENTS);assert!(serde_json::to_vec(&batch).unwrap().len()<=PUSH_MAX_BYTES);
        for ack in apply_push(&mut server,&batch,999).unwrap().acks {if ack.accepted{acknowledge(&c,&ack.global_id).unwrap();}else{mark_attempt_failed(&c,&ack.global_id,ack.reason.as_deref().unwrap()).unwrap();}}
    }
    assert_eq!(count(&server,"sales"),500);assert_eq!(status(&c,"client").unwrap().pending,2);
    assert_eq!(c.query_row("SELECT status FROM sync_outbox WHERE global_id='huge-batch'",[],|r|r.get::<_,String>(0)).unwrap(),"failed");
    assert!(c.query_row("SELECT last_error FROM sync_outbox WHERE global_id='huge-batch'",[],|r|r.get::<_,String>(0)).unwrap().contains("giới hạn"));
    let again=crate::sync::pending_batches(&c,request("A",&token,vec![])).unwrap();assert_eq!(again.len(),1);assert_eq!(again[0].documents.len(),1);
    assert!(!apply_push(&mut server,&again[0],1000).unwrap().acks[0].accepted);assert_eq!(count(&server,"sales"),500);
}

#[test]
fn item5_deferred_replace_and_server_replacement_rollback() {
    let(mut server,sw,sp,_,_)=fixture("SERVER");let(mut c,w,p,u,_)=fixture("A");let t=pair(&server,&c,"A");
    let old=create_sale_and_enqueue(&mut c,1,"retail",2,0,0,vec![line(p,w,u,1_000)]).unwrap();
    replace_sale_and_enqueue(&mut c,old,1,"retail",3,0,0,vec![line(p,w,u,2_000)]).unwrap();
    let docs=pending(&c).unwrap();let original=docs[0].clone();let replacement=docs[1].clone();
    assert!(apply_push(&mut server,&request("A",&t,vec![replacement.clone()]),4).unwrap().acks[0].accepted);assert_eq!(count(&server,"sales"),0);
    assert!(apply_push(&mut server,&request("A",&t,vec![original]),5).unwrap().acks[0].accepted);assert_eq!(count(&server,"sales"),2);assert_eq!(purchasing::balance(&server,sp,sw).unwrap().0,8_000);assert_eq!(ledgers::customer_balance(&server,1).unwrap(),200_000);
    assert!(apply_push(&mut server,&request("A",&t,vec![replacement.clone()]),6).unwrap().acks[0].already_present);assert_eq!(count(&server,"sales"),2);
    let mut bad=replacement.clone();bad.global_id="bad-replace".into();bad.printed_number="BH-A-BAD-REPLACE".into();bad.payload["original_global_id"]=json!(replacement.global_id);bad.payload["new_document"]["lines"][0]["product_code"]=json!("missing");
    let stock=count(&server,"stock_entries");assert!(!apply_push(&mut server,&request("A",&t,vec![bad]),7).unwrap().acks[0].accepted);assert_eq!(count(&server,"stock_entries"),stock);assert_eq!(ledgers::customer_balance(&server,1).unwrap(),200_000);
    assert_eq!(server.query_row("SELECT status FROM sales ORDER BY id DESC LIMIT 1",[],|r|r.get::<_,String>(0)).unwrap(),"posted");
}
#[test]
fn item5_bound_role_controls_opening_and_actor_switch_fails_before_network() {
    let(mut server,_,_,_,_)=fixture("SERVER");let(mut c,_,_,_,_)=fixture("A");let code=create_pairing_code(&server,1).unwrap();let token=pair_device(&server,&code,"A","Accountant","accountant",2).unwrap();
    let mut req=request("A",&token,vec![]);req.user_name="Accountant".into();req.user_role="accountant".into();
    for kind in ["sale_cancel","purchase_cancel","sale_replace","purchase_replace","transfer_cancel"] {
        let d=QueuedDocument{global_id:format!("denied-{kind}"),printed_number:format!("BH-A-{kind}"),device_id:"A".into(),document_type:kind.into(),payload:json!({"user_role":"director"}),document_time:1};req.documents=vec![d];let r=apply_push(&mut server,&req,3).unwrap();assert!(!r.acks[0].accepted);assert!(r.acks[0].reason.as_ref().unwrap().contains("Vai trò"));
    }
    req.documents[0].document_type="stocktake".into();req.documents[0].payload=json!({"kind":"opening","user_role":"director"});assert!(apply_push(&mut server,&req,3).unwrap().acks[0].reason.as_ref().unwrap().contains("Vai trò"));
    req.documents[0].payload["kind"]=json!("periodic");assert!(!apply_push(&mut server,&req,3).unwrap().acks[0].reason.as_ref().unwrap().contains("Vai trò"));
    store_paired_device(&c,&token,"Accountant","accountant").unwrap();
    let error=sync_now(&mut c,"127.0.0.1:1".parse().unwrap()).unwrap_err();assert!(error.contains("Người dùng hiện tại khác"));
}
