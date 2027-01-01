use super::*;

#[test]
fn hold1_preview_is_read_only_even_on_preview_errors() {
    let f=Fixture::new();seed(&f);f.configure();
    let before=snapshot(&f);
    let mut changes=0;f.db(|c|changes=c.total_changes());
    for (kind,csv) in [("customers","code,name,kind\nFAKE-PREVIEW,FAKE-PREVIEW-PRIVATE,retail"),("customers","code,name,kind\n,FAKE-PREVIEW-REJECTED,retail"),("customer_debts","source_id,code,amount,debt_date\nFAKE-PREVIEW-DEBT,0,100,2027-01-01"),("customers","wrong\nFAKE-PREVIEW-ERROR")]{
        let result=write(&f,"import_legacy_csv","FAKE-PREVIEW-INTENT",json!({"kind":kind,"csv":csv,"dryRun":true,"now":30}));
        if !csv.starts_with("wrong"){assert!(result.is_ok(),"valid preview must run");}
        assert_eq!(snapshot(&f),before,"preview persisted data");
        f.db(|c|{assert_eq!(c.total_changes(),changes);assert!(!c.query_row::<bool,_,_>("PRAGMA query_only",[],|r|r.get(0)).unwrap());});
    }
    let backup=f.invoke("backup_now",json!({})).unwrap();
    // Read the backup copy, not the live database file: Windows denies
    // reading a database file that is still open. The backup is taken from
    // the same database, so persisted preview content would appear here too.
    let bytes=fs::read(PathBuf::from(backup["path"].as_str().unwrap())).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("FAKE-PREVIEW"));
}
#[test]
fn hold1_actual_receipt_retains_digest_only() {
    let f=Fixture::new();seed(&f);
    write(&f,"import_legacy_csv","FAKE-DIGEST-INTENT",json!({"kind":"customers","csv":"code,name,kind\nFAKE-DIGEST,FAKE-PRIVATE-CONTENT,retail","dryRun":false,"now":30})).unwrap();
    f.db(|c|{let stored:String=c.query_row("SELECT content_json FROM write_intents WHERE command='import_legacy_csv'",[],|r|r.get(0)).unwrap();assert!(!stored.contains("FAKE-PRIVATE-CONTENT"));assert!(stored.contains("sha256"));});
}
#[test]
fn hold2_actor_scope_denies_receipt_and_missing_intent_replay() {
    let f=Fixture::new();seed(&f);
    write(&f,"create_expense","FAKE-SCOPED-EXPENSE",expense_args()).unwrap();
    // An intent prepared but not delivered must retain its original principal too.
    f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
    let before=snapshot(&f);
    assert!(f.invoke("lookup_write_intent",json!({"intentId":"FAKE-SCOPED-EXPENSE"})).is_err());
    // Supplying the new actor's valid scope must not reveal an old actor's receipt.
    let current=scope_of(&f);
    assert!(f.invoke("lookup_write_intent",json!({"intentId":"FAKE-SCOPED-EXPENSE","intentScope":current})).is_err());
    assert!(write(&f,"create_expense","FAKE-SCOPED-EXPENSE",expense_args()).is_err());assert_eq!(snapshot(&f),before);
}
#[test]
fn hold3_pending_receipt_has_typed_request_identity() {
    let f=Fixture::new();seed(&f);f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
    let a=json!({"id":1,"documentTime":40});
    assert!(write(&f,"cancel_sale","FAKE-PENDING-REQUEST",a.clone()).is_err());
    let once=snapshot(&f);
    let r=f.invoke("lookup_write_intent",json!({"intentId":"FAKE-PENDING-REQUEST"})).unwrap();
    assert_eq!(r["outcome"],"pending_approval");assert_eq!(r["request_id"],1);
    assert!(write(&f,"cancel_sale","FAKE-PENDING-REQUEST",a).is_err());assert_eq!(snapshot(&f),once);
}

