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
        f.director();f.invoke("recover_legacy_write_intent",json!({"intentId":"FAKE-B002-NOT-COMMITTED","originalScope":old,"command":"create_expense","args":expense_args(),"note":"Invented original local archive verified"})).unwrap();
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
    let evidence=snapshot(&f);f.invoke("recover_legacy_write_intent",json!({"intentId":"FAKE-B002-LEGACY-RECEIPT","originalScope":"","command":"create_expense","args":{},"note":"Invented pre-upgrade receipt checked"})).unwrap();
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

#[test]
fn b002_authz_unknown_scope_missing_id_and_command_cannot_install_holds() {
    let f=Fixture::new();seed(&f);
    f.invoke("set_current_user",json!({"name":"Invented attacker","role":"accountant","machineId":"FAKE"})).unwrap();
    let own=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
    let mut accepted=Vec::new();
    for (id,scope,command) in [
        ("FAKE-FORGED-UNKNOWN","FAKE-UNKNOWN-SCOPE","create_expense"),
        ("FAKE-FORGED-LEGACY","","create_sale"),
        ("FAKE-FORGED-MISSING",own.as_str().unwrap(),"create_expense"),
        ("FAKE-FORGED-COMMAND",own.as_str().unwrap(),"invented_command"),
    ] {
        let before=snapshot(&f);
        if f.invoke("quarantine_write_intent",json!({"intentId":id,"originalScope":scope,"command":command})).is_ok(){accepted.push(id);}
        assert_eq!(snapshot(&f),before,"untrusted isolation must persist no hold or audit");
    }
    assert!(accepted.is_empty(),"forged isolations accepted");
    f.invoke("set_current_user",json!({"name":"Invented permitted writer","role":"accountant","machineId":"FAKE"})).unwrap();
    write(&f,"create_expense","FAKE-AUTHZ-VALID-EXPENSE",expense_args()).unwrap();
    write(&f,"create_sale","FAKE-AUTHZ-VALID-SALE",sale_args()).unwrap();
}

#[test]
fn b002_authz_other_profile_receipt_and_existing_hold_are_not_authority() {
    let f=Fixture::new();seed(&f);
    let original=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
    write(&f,"create_expense","FAKE-AUTHZ-OTHER-RECEIPT",expense_args()).unwrap();
    f.invoke("set_current_user",json!({"name":"Invented attacker","role":"accountant","machineId":"FAKE"})).unwrap();
    let own=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
    for scope in [&original,&own] {
        let before=snapshot(&f);
        assert!(f.invoke("quarantine_write_intent",json!({"intentId":"FAKE-AUTHZ-OTHER-RECEIPT","originalScope":scope,"command":"create_expense"})).is_err());
        assert_eq!(snapshot(&f),before);
    }
    f.director();hold(&f,"FAKE-AUTHZ-OTHER-RECEIPT",original.as_str().unwrap(),"create_expense");
    f.invoke("set_current_user",json!({"name":"Invented attacker","role":"accountant","machineId":"FAKE"})).unwrap();
    let before=snapshot(&f);
    assert!(f.invoke("quarantine_write_intent",json!({"intentId":"FAKE-AUTHZ-OTHER-RECEIPT","originalScope":original,"command":"create_expense"})).is_err());
    assert_eq!(snapshot(&f),before);
}

#[test]
fn b002_authz_pending_legacy_requires_separate_director_recovery() {
    let f=Fixture::new();seed(&f);
    f.invoke("set_current_user",json!({"name":"Invented accountant","role":"accountant","machineId":"FAKE"})).unwrap();
    let recovery=json!({"intentId":"FAKE-AUTHZ-LEGACY-PENDING","originalScope":"FAKE-UNKNOWN-SCOPE","command":"create_expense","args":expense_args(),"note":"Invented original local archive checked; outcome remains unknown"});
    let before=snapshot(&f);
    assert!(f.invoke("quarantine_write_intent",recovery.clone()).is_err());
    assert!(f.invoke("recover_legacy_write_intent",recovery.clone()).is_err());
    assert_eq!(snapshot(&f),before);
    f.director();f.invoke("recover_legacy_write_intent",recovery).unwrap();
    assert_eq!(inspect(&f,"FAKE-AUTHZ-LEGACY-PENDING").unwrap()["outcome"],"uncertain");
    assert!(write(&f,"create_expense","FAKE-AUTHZ-LEGACY-EQUIVALENT",expense_args()).is_err());
    let mut different=expense_args();different["amount"]=json!(200);
    write(&f,"create_expense","FAKE-AUTHZ-LEGACY-DIFFERENT",different).unwrap();
    write(&f,"create_sale","FAKE-AUTHZ-LEGACY-SALE",sale_args()).unwrap();
    f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intents WHERE intent_id='FAKE-AUTHZ-LEGACY-PENDING'",[],|r|r.get(0)).unwrap(),0);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intent_holds WHERE content_json IS NULL",[],|r|r.get(0)).unwrap(),0);});
}

