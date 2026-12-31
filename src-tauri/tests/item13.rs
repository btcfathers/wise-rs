//! Invented offline invoices; no external business data or services.
use rusqlite::Connection;
use serde_json::{json,Value};
use wise_lib::{catalog,governance,ledgers,purchasing,sales,stocktake,sync,transfers};
fn fixture(device:&str)->(Connection,i64,i64,i64){
    let mut d=Connection::open_in_memory().unwrap();wise_lib::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
    for m in [governance::migrate,catalog::migrate,purchasing::migrate,sales::migrate,sync::migrate,transfers::migrate,ledgers::migrate,stocktake::migrate]{m(&d).unwrap();}
    d.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'",[device]).unwrap();
    let w=catalog::save_warehouse(&d,None,"FAKE-W","Kho giả").unwrap();
    let p=catalog::save_product(&d,None,"FAKE-P","Dây giả","",Some("FAKE-BARCODE"),None,Some(w),"mét").unwrap();
    let u=catalog::add_unit(&d,p,"cuộn",100,1,false).unwrap();
    let s=purchasing::save_supplier(&d,None,"FAKE-S","NCC giả").unwrap();
    purchasing::create_purchase(&mut d,s,1,"value",0,0,0,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:200000,free_quantity:0,goods_value:200000,value_weight:200000}]).unwrap();
    (d,w,p,u)
}
fn sell(d:&mut Connection,w:i64,p:i64,u:i64)->i64{sync::create_sale_and_enqueue(d,1,"retail",2,0,50000,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1000,unit_price:1500}]).unwrap()}
fn read(d:&Connection,id:i64)->Value{serde_json::to_value(sales::list_sales(d).unwrap().into_iter().find(|s|s.id==id).unwrap()).unwrap()}
#[test]fn item13_offline_number_is_stable_and_unique(){let(mut a,w,p,u)=fixture("FAKE-A");let(mut b,wb,pb,ub)=fixture("FAKE-B");let ai=sell(&mut a,w,p,u);let bi=sell(&mut b,wb,pb,ub);let before=a.total_changes();let av=read(&a,ai);let bv=read(&b,bi);assert_eq!(av["printed_number"],"BH-FAKE-A-00000001");assert_eq!(bv["printed_number"],"BH-FAKE-B-00000001");assert_ne!(av["printed_number"],bv["printed_number"]);assert_eq!(a.total_changes(),before);}
#[test]fn item13_original_and_current_payment_amounts(){let(mut d,w,p,u)=fixture("FAKE-A");let id=sell(&mut d,w,p,u);sync::create_customer_payment_and_enqueue(&mut d,id,3,60000).unwrap();let s=read(&d,id);assert_eq!(s["paid"],50000);assert_eq!(s["original_receivable"],100000);assert_eq!(s["payment_net"],60000);assert_eq!(s["receivable"],40000);}
#[test]fn item13_price_unit_and_names_are_snapshots(){let(mut d,w,p,u)=fixture("FAKE-A");let id=sell(&mut d,w,p,u);catalog::save_product(&d,Some(p),"FAKE-P","Tên mới","",None,None,Some(w),"mét").unwrap();let s=read(&d,id);assert_eq!(s["lines"][0]["unit_name"],"cuộn");assert_eq!(s["lines"][0]["price_unit_name"],"mét");assert_eq!(s["lines"][0]["product_name"],"Dây giả");}
#[test]fn item13_two_offline_sales_sync_and_read_without_new_documents(){
    let(mut server,_,_,_)=fixture("FAKE-SERVER");let(mut a,w,p,u)=fixture("FAKE-A");let(mut b,wb,pb,ub)=fixture("FAKE-B");sell(&mut a,w,p,u);sell(&mut b,wb,pb,ub);
    let mut numbers=Vec::new();
    for client in [&a,&b]{let docs=sync::pending(client).unwrap();numbers.push(docs[0].printed_number.clone());let device=docs[0].device_id.clone();let code=sync::create_pairing_code(&server,100).unwrap();let token=sync::pair_device(&server,&code,&device,"Local director","director",101).unwrap();let req=sync::PushRequest{protocol_version:sync::PROTOCOL_VERSION,device_id:device,token,user_name:"Local director".into(),user_role:"director".into(),documents:docs};let ack=sync::apply_push(&mut server,&req,102).unwrap();assert!(ack.acks.iter().all(|a|a.accepted));let again=sync::apply_push(&mut server,&req,103).unwrap();assert!(again.acks.iter().all(|a|a.already_present));}
    let posted=sales::list_sales(&server).unwrap();
    let original=posted.iter().find(|s|s.printed_number.as_ref()==Some(&numbers[0])).unwrap().id;
    sync::create_customer_payment_and_enqueue(&mut server,original,3,60000).unwrap();
    let cancelled=posted.iter().find(|s|s.printed_number.as_ref()==Some(&numbers[1])).unwrap().id;
    sync::cancel_sale_and_enqueue(&mut server,cancelled,4).unwrap();
    let changes=server.total_changes();let state:Vec<(String,String)>=server.prepare("SELECT key,value FROM sync_state ORDER BY key").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<Result<_,_>>().unwrap();
    for _ in 0..4{let rows=serde_json::to_value(sales::list_sales(&server).unwrap()).unwrap();for number in &numbers{let found=rows.as_array().unwrap().iter().find(|s|s["printed_number"]==json!(number));assert!(found.is_some(),"server lookup must preserve printed identity");}}
    // Feed the real two-till server result into the actual UI handlers.
    use std::{io::Write,process::{Command,Stdio}};
    let mut node=Command::new("node").arg("../ui/invoice-flow.cjs").current_dir(env!("CARGO_MANIFEST_DIR")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    node.stdin.take().unwrap().write_all(&serde_json::to_vec(&sales::list_sales(&server).unwrap()).unwrap()).unwrap();
    let output=node.wait_with_output().unwrap();
    assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
    assert_eq!(server.total_changes(),changes);let after:Vec<(String,String)>=server.prepare("SELECT key,value FROM sync_state ORDER BY key").unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<Result<_,_>>().unwrap();assert_eq!(state,after);
}
#[test]fn item13_negative_stock_keeps_last_average_value(){let(mut d,w,p,u)=fixture("FAKE-A");for _ in 0..3{sell(&mut d,w,p,u);}let rows=serde_json::to_value(sync::negative_stock(&d).unwrap()).unwrap();assert_eq!(rows[0]["quantity_milli"],-100000);assert_eq!(rows[0]["value"],-100000);}