#[test]
fn hold1_partial_debt_retry_posts_only_failed_source_ids() {
    let f=Fixture::new();seed(&f);
    let csv="source_id,code,amount,debt_date\nFAKE-SOURCE-A,0,100,2027-01-01\nFAKE-SOURCE-B,FAKE-LATER,200,2027-01-01";
    let args=json!({"kind":"customer_debts","csv":csv,"dryRun":false,"now":30});
    let first=write(&f,"import_legacy_csv","FAKE-PARTIAL-FIRST",args.clone()).unwrap();assert_eq!(first["imported_rows"],1);assert_eq!(first["errors"].as_array().unwrap().len(),1);
    f.db(|c|{sales::save_customer(c,None,"FAKE-LATER","Invented later customer","retail").unwrap();});
    assert_eq!(write(&f,"import_legacy_csv","FAKE-PARTIAL-FIRST",args.clone()).unwrap(),first);
    let retry=write(&f,"import_legacy_csv","FAKE-PARTIAL-RETRY",args).unwrap();assert_eq!(retry["imported_rows"],1);assert_eq!(retry["skipped_rows"],1);
    f.db(|c|assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM customer_opening_entries",[],|r|r.get(0)).unwrap(),2));
}
fn scope_of(f:&Fixture)->String {let mut scope=String::new();f.db(|c|scope=write_intent::current_scope(c).unwrap());scope}
#[test]
fn hold2_unreceived_intent_login_role_machine_and_dataset_binding() {
    let f=Fixture::new();seed(&f);let original=scope_of(&f);
    assert_eq!(f.invoke("auth_status",json!({})).unwrap()["write_scope"],original);
    // No receipt exists: a stale packet must still fail before any posting.
    f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
    let attempt=|scope:&str|{let before=snapshot(&f);let mut args=expense_args();args["intentId"]=json!("FAKE-NOT-RECEIVED");args["intentScope"]=json!(scope);assert!(f.invoke("create_expense",args).unwrap_err().as_str().unwrap().contains("hồ sơ"));assert_eq!(snapshot(&f),before);};
    attempt(&original);f.director();attempt(&original); // same director, new login
    let session=scope_of(&f);
    f.db(|c|{c.execute("UPDATE local_session SET authenticated_user_id=NULL",[]).unwrap();});
    assert!(write(&f,"create_expense","FAKE-LOGGED-OUT",expense_args()).is_err());
    f.director();attempt(&session);
    let current=scope_of(&f);f.db(|c|{c.execute("UPDATE write_context SET device='FAKE-OTHER-DEVICE'",[]).unwrap();});attempt(&current);
    let current=scope_of(&f);f.db(|c|{c.execute("UPDATE write_context SET dataset='FAKE-OTHER-DATASET'",[]).unwrap();});attempt(&current);
    write(&f,"create_expense","FAKE-CORRECT-SCOPE",expense_args()).unwrap();let once=snapshot(&f);write(&f,"create_expense","FAKE-CORRECT-SCOPE",expense_args()).unwrap();assert_eq!(snapshot(&f),once);
}
#[test]
fn hold2_restore_preserves_receipts_and_invalidates_pending_scope() {
    let f=Fixture::new();seed(&f);f.configure();let before=f.invoke("backup_now",json!({})).unwrap();
    write(&f,"create_expense","FAKE-PRE-RESTORE-INTENT",expense_args()).unwrap();
    let old=scope_of(&f);f.invoke("restore_backup",json!({"backupPath":before["path"]})).unwrap();f.director();
    assert_ne!(scope_of(&f),old);
    let once=snapshot(&f);assert!(write(&f,"create_expense","FAKE-PRE-RESTORE-INTENT",expense_args()).is_err());assert_eq!(snapshot(&f),once);
    f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),1);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intents WHERE command='create_expense'",[],|r|r.get(0)).unwrap(),1);});
}
#[test]
fn hold2_restore_conflicting_receipt_rejects_atomically() {
    let f=Fixture::new();seed(&f);f.configure();
    let mut fork=Connection::open_in_memory().unwrap();f.db(|c|rusqlite::backup::Backup::new(c,&mut fork).unwrap().run_to_completion(128,std::time::Duration::from_millis(1),None).unwrap());
    let scope=write_intent::current_scope(&fork).unwrap();
    write_intent::execute(&fork,"FAKE-CONFLICT-RECEIPT",&scope,"create_expense",&json!({"amount":200}),|c|sync::create_expense_and_enqueue(c,ledgers::ExpenseInput{expense_type:"fuel".into(),expense_time:30,amount:200,memo:"Invented conflict".into()})).unwrap();
    let archive=backup::backup_now(&fork,100).unwrap();
    write(&f,"create_expense","FAKE-CONFLICT-RECEIPT",expense_args()).unwrap();let before=snapshot(&f);
    assert!(f.invoke("restore_backup",json!({"backupPath":archive.path})).is_err());assert_eq!(snapshot(&f),before);
}
#[test]
fn hold3_sale_purchase_cancel_replace_lost_ack_restart_and_decisions() {
    for (command,mut args,stock_delta) in [("cancel_sale",json!({"id":1,"documentTime":40}),1),("cancel_purchase",json!({"id":1,"documentTime":40}),1),("replace_sale",sale_args(),2),("replace_purchase",purchase_args(),2)] {
        let f=Fixture::new();seed(&f);if command=="replace_sale"{args["saleId"]=json!(1);}if command=="replace_purchase"{args["purchaseId"]=json!(1);}
        f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
        let before=snapshot(&f);let id=format!("FAKE-PENDING-{command}");let error=write(&f,command,&id,args.clone()).unwrap_err();
        let detail:Value=serde_json::from_str(error.as_str().unwrap()).unwrap();assert_eq!(detail["outcome"],"pending_approval");assert_eq!(detail["request_id"],1);
        let once=snapshot(&f);
        for table in ["stock_entries","customer_entries","supplier_entries","sync_outbox","sales","purchases","stock_balances"] {assert_eq!(once.iter().find(|(t,_)|t==table),before.iter().find(|(t,_)|t==table),"{command}: pending changed {table}");}
        {let state=f.app.state::<Database>();*state.0.lock().unwrap()=open_database(f.dir.0.join("fixture.sqlite3")).unwrap();}
        assert_eq!(write(&f,command,&id,args.clone()).unwrap_err(),error);assert_eq!(snapshot(&f),once);
        let receipt=f.invoke("lookup_write_intent",json!({"intentId":id})).unwrap();assert_eq!(receipt["request_id"],1);assert_eq!(receipt["outcome"],"pending_approval");
        // Another deliberate intent is a true rejection, not a second request.
        let rejected=write(&f,command,"FAKE-DELIBERATE-DUPLICATE",args.clone()).unwrap_err();let rejected:Value=serde_json::from_str(rejected.as_str().unwrap()).unwrap();assert_eq!(rejected["outcome"],"rejected");assert_eq!(snapshot(&f),once);
        f.director();let before_approval=snapshot(&f);
        assert_replay(&f,"approve_cancellation",json!({"requestId":1,"approve":true,"decisionTime":50}));
        let after=snapshot(&f);let count=|s:&Vec<(String,Vec<String>)>,table:&str|s.iter().find(|(t,_)|t==table).unwrap().1.len();
        assert_eq!(count(&after,"stock_entries")-count(&before_approval,"stock_entries"),stock_delta);assert_eq!(count(&after,"sync_outbox")-count(&before_approval,"sync_outbox"),1);
        // A missing original is rejected with no request, posting or receipt.
        f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();let before=snapshot(&f);
        args[if command.starts_with("replace_sale"){"saleId"}else if command.starts_with("replace_purchase"){"purchaseId"}else{"id"}]=json!(999);
        assert!(write(&f,command,"FAKE-TRUE-REJECTION",args).is_err());assert_eq!(snapshot(&f),before);
    }
}
#[test]
fn hold3_director_rejection_keeps_original_and_never_reposts_request() {
    for command in ["cancel_sale","cancel_purchase","replace_sale","replace_purchase"] {
        let f=Fixture::new();seed(&f);
        let mut args=match command {"replace_sale"=>{let mut a=sale_args();a["saleId"]=json!(1);a},"replace_purchase"=>{let mut a=purchase_args();a["purchaseId"]=json!(1);a},_=>json!({"id":1,"documentTime":40})};
        f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
        let id=format!("FAKE-REJECTED-{command}");write(&f,command,&id,args.clone()).unwrap_err();
        f.director();let before=snapshot(&f);
        assert_replay(&f,"approve_cancellation",json!({"requestId":1,"approve":false,"decisionTime":50}));
        let after=snapshot(&f);
        for table in ["stock_entries","customer_entries","supplier_entries","sync_outbox","sales","purchases"]{assert_eq!(after.iter().find(|(t,_)|t==table),before.iter().find(|(t,_)|t==table));}
        f.db(|c|assert_eq!(c.query_row::<String,_,_>("SELECT status FROM cancellation_requests WHERE id=1",[],|r|r.get(0)).unwrap(),"rejected"));
        // A stale same-ID packet in a new session is held; it cannot create a new request.
        f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
        let once=snapshot(&f);assert!(write(&f,command,&id,args.clone()).is_err());assert_eq!(snapshot(&f),once);
        // Only a deliberate new action can request review again after rejection.
        args["documentTime"]=json!(60);write(&f,command,"FAKE-NEW-REVIEW-REQUEST",args).unwrap_err();
        f.db(|c|assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM cancellation_requests",[],|r|r.get(0)).unwrap(),2));
    }
}
#[test]
fn b002_import_preview_and_deliberate_same_source_retry_use_actual_ipc() {
    let f=Fixture::new();seed(&f);
    f.db(|c|{sales::save_customer(c,None,"0007","Invented CSV customer","retail").unwrap();});
    let csv="source_id,code,amount,debt_date\n00001,0007,100,2027-01-01";
    let preview=json!({"kind":"customer_debts","csv":csv,"dryRun":true,"now":30});
    let before=snapshot(&f);let mut changes=0;f.db(|c|changes=c.total_changes());
    let report=f.invoke("import_legacy_csv",preview.clone()).unwrap();assert_eq!(report["accepted_rows"],1);assert_eq!(report["imported_rows"],0);assert_eq!(snapshot(&f),before);f.db(|c|assert_eq!(c.total_changes(),changes));
    let mut actual=preview.clone();actual["dryRun"]=json!(false);
    assert_eq!(write(&f,"import_legacy_csv","FAKE-B002-IMPORT-FIRST",actual.clone()).unwrap()["imported_rows"],1);
    // New deliberate intent, same opaque source; no additional opening or debt.
    actual["now"]=json!(40);
    let retry=write(&f,"import_legacy_csv","FAKE-B002-IMPORT-RETRY",actual).unwrap();assert_eq!(retry["imported_rows"],0);assert_eq!(retry["skipped_rows"],1);
    f.db(|c|{let rows=c.query_row("SELECT COUNT(*),SUM(amount),MIN(source_id) FROM customer_opening_entries WHERE source_id='00001'",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?))).unwrap();assert_eq!(rows,(1,100,"00001".into()));});
    let before=snapshot(&f);f.db(|c|changes=c.total_changes());
    let conflict=f.invoke("import_legacy_csv",json!({"kind":"customer_debts","csv":csv.replace(",100,",",200,"),"dryRun":true,"now":50})).unwrap();assert_eq!(conflict["errors"].as_array().unwrap().len(),1);assert_eq!(snapshot(&f),before);f.db(|c|assert_eq!(c.total_changes(),changes));
}