#[test]
fn b002_authz_receipt_binding_includes_device_dataset_and_command() {
    for changed in ["device","dataset","command","scope","id"] {
        let f=Fixture::new();seed(&f);
        let original=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
        write(&f,"create_expense","FAKE-AUTHZ-CONTEXT-RECEIPT",expense_args()).unwrap();
        if matches!(changed,"device"|"dataset") {f.db(|c|{c.execute(&format!("UPDATE write_context SET {changed}='FAKE-OTHER-CONTEXT'"),[]).unwrap();});}
        let before=snapshot(&f);
        assert!(f.invoke("quarantine_write_intent",json!({"intentId":if changed=="id"{"FAKE-MISSING-CONTEXT-ID"}else{"FAKE-AUTHZ-CONTEXT-RECEIPT"},"originalScope":if changed=="scope"{json!("FAKE-OTHER-SCOPE")}else{original},"command":if changed=="command"{"create_sale"}else{"create_expense"}})).is_err(),"{changed} binding bypassed");
        assert_eq!(snapshot(&f),before);
    }
}

#[test]
fn b002_authz_uncertain_review_never_invents_receipt_or_revives_original_id() {
    let f=Fixture::new();seed(&f);
    let id="FAKE-AUTHZ-UNCERTAIN-REVIEW";
    let recovery=json!({"intentId":id,"originalScope":"FAKE-UNKNOWN-LEGACY","command":"create_expense","args":expense_args(),"note":"Invented preserved original archive; result unknown"});
    f.invoke("recover_legacy_write_intent",recovery.clone()).unwrap();
    let once=snapshot(&f);f.invoke("recover_legacy_write_intent",recovery).unwrap();assert_eq!(snapshot(&f),once);
    assert!(f.invoke("review_held_write_intent",json!({"intentId":id,"note":"Invented incomplete review"})).is_err());assert_eq!(snapshot(&f),once);
    f.invoke("review_held_write_intent",json!({"intentId":id,"note":"Invented evidence checked; no money or receipt inferred","acknowledgeUncertainty":true})).unwrap();
    let status=inspect(&f,id).unwrap();assert_eq!(status["outcome"],"uncertain");assert_eq!(status["reviewed"],true);
    let before=snapshot(&f);
    for (command,args) in [("create_expense",expense_args()),("create_sale",sale_args())] {assert!(write(&f,command,id,args).is_err());assert_eq!(snapshot(&f),before);}
    f.invoke("set_current_user",json!({"name":"Invented permitted writer","role":"accountant","machineId":"FAKE"})).unwrap();
    write(&f,"create_expense","FAKE-AUTHZ-DELIBERATE-EXPENSE",expense_args()).unwrap();
    write(&f,"create_sale","FAKE-AUTHZ-DELIBERATE-SALE",sale_args()).unwrap();
    f.db(|c|{assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intents WHERE intent_id=?1",[id],|r|r.get(0)).unwrap(),0);assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),1);});
}

#[test]
fn b002_authz_old_null_hold_is_preserved_narrowed_atomically_and_restored() {
    let f=Fixture::new();seed(&f);f.configure();let backup=f.invoke("backup_now",json!({})).unwrap();
    let id="FAKE-AUTHZ-OLD-NULL-HOLD";
    f.db(|c|{c.execute("INSERT INTO write_intent_holds(intent_id,scope_digest,command,content_json) VALUES(?1,'FAKE-UNKNOWN-LEGACY','create_expense',NULL)",[id]).unwrap();});
    // Migration/restart must not rewrite old evidence or keep its global blocking power.
    {let state=f.app.state::<Database>();*state.0.lock().unwrap()=open_database(f.dir.0.join("fixture.sqlite3")).unwrap();}
    f.invoke("set_current_user",json!({"name":"Invented permitted writer","role":"accountant","machineId":"FAKE"})).unwrap();
    write(&f,"create_expense","FAKE-AUTHZ-OLD-HOLD-VALID",expense_args()).unwrap();
    write(&f,"create_sale","FAKE-AUTHZ-OLD-HOLD-SALE",sale_args()).unwrap();
    f.director();
    let recovery=json!({"intentId":id,"originalScope":"FAKE-UNKNOWN-LEGACY","command":"create_expense","args":expense_args(),"note":"Invented original archive checked; retain uncertain money"});
    f.db(|c|c.execute_batch("CREATE TRIGGER fake_legacy_audit BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'invented audit failure'); END").unwrap());
    let before=snapshot(&f);assert!(f.invoke("recover_legacy_write_intent",recovery.clone()).is_err());assert_eq!(snapshot(&f),before);
    f.db(|c|c.execute_batch("DROP TRIGGER fake_legacy_audit").unwrap());
    f.invoke("recover_legacy_write_intent",recovery).unwrap();
    assert!(write(&f,"create_expense","FAKE-AUTHZ-OLD-HOLD-EQUIVALENT",expense_args()).is_err());
    let mut different=expense_args();different["amount"]=json!(200);write(&f,"create_expense","FAKE-AUTHZ-OLD-HOLD-DIFFERENT",different).unwrap();
    f.invoke("restore_backup",json!({"backupPath":backup["path"]})).unwrap();f.director();
    assert_eq!(inspect(&f,id).unwrap()["outcome"],"uncertain");
    assert!(write(&f,"create_expense","FAKE-AUTHZ-RESTORED-EQUIVALENT",expense_args()).is_err());
    let before=snapshot(&f);assert!(write(&f,"create_sale",id,sale_args()).is_err());assert_eq!(snapshot(&f),before);
    f.db(|c|{
        assert_eq!(c.query_row::<Option<String>,_,_>("SELECT content_json FROM write_intent_holds WHERE intent_id=?1",[id],|r|r.get(0)).unwrap(),None);
        assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM write_intent_legacy_recoveries WHERE intent_id=?1",[id],|r|r.get(0)).unwrap(),1);
        assert_eq!(c.query_row::<i64,_,_>("SELECT COUNT(*) FROM expenses",[],|r|r.get(0)).unwrap(),2);
        assert!(c.execute("DELETE FROM write_intent_legacy_recoveries",[]).is_err());
    });
    f.invoke("review_held_write_intent",json!({"intentId":id,"note":"Invented review after restore; result remains unknown","acknowledgeUncertainty":true})).unwrap();
    write(&f,"create_expense","FAKE-AUTHZ-RESTORED-DELIBERATE",expense_args()).unwrap();
}

#[test]
fn b002_authz_legacy_recovery_refuses_malformed_binding_and_original_content() {
    let f=Fixture::new();seed(&f);
    let base=json!({"intentId":"FAKE-AUTHZ-MALFORMED-LEGACY","originalScope":"FAKE-UNKNOWN-LEGACY","command":"create_expense","args":expense_args(),"note":"Invented original archive checked"});
    for (key,value) in [("intentId",json!("FAKE/INVALID/INTENT")),("command",json!("invented_command")),("note",json!(" ")),("args",json!({})),("args",json!({"expenseType":"fuel","expenseTime":30,"amount":100.5,"memo":"Invented"})),("args",json!({"expenseType":"fuel","expense_type":"fuel","expenseTime":30,"amount":100,"memo":"Invented"}))] {
        let mut input=base.clone();input[key]=value;let before=snapshot(&f);
        assert!(f.invoke("recover_legacy_write_intent",input).is_err());assert_eq!(snapshot(&f),before);
    }
    let scope=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
    write(&f,"create_expense","FAKE-AUTHZ-MALFORMED-LEGACY",expense_args()).unwrap();
    for (key,value) in [("originalScope",json!("FAKE-OTHER-SCOPE")),("command",json!("create_sale"))] {
        let mut input=base.clone();input["originalScope"]=scope.clone();input[key]=value;let before=snapshot(&f);
        assert!(f.invoke("recover_legacy_write_intent",input).is_err());assert_eq!(snapshot(&f),before);
    }
}

#[test]
fn b002_authz_old_null_hold_with_receipt_requires_explicit_narrowing() {
    let f=Fixture::new();seed(&f);
    let id="FAKE-AUTHZ-OLD-NULL-RECEIPT";
    let original=f.invoke("auth_status",json!({})).unwrap()["write_scope"].clone();
    write(&f,"create_expense",id,expense_args()).unwrap();
    // Invent a pre-upgrade state containing a retained hold and a recovered receipt.
    f.db(|c|{c.execute("INSERT INTO write_intent_holds(intent_id,scope_digest,command,content_json) VALUES(?1,?2,'create_expense',NULL)",rusqlite::params![id,original.as_str().unwrap()]).unwrap();});
    let before=snapshot(&f);
    assert!(f.invoke("quarantine_write_intent",json!({"intentId":id,"originalScope":original,"command":"create_expense"})).is_err());assert_eq!(snapshot(&f),before);
    f.invoke("recover_legacy_write_intent",json!({"intentId":id,"originalScope":original,"command":"create_expense","args":{},"note":"Invented recovered receipt and original hold checked"})).unwrap();
    hold(&f,id,original.as_str().unwrap(),"create_expense");
    let before=snapshot(&f);assert!(write(&f,"create_expense","FAKE-AUTHZ-NARROWED-RECEIPT",expense_args()).is_err());assert_eq!(snapshot(&f),before);
}
