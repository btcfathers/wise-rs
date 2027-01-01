//! P0 regressions use the actual Tauri registry, SQLite files and invented data.
use super::*;
fn write(f:&Fixture,command:&str,id:&str,mut args:Value)->Result<Value,Value>{args["intentId"]=json!(id);f.invoke(command,args)}
fn seed(f:&Fixture){
    f.director();
    f.db(|c|{
        catalog::save_warehouse(c,None,"FAKE-W","Invented warehouse").unwrap();
        catalog::save_warehouse(c,None,"FAKE-R","Invented receiver").unwrap();
        catalog::save_product(c,None,"FAKE-P","Invented product","",None,None,Some(1),"piece").unwrap();
        purchasing::save_supplier(c,None,"FAKE-S","Invented supplier").unwrap();

    });
    let mut p=purchase_args();p["documentTime"]=json!(10);p["lines"][0]["paid_quantity"]=json!(10000);p["lines"][0]["goods_value"]=json!(10000);p["lines"][0]["value_weight"]=json!(10000);write(f,"create_purchase","FAKE-SEED-PURCHASE",p).unwrap();
    let mut a=sale_args();a["documentTime"]=json!(20);write(f,"create_sale","FAKE-SEED-SALE-0001",a).unwrap();
}
// Snapshot every stored row, including vouchers, immutable ledgers, stock caches,
// debt, serial history, audit, sequence and outbox; retries must change none.
fn snapshot(f:&Fixture)->Vec<(String,Vec<String>)>{
    let mut result=Vec::new();f.db(|c|{
        let tables=c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").unwrap().query_map([],|r|r.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        for table in tables {
            let mut stmt=c.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();let cols=stmt.column_count();
            let mut rows=stmt.query_map([],|r|Ok((0..cols).map(|i|format!("{:?}",r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            rows.sort();result.push((table,rows));
        }
    });result
}
fn assert_replay(f:&Fixture,command:&str,args:Value){
    let id=format!("FAKE-P0-INTENT-{command}");
    f.db(|c|c.execute_batch("CREATE TRIGGER fake_p0_rollback BEFORE INSERT ON write_intents BEGIN SELECT RAISE(ABORT,'invented rollback'); END").unwrap());
    let rollback_before=snapshot(f);
    assert!(write(f,command,&id,args.clone()).is_err());assert_eq!(snapshot(f),rollback_before,"{command}: rollback leaked effects");
    f.db(|c|c.execute_batch("DROP TRIGGER fake_p0_rollback").unwrap());
    let before=snapshot(f);
    let first=write(f,command,&id,args.clone()).unwrap();let once=snapshot(f);
    let effects:&[(&str,i64)]=match command {
      "create_sale"=>&[("sales",1),("stock_entries",1),("customer_entries",1),("sync_outbox",1)],
      "create_purchase"=>&[("purchases",1),("stock_entries",1),("supplier_entries",1),("sync_outbox",1)],
      "create_customer_payment"=>&[("customer_payments",1),("customer_payment_entries",1),("sync_outbox",1)],
      "create_supplier_payment"=>&[("supplier_payments",1),("supplier_payment_entries",1),("sync_outbox",1)],
      "create_expense"=>&[("expenses",1),("expense_entries",1),("sync_outbox",1)],
      "create_transfer"=>&[("transfers",1),("stock_entries",2),("sync_outbox",1)],
      "create_return"=>&[("returns",1),("stock_entries",1),("sync_outbox",1)],
      "cancel_sale"=>&[("sales",0),("stock_entries",1),("customer_entries",1),("sync_outbox",1)],
      "cancel_purchase"=>&[("purchases",0),("stock_entries",1),("supplier_entries",1),("sync_outbox",1)],
      "replace_sale"=>&[("sales",1),("stock_entries",2),("customer_entries",2),("sync_outbox",1)],
      "replace_purchase"=>&[("purchases",1),("stock_entries",2),("supplier_entries",2),("sync_outbox",1)],
      "confirm_transfer_receipt"|"cancel_transfer"=>&[("transfers",0),("stock_entries",2),("sync_outbox",1)],
      "cancel_customer_payment"=>&[("customer_payments",0),("customer_payment_entries",1),("sync_outbox",1)],
      "cancel_supplier_payment"=>&[("supplier_payments",0),("supplier_payment_entries",1),("sync_outbox",1)],
      "cancel_expense"=>&[("expenses",0),("expense_entries",1),("sync_outbox",1)],
      "register_warranty_serial"=>&[("warranty_serials",1)],
      "sell_warranty_serial"=>&[("warranty_serials",0)],
      "create_stocktake"=>&[("stocktake_documents",1),("stock_entries",1),("sync_outbox",1)],
      "import_legacy_csv"=>&[("customers",1),("legacy_import_batches",1)],
      "post_loan"=>&[("loan_events",1)],
      _=>&[],
    };
    let count=|snapshot:&Vec<(String,Vec<String>)>,table:&str|snapshot.iter().find(|(t,_)|t==table).map(|(_,r)|r.len() as i64).unwrap_or(0);
    for (table,delta) in effects {assert_eq!(count(&once,table)-count(&before,table),*delta,"{command}: single-write effect on {table}");}
    for _ in 0..3 {assert_eq!(write(f,command,&id,args.clone()).unwrap(),first);assert_eq!(snapshot(f),once,"{command}: duplicate changed stored effects");}
    let mut changed=args.clone();changed["documentTime"]=json!(888);
    // Content conflict tested with a field that belongs to each signature below.
    if let Some(k)=args.as_object().unwrap().keys().find(|k|args[*k].is_number()){
        changed=args.clone();changed[k]=json!(args[k].as_i64().unwrap()+1);
        assert!(write(f,command,&id,changed).unwrap_err().as_str().unwrap().contains("Xung đột"));assert_eq!(snapshot(f),once);
    }
    let receipt=f.invoke("lookup_write_intent",json!({"intentId":id})).unwrap();assert_eq!(receipt["result"],first);assert!(!receipt["voucher_code"].as_str().unwrap().is_empty());
}
fn sale_args()->Value {json!({"customerId":1,"tier":"retail","documentTime":30,"discount":0,"paid":0,"lines":[{"product_id":1,"warehouse_id":1,"unit_id":1,"quantity_milli":1000,"unit_price":2000}]})}
fn purchase_args()->Value {json!({"supplierId":1,"documentTime":30,"basis":"value","freight":0,"discount":0,"paid":0,"lines":[{"product_id":1,"warehouse_id":1,"paid_quantity":1000,"free_quantity":0,"goods_value":1000,"value_weight":1000}]})}
fn expense_args()->Value {json!({"expenseType":"fuel","expenseTime":30,"amount":100,"memo":"Invented expense"})}
fn transfer_args()->Value {json!({"documentTime":30,"freight":10,"lines":[{"product_id":1,"source_warehouse_id":1,"receiving_warehouse_id":2,"quantity_milli":1000}]})}
macro_rules! replay {($name:ident,$cmd:literal,$args:expr)=>{#[test] fn $name(){let f=Fixture::new();seed(&f);assert_replay(&f,$cmd,$args);}};}
replay!(p0_sale,"create_sale",sale_args());
replay!(p0_purchase,"create_purchase",purchase_args());
replay!(p0_customer_receipt,"create_customer_payment",json!({"saleId":1,"paymentTime":30,"amount":100}));
replay!(p0_supplier_payment,"create_supplier_payment",json!({"purchaseId":1,"paymentTime":30,"amount":100}));
replay!(p0_expense,"create_expense",expense_args());
replay!(p0_transfer,"create_transfer",transfer_args());
replay!(p0_return,"create_return",json!({"documentTime":30,"customerId":1,"kind":"surplus","lines":[{"product_id":1,"warehouse_id":1,"quantity_milli":1000,"original_sale_line_id":null,"damaged":false}]}));
replay!(p0_cancel_sale,"cancel_sale",json!({"id":1,"documentTime":30}));
replay!(p0_cancel_purchase,"cancel_purchase",json!({"id":1,"documentTime":30}));
replay!(p0_replace_sale,"replace_sale",{let mut a=sale_args();a["saleId"]=json!(1);a});
replay!(p0_replace_purchase,"replace_purchase",{let mut a=purchase_args();a["purchaseId"]=json!(1);a});
replay!(p0_serial_intake,"register_warranty_serial",json!({"serial":"FAKE-SERIAL","productId":1,"warehouseId":1,"documentTime":30}));
replay!(p0_stocktake,"create_stocktake",json!({"documentId":"FAKE-STOCKTAKE","kind":"periodic","documentTime":30,"reason":"Invented count","lines":[{"product_id":1,"warehouse_id":1,"quantity_milli":8000,"unit_cost":1000}]}));
replay!(p0_loan_draw,"post_loan",json!({"entry":{"contract":"FAKE-L","reference":"FAKE-L1","kind":"draw","bank":"Invented bank","at":30,"due":100,"principal":10000}}));
#[test] fn p0_transfer_receipt_and_cancel(){let f=Fixture::new();seed(&f);let id=write(&f,"create_transfer","FAKE-TRANSFER-SEED",transfer_args()).unwrap();assert_replay(&f,"confirm_transfer_receipt",json!({"id":id,"documentTime":40}));assert_replay(&f,"cancel_transfer",json!({"id":id,"documentTime":50}));}
#[test] fn p0_payment_expense_reversals(){let f=Fixture::new();seed(&f);for (create,cancel,args) in [
    ("create_expense","cancel_expense",expense_args()),
    ("create_customer_payment","cancel_customer_payment",json!({"saleId":1,"paymentTime":30,"amount":100})),
    ("create_supplier_payment","cancel_supplier_payment",json!({"purchaseId":1,"paymentTime":30,"amount":100})),
] {let id=write(&f,create,&format!("FAKE-SEED-{create}"),args).unwrap();let time=if cancel=="cancel_expense"{"expenseTime"}else{"paymentTime"};let mut a=json!({"id":id});a[time]=json!(40);assert_replay(&f,cancel,a);}}
#[test] fn p0_serial_sale(){let f=Fixture::new();seed(&f);write(&f,"register_warranty_serial","FAKE-SERIAL-SEED",json!({"serial":"FAKE-SERIAL","productId":1,"warehouseId":1,"documentTime":10})).unwrap();assert_replay(&f,"sell_warranty_serial",json!({"serial":"FAKE-SERIAL","saleId":1,"customerId":1,"saleTime":20}));}
#[test] fn p0_loan_pay_accrue_reverse(){let f=Fixture::new();seed(&f);write(&f,"post_loan","FAKE-LOAN-SEED-0001",json!({"entry":{"contract":"FAKE-L","reference":"FAKE-D","kind":"draw","bank":"Invented","at":30,"due":100,"principal":10000}})).unwrap();for (reference,kind,at,principal,interest) in [("FAKE-A","accrue",40,0,100),("FAKE-P","pay",50,100,100)]{let a=json!({"entry":{"contract":"FAKE-L","reference":reference,"kind":kind,"at":at,"principal":principal,"interest":interest}});let id=format!("FAKE-LOAN-INTENT-{kind}");let first=write(&f,"post_loan",&id,a.clone()).unwrap();let once=snapshot(&f);assert_eq!(write(&f,"post_loan",&id,a).unwrap(),first);assert_eq!(snapshot(&f),once);}
    assert_replay(&f,"post_loan",json!({"entry":{"contract":"FAKE-L","reference":"FAKE-R","kind":"reverse","at":50,"target":3,"memo":"Invented correction"}}));
}
#[test] fn p0_two_identical_intentional_expenses(){let f=Fixture::new();seed(&f);let a=write(&f,"create_expense","FAKE-INTENTIONAL-A",expense_args()).unwrap();let b=write(&f,"create_expense","FAKE-INTENTIONAL-B",expense_args()).unwrap();assert_ne!(a,b);f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),2);assert_eq!(c.query_row::<i64,_,_>("SELECT SUM(amount) FROM expense_entries",[],|r|r.get(0)).unwrap(),200);});}
#[test] fn p0_csv_lost_ack_reimport_first_result(){let f=Fixture::new();seed(&f);let a=json!({"kind":"customers","csv":"code,name,kind\nFAKE-CSV,Invented,retail","dryRun":false,"now":30});assert_replay(&f,"import_legacy_csv",a.clone());let second=write(&f,"import_legacy_csv","FAKE-CSV-NEW-INTENT",a).unwrap();assert_eq!(second["imported_rows"],0);assert_eq!(second["already_imported"],true);}
#[test] fn p0_lost_ack_restart_and_rollback_retry(){
    let f=Fixture::new();seed(&f);let id="FAKE-LOST-ACK-EXPENSE";let first=write(&f,"create_expense",id,expense_args()).unwrap();let once=snapshot(&f);
    // Close and reopen the SQLite handle behind the registered command state.
    {let state=f.app.state::<Database>();let mut c=state.0.lock().unwrap();*c=open_database(f.dir.0.join("fixture.sqlite3")).unwrap();}
    assert_eq!(write(&f,"create_expense",id,expense_args()).unwrap(),first);assert_eq!(snapshot(&f),once);
    // A late receipt insert failure must roll back voucher, ledger, audit, outbox,
    // mappings and sequence despite every nested business scope having committed.
    f.db(|c|c.execute_batch("CREATE TRIGGER fake_receipt_failure BEFORE INSERT ON write_intents BEGIN SELECT RAISE(ABORT,'invented failure'); END;").unwrap());
    let before=snapshot(&f);assert!(write(&f,"create_expense","FAKE-ROLLBACK-RETRY",expense_args()).is_err());assert_eq!(snapshot(&f),before);
    f.db(|c|c.execute_batch("DROP TRIGGER fake_receipt_failure").unwrap());
    assert_replay(&f,"create_expense",expense_args());
}
#[test] fn p0_accountant_request_and_director_approval(){let f=Fixture::new();seed(&f);f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();let a=json!({"id":1,"documentTime":40});let first=write(&f,"cancel_sale","FAKE-ACCOUNTANT-REQUEST",a.clone()).unwrap_err();let once=snapshot(&f);assert_eq!(write(&f,"cancel_sale","FAKE-ACCOUNTANT-REQUEST",a).unwrap_err(),first);assert_eq!(snapshot(&f),once);f.director();assert_replay(&f,"approve_cancellation",json!({"requestId":1,"approve":true,"decisionTime":50}));}
#[test] fn p0_refund_resolution_and_cash_confirmation(){let f=Fixture::new();seed(&f);f.db(|c|{
    let original:String=c.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='purchase' AND local_id=1",[],|r|r.get(0)).unwrap();
    c.execute("INSERT INTO sync_conflicts(global_id,kind,device_id,user_name,original_global_id,party_code,amount,owed_at_conflict,excess,payload_json,printed_number) VALUES('FAKE-PAY','supplier_payment','FAKE-DEVICE','Invented',?1,'FAKE-S',20000,10000,10000,'{}','BH-FAKE-PAY')",[original]).unwrap();
});assert_replay(&f,"resolve_sync_conflict",json!({"globalId":"FAKE-PAY","resolution":"refund_full","documentTime":40}));assert_replay(&f,"mark_sync_refund_paid",json!({"globalId":"FAKE-PAY","documentTime":50}));f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM sync_refunds WHERE status='paid'",[],|r|r.get(0)).unwrap(),1);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM supplier_payments",[],|r|r.get(0)).unwrap(),0);});}
#[test] fn p0_opening_payments_and_cancellations(){let f=Fixture::new();seed(&f);for party in ["customer","supplier"]{
    let csv="source_id,code,amount,debt_date\nFAKE-OPENING,FAKE-S,1000,2027-01-01".replace("FAKE-S",if party=="customer"{"0"}else{"FAKE-S"});
    write(&f,"import_legacy_csv",&format!("FAKE-OPENING-IMPORT-{party}"),json!({"kind":format!("{party}_debts"),"csv":csv,"dryRun":false,"now":30})).unwrap();
    let cmd=format!("create_{party}_opening_payment");assert_replay(&f,&cmd,json!({"openingEntryId":1,"paymentTime":1798761600i64,"amount":100}));
    assert_replay(&f,&format!("cancel_{party}_opening_payment"),json!({"paymentId":1}));
}}
#[test] fn p0_concurrent_sqlite_connections_share_one_commit(){
    let f=Fixture::new();seed(&f);let path=f.dir.0.join("fixture.sqlite3");let barrier=std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles=(0..2).map(|_|{let path=path.clone();let barrier=barrier.clone();std::thread::spawn(move||{
        let db=open_database(path).unwrap();barrier.wait();crate::write_intent::execute(&db,"FAKE-CONCURRENT-INTENT",&crate::write_intent::current_scope(&db).unwrap(),"create_expense",&expense_args(),|c|sync::create_expense_and_enqueue(c,ledgers::ExpenseInput{expense_type:"fuel".into(),expense_time:30,amount:100,memo:"Invented".into()})).unwrap()
    })}).collect::<Vec<_>>();let mut results=handles.into_iter().map(|h|h.join().unwrap());assert_eq!(results.next(),results.next());
    f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),1);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expense_entries",[],|r|r.get(0)).unwrap(),1);});
}
#[test] fn p0_multi_machine_offline_replay_uses_original_global_ids(){
    let server=Fixture::new();let a=Fixture::new();let b=Fixture::new();for f in [&server,&a,&b]{seed(f);}
    // Separate devices intentionally create identical business contents.
    for client in [&a,&b]{assert_replay(client,"create_expense",expense_args());assert_replay(client,"create_customer_payment",json!({"saleId":1,"paymentTime":30,"amount":100}));assert_replay(client,"create_supplier_payment",json!({"purchaseId":1,"paymentTime":30,"amount":100}));assert_replay(client,"create_transfer",transfer_args());}
    for client in [&a,&b]{let mut documents=Vec::new();client.db(|c|documents=sync::pending(c).unwrap());let device=documents[0].device_id.clone();let mut token=String::new();server.db(|c|{let code=sync::create_pairing_code(c,100).unwrap();token=sync::pair_device(c,&code,&device,"Giám đốc giả","director",101).unwrap();});
        let request=sync::PushRequest{protocol_version:sync::PROTOCOL_VERSION,device_id:device,token,user_name:"Giám đốc giả".into(),user_role:"director".into(),documents};
        server.db(|c|{let ack=sync::apply_push(c,&request,102).unwrap();assert!(ack.acks.iter().all(|a|a.accepted),"{ack:?}");});let once=snapshot(&server);
        // The sender lost the first ACK; replay the same persisted envelopes.
        server.db(|c|{let ack=sync::apply_push(c,&request,103).unwrap();assert!(ack.acks.iter().all(|a|a.accepted&&a.already_present));});assert_eq!(snapshot(&server),once);
        let mut changed=request.clone();changed.documents.retain(|d|d.document_type=="expense");changed.documents[0].payload["amount"]=json!(999);
        server.db(|c|{assert!(!sync::apply_push(c,&changed,104).unwrap().acks[0].accepted);});assert_eq!(snapshot(&server),once);
    }
    server.db(|c|{for (table,count) in [("expenses",2),("expense_entries",2),("customer_payments",2),("supplier_payments",2),("transfers",2),("sales",3),("purchases",3)]{assert_eq!(c.query_row::<i64,_,_>(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap(),count,"{table}");}});
}

#[path="v12_holds_tests.rs"]
mod v12_holds_tests;

#[path="b002_recovery_tests.rs"]
mod b002_recovery_tests;