#[test]fn item13_cancel_and_replace_keep_snapshot_and_number_history(){
    let(mut d,w,p,u)=fixture("FAKE-A");let old=sell(&mut d,w,p,u);let original=read(&d,old);
    assert!(sync::replace_sale_and_enqueue(&mut d,old,1,"retail",3,0,0,vec![]).is_err());
    assert_eq!(read(&d,old)["status"],"posted");
    let new=sync::replace_sale_and_enqueue(&mut d,old,1,"retail",3,0,0,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1000,unit_price:1500}]).unwrap();
    assert_eq!(read(&d,old)["status"],"cancelled");assert_eq!(read(&d,old)["printed_number"],original["printed_number"]);
    assert_ne!(read(&d,new)["printed_number"],original["printed_number"]);
    assert!(d.execute("UPDATE invoice_snapshots SET printed_number='BH-FAKE-REWRITE'",[]).is_err());
    assert!(d.execute("DELETE FROM invoice_snapshots",[]).is_err());
}
#[test]fn item13_period_status_reads_the_guard_source_without_writing(){
    let(d,_,_,_)=fixture("FAKE-A");governance::close_period(&d,"FAKE-LOCK",10,20).unwrap();
    let n=d.total_changes();let status=governance::period_status(&d).unwrap();assert_eq!(status["periods"][0]["status"],"closed");assert_eq!(d.total_changes(),n);
    d.execute("INSERT INTO sync_state(key,value) VALUES('device_token','invented-token')",[]).unwrap();
    let n=d.total_changes();let cached=governance::period_status(&d).unwrap();assert_eq!(cached["source"],"server_cache");assert!(cached["periods"].as_array().unwrap().is_empty());assert_eq!(d.total_changes(),n);
}
#[test]fn item13_old_local_outbox_is_read_only_and_missing_server_identity_is_explicit(){
    let(mut d,w,p,u)=fixture("FAKE-A");
    let id=sales::create_sale(&mut d,1,"retail",2,0,50000,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1000,unit_price:1500}]).unwrap();
    // Model a pre-snapshot local document without changing any existing row.
    let payload=json!({"customer_name":"Khách gốc giả","lines":[{"product_name":"Dây gốc giả","product_code":"FAKE-P","warehouse_name":"Kho gốc giả"}]});
    d.execute("INSERT INTO sync_outbox(global_id,device_id,printed_number,document_type,payload_json,created_at,document_time) VALUES('FAKE-OLD','FAKE-A','BH-FAKE-A-00000099','sale',?1,2,2)",[payload.to_string()]).unwrap();
    d.execute("INSERT INTO sync_local_documents VALUES('sale',?1,'FAKE-OLD')",[id]).unwrap();
    let before=d.total_changes();let s=read(&d,id);assert_eq!(s["printed_number"],"BH-FAKE-A-00000099");assert_eq!(s["customer_name"],"Khách gốc giả");assert_eq!(s["lines"][0]["product_name"],"Dây gốc giả");assert_eq!(d.total_changes(),before);
    let missing=sales::create_sale(&mut d,1,"retail",3,0,0,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1000,unit_price:1500}]).unwrap();let before=d.total_changes();assert!(read(&d,missing)["printed_number"].is_null());assert_eq!(d.total_changes(),before);
}
