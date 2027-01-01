use super::*;
fn hold(f:&Fixture,id:&str,scope:&str,command:&str)->Value {
    f.invoke("quarantine_write_intent",json!({"intentId":id,"originalScope":scope,"command":command})).unwrap()
}
fn inspect(f:&Fixture,id:&str)->Result<Value,Value>{f.invoke("inspect_held_write_intent",json!({"intentId":id}))}
#[test]
fn b002_lost_ack_after_commit_owner_read_only_and_director_review() {
    let f=Fixture::new();seed(&f);
    f.invoke("set_current_user",json!({"name":"Invented owner","role":"accountant","machineId":"FAKE"})).unwrap();
    let old=f.invoke("auth_status",json!({})).unwrap()["write_scope"].as_str().unwrap().to_string();
    write(&f,"create_expense","FAKE-B002-COMMITTED",expense_args()).unwrap();
    let evidence=snapshot(&f); // Simulate lost ACK, then restart and re-login.
    {let state=f.app.state::<Database>();*state.0.lock().unwrap()=open_database(f.dir.0.join("fixture.sqlite3")).unwrap();}
    f.invoke("set_current_user",json!({"name":"Invented owner","role":"accountant","machineId":"FAKE"})).unwrap();
    assert!(f.invoke("lookup_write_intent",json!({"intentId":"FAKE-B002-COMMITTED","intentScope":old})).is_err());
    hold(&f,"FAKE-B002-COMMITTED",&old,"create_expense");
    let before=snapshot(&f);let status=inspect(&f,"FAKE-B002-COMMITTED").unwrap();assert_eq!(snapshot(&f),before,"inspection must be strictly read only");
    assert_eq!(status["outcome"],"posted");assert!(status.get("result").is_none());assert!(status.get("error").is_none());assert!(status.get("content_json").is_none());
    assert!(write(&f,"create_expense","FAKE-B002-DUPLICATE",expense_args()).is_err());
    let mut other=expense_args();other["amount"]=json!(200);write(&f,"create_expense","FAKE-B002-DIFFERENT",other).unwrap();
    write(&f,"save_warehouse","FAKE-B002-OTHER-WORK",json!({"code":"FAKE-B002","name":"Invented"})).unwrap();
    f.invoke("set_current_user",json!({"name":"Invented outsider","role":"accountant","machineId":"FAKE"})).unwrap();
    assert!(inspect(&f,"FAKE-B002-COMMITTED").is_err());
    assert!(f.invoke("review_held_write_intent",json!({"intentId":"FAKE-B002-COMMITTED","note":"Invented review"})).is_err());
    f.director();assert_eq!(inspect(&f,"FAKE-B002-COMMITTED").unwrap()["outcome"],"posted");
    f.invoke("review_held_write_intent",json!({"intentId":"FAKE-B002-COMMITTED","note":"Invented confirmed original receipt"})).unwrap();
    assert_eq!(inspect(&f,"FAKE-B002-COMMITTED").unwrap()["reviewed"],true);
    // Even after review the original ID is a permanent tombstone, never rebound.
    assert!(f.invoke("create_expense",{let mut a=expense_args();a["intentId"]=json!("FAKE-B002-COMMITTED");a["intentScope"]=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();a}).is_err());
    let after=snapshot(&f);
    for table in ["write_intents","sync_outbox"] {let prior=&evidence.iter().find(|(t,_)|t==table).unwrap().1;let now=&after.iter().find(|(t,_)|t==table).unwrap().1;assert!(prior.iter().all(|r|now.contains(r)),"old {table} changed");}
}
#[test]
fn b002_before_commit_unknown_and_legacy_are_held_without_rebinding() {
    for legacy in [false,true] {
        let f=Fixture::new();seed(&f);
        let old=if legacy{String::new()}else{f.invoke("auth_status",json!({})).unwrap()["write_scope"].as_str().unwrap().to_string()};
        if !legacy {f.db(|c|c.execute_batch("CREATE TRIGGER fake_b002 BEFORE INSERT ON write_intents BEGIN SELECT RAISE(ABORT,'invented before commit'); END").unwrap());assert!(write(&f,"create_expense","FAKE-B002-NOT-COMMITTED",expense_args()).is_err());f.db(|c|c.execute_batch("DROP TRIGGER fake_b002").unwrap());}
        f.director();hold(&f,"FAKE-B002-NOT-COMMITTED",&old,"create_expense");
        assert_eq!(inspect(&f,"FAKE-B002-NOT-COMMITTED").unwrap()["outcome"],if legacy{"uncertain"}else{"not_posted"});
        if legacy{assert!(f.invoke("review_held_write_intent",json!({"intentId":"FAKE-B002-NOT-COMMITTED","note":"Invented missing evidence"})).is_err());}
        assert!(write(&f,"create_expense","FAKE-B002-NEW-SAME",expense_args()).is_err());
        write(&f,"save_warehouse","FAKE-B002-NEW-OTHER",json!({"code":"FAKE-UNRELATED","name":"Invented"})).unwrap();
        if !legacy {
            f.invoke("review_held_write_intent",json!({"intentId":"FAKE-B002-NOT-COMMITTED","note":"Invented confirmed absence after isolation"})).unwrap();
            write(&f,"create_expense","FAKE-B002-DELIBERATE-NEW",expense_args()).unwrap();
            let before=snapshot(&f);assert!(write(&f,"create_expense","FAKE-B002-NOT-COMMITTED",expense_args()).is_err());assert_eq!(snapshot(&f),before);
        }
    }
}
#[test]
fn b002_restore_keeps_holds_receipts_outbox_and_owner_authority() {
    let f=Fixture::new();seed(&f);f.configure();let archive=f.invoke("backup_now",json!({})).unwrap();
    let old=f.invoke("auth_status",json!({})).unwrap()["write_scope"].as_str().unwrap().to_string();
    write(&f,"create_expense","FAKE-B002-RESTORE",expense_args()).unwrap();hold(&f,"FAKE-B002-RESTORE",&old,"create_expense");
    f.invoke("restore_backup",json!({"backupPath":archive["path"]})).unwrap();assert!(inspect(&f,"FAKE-B002-RESTORE").is_err());f.director();
    assert_eq!(inspect(&f,"FAKE-B002-RESTORE").unwrap()["outcome"],"posted");
    assert!(write(&f,"create_expense","FAKE-B002-RESTORE-DUP",expense_args()).is_err());
    f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),1);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intent_holds",[],|r|r.get(0)).unwrap(),1);});
}
#[test]
fn b002_legacy_unscoped_receipt_is_director_only_and_immutable() {
    let f=Fixture::new();seed(&f);
    f.db(|c|{c.execute("INSERT INTO write_intents(intent_id,command,content_json,result_json,error,voucher_code) VALUES('FAKE-B002-LEGACY-RECEIPT','create_expense','{\"amount\":100}','1',NULL,'FAKE-OLD-RECEIPT')",[]).unwrap();});
    let evidence=snapshot(&f);hold(&f,"FAKE-B002-LEGACY-RECEIPT","","create_expense");
    f.invoke("set_current_user",json!({"name":"Invented other profile","role":"accountant","machineId":"FAKE"})).unwrap();
    assert!(inspect(&f,"FAKE-B002-LEGACY-RECEIPT").is_err());
    assert!(f.invoke("list_held_write_intents",json!({})).unwrap().as_array().unwrap().is_empty());
    f.director();let before=snapshot(&f);let status=inspect(&f,"FAKE-B002-LEGACY-RECEIPT").unwrap();assert_eq!(status["outcome"],"posted");assert_eq!(snapshot(&f),before);
    assert!(f.invoke("quarantine_write_intent",json!({"intentId":"FAKE-B002-LEGACY-RECEIPT","originalScope":"FAKE-REBIND","command":"create_expense"})).is_err());
    f.db(|c|{for table in ["write_intent_holds","write_scope_owners","write_intent_reviews"]{assert!(c.execute(&format!("DELETE FROM {table}"),[]).is_err() || c.query_row::<i64,_,_>(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap()==0);}});
    assert_eq!(snapshot(&f).iter().find(|(t,_)|t=="write_intents"),evidence.iter().find(|(t,_)|t=="write_intents"));
}
#[test]
fn b002_quarantine_and_review_audit_failures_are_atomic() {
    let f=Fixture::new();seed(&f);let old=f.invoke("auth_status",json!({})).unwrap()["write_scope"].as_str().unwrap().to_string();
    write(&f,"create_expense","FAKE-B002-AUDIT-ATOMIC",expense_args()).unwrap();
    f.db(|c|c.execute_batch("CREATE TRIGGER fake_b002_audit BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'invented audit failure'); END").unwrap());
    let before=snapshot(&f);assert!(f.invoke("quarantine_write_intent",json!({"intentId":"FAKE-B002-AUDIT-ATOMIC","originalScope":old,"command":"create_expense"})).is_err());assert_eq!(snapshot(&f),before);
    f.db(|c|c.execute_batch("DROP TRIGGER fake_b002_audit").unwrap());hold(&f,"FAKE-B002-AUDIT-ATOMIC",&old,"create_expense");
    f.db(|c|c.execute_batch("CREATE TRIGGER fake_b002_audit BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'invented audit failure'); END").unwrap());
    let before=snapshot(&f);assert!(f.invoke("review_held_write_intent",json!({"intentId":"FAKE-B002-AUDIT-ATOMIC","note":"Invented review"})).is_err());assert_eq!(snapshot(&f),before);
}
