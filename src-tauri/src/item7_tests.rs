//! Item 7 acceptance tests. Every fixture is invented.
use crate::{catalog, governance as g, ledgers as l, purchasing as p, sales as s, sync as y, transfers as t};
use rusqlite::{Connection, params};
use serde_json::{json, Value};

struct F { d: Connection, w:i64, w2:i64, p:i64, u:i64, supplier:i64 }
impl F {
    fn new()->Self {
        let d=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();
        catalog::migrate(&d).unwrap();p::migrate(&d).unwrap();s::migrate(&d).unwrap();y::migrate(&d).unwrap();t::migrate(&d).unwrap();l::migrate(&d).unwrap();g::migrate(&d).unwrap();
        g::set_director_pin(&d,"Local director","local","1234").unwrap();
        let w=catalog::save_warehouse(&d,None,"W","Kho giả").unwrap();let w2=catalog::save_warehouse(&d,None,"W2","Kho giả 2").unwrap();
        let product=catalog::save_product(&d,None,"P","Hàng giả","",None,None,Some(w),"cái").unwrap();let u=catalog::units(&d,product).unwrap()[0].id;
        let supplier=p::save_supplier(&d,None,"S","NCC giả").unwrap();
        let mut f=Self{d,w,w2,p:product,u,supplier};let line=f.buy();p::create_purchase(&mut f.d,supplier,1,"value",0,0,0,vec![line]).unwrap();f
    }
    fn buy(&self)->p::PurchaseInputLine {p::PurchaseInputLine{product_id:self.p,warehouse_id:self.w,paid_quantity:10_000,free_quantity:0,goods_value:1000,value_weight:1000}}
    fn sell(&self)->s::SaleInputLine {s::SaleInputLine{product_id:self.p,warehouse_id:self.w,unit_id:self.u,quantity_milli:1000,unit_price:1000}}
    fn transfer(&self)->t::TransferLine {t::TransferLine{product_id:self.p,source_warehouse_id:self.w,receiving_warehouse_id:self.w2,quantity_milli:1000}}
    fn create(&mut self,kind:&str,time:i64)->i64 {match kind {
        "sale"=>{let line=self.sell();y::create_sale_and_enqueue(&mut self.d,1,"retail",time,0,0,vec![line]).unwrap()},
        "purchase"=>{let line=self.buy();y::create_purchase_and_enqueue(&mut self.d,self.supplier,time,"value",0,0,0,vec![line]).unwrap()},
        "customer_payment"=>{let sale=self.create("sale",2);y::create_customer_payment_and_enqueue(&mut self.d,sale,time,100).unwrap()},
        "supplier_payment"=>{let purchase=self.create("purchase",2);y::create_supplier_payment_and_enqueue(&mut self.d,purchase,time,100).unwrap()},
        "expense"=>y::create_expense_and_enqueue(&mut self.d,l::ExpenseInput{expense_type:"fuel".into(),expense_time:time,amount:100,memo:"Thử".into()}).unwrap(),
        "transfer"=>{let line=self.transfer();y::create_transfer_and_enqueue(&mut self.d,time,0,vec![line]).unwrap()},
        "customer_opening_payment"|"supplier_opening_payment"=>{let customer=kind.starts_with("customer");let party=if customer{"customer"}else{"supplier"};let party_id=if customer{1}else{self.supplier};self.d.execute(&format!("INSERT INTO {party}_opening_entries({party}_id,amount,import_key) VALUES(?1,1000,'fake')"),[party_id]).unwrap();let id=self.d.last_insert_rowid();if customer{l::create_customer_opening_payment(&mut self.d,"fake-opening",id,time,100)}else{l::create_supplier_opening_payment(&mut self.d,"fake-opening",id,time,100)}.unwrap()},_=>panic!()}}
    fn cancel(&mut self,kind:&str,id:i64,time:i64)->rusqlite::Result<()> {match kind {
        "sale"=>y::cancel_sale_and_enqueue(&mut self.d,id,time),"purchase"=>y::cancel_purchase_and_enqueue(&mut self.d,id,time),
        "customer_payment"=>y::cancel_customer_payment_and_enqueue(&mut self.d,id,time),"supplier_payment"=>y::cancel_supplier_payment_and_enqueue(&mut self.d,id,time),
        "expense"=>y::cancel_expense_and_enqueue(&mut self.d,id,time),"transfer"=>y::cancel_transfer_and_enqueue(&mut self.d,id,time),
        "customer_opening_payment"=>l::cancel_customer_opening_payment(&mut self.d,id),"supplier_opening_payment"=>l::cancel_supplier_opening_payment(&mut self.d,id),_=>panic!()}}
    fn replace(&mut self,kind:&str,id:i64,time:i64)->rusqlite::Result<i64> {if kind=="sale"{let line=self.sell();y::replace_sale_and_enqueue(&mut self.d,id,1,"retail",time,0,0,vec![line])}else{let line=self.buy();y::replace_purchase_and_enqueue(&mut self.d,id,self.supplier,time,"value",0,0,0,vec![line])}}
    fn accountant(&self){g::set_current_user(&self.d,"Kế toán giả","accountant","fake",None).unwrap();}
    fn director(&self){g::set_current_user(&self.d,"Local director","director","local",Some("1234")).unwrap();}
    fn close(&self,from:i64,to:i64){g::close_period(&self.d,"fake",from,to).unwrap();}
    fn returned(&mut self,sale:i64){let line=self.d.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale],|r|r.get(0)).unwrap();t::create_return(&mut self.d,"fake-return",5,Some(1),"customer",vec![t::ReturnLine{product_id:self.p,warehouse_id:self.w,quantity_milli:500,original_sale_line_id:Some(line),damaged:false}]).unwrap();}
}
fn count(d:&Connection,table:&str)->i64 {d.query_row(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap()}
fn state(d:&Connection)->Value {json!({"stock":y::pull_snapshot(d,0).unwrap().stock,"customer":l::customer_balance(d,1).unwrap(),"supplier":l::supplier_balance(d,1).unwrap(),"stock_entries":count(d,"stock_entries"),"customer_entries":count(d,"customer_payment_entries"),"supplier_entries":count(d,"supplier_payment_entries"),"expenses":count(d,"expense_entries"),"outbox":count(d,"sync_outbox"),"opening_c":count(d,"customer_opening_payment_entries"),"opening_s":count(d,"supplier_opening_payment_entries")})}
fn pending_id(d:&Connection)->i64 {d.query_row("SELECT id FROM cancellation_requests WHERE status='pending'",[],|r|r.get(0)).unwrap()}
fn posted(d:&Connection,kind:&str,id:i64)->String {let table=match kind{"sale"=>"sales","purchase"=>"purchases","expense"=>"expenses","transfer"=>"transfers","customer_payment"=>"customer_payments","supplier_payment"=>"supplier_payments","customer_opening_payment"=>"customer_opening_payments",_=>"supplier_opening_payments"};d.query_row(&format!("SELECT status FROM {table} WHERE id=?1"),[id],|r|r.get(0)).unwrap()}

#[test]fn item7_closed_creation_payment_and_transfer(){for kind in ["customer_payment","supplier_payment","transfer"]{let mut f=F::new();let original=f.create(if kind=="customer_payment"{"sale"}else{"purchase"},2);f.close(10,20);let before=state(&f.d);let line=f.transfer();let r=match kind{"customer_payment"=>y::create_customer_payment_and_enqueue(&mut f.d,original,10,100),"supplier_payment"=>y::create_supplier_payment_and_enqueue(&mut f.d,original,10,100),_=>y::create_transfer_and_enqueue(&mut f.d,10,0,vec![line])};assert!(r.is_err(),"{kind}");assert_eq!(state(&f.d),before);}}
#[test]fn item7_closed_original_cancellation(){for kind in ["sale","purchase","customer_payment","supplier_payment","expense","transfer","customer_opening_payment","supplier_opening_payment"]{let mut f=F::new();let id=f.create(kind,10);f.close(10,20);let before=state(&f.d);assert!(f.cancel(kind,id,30).is_err(),"{kind}");assert_eq!(state(&f.d),before);}}
#[test]fn item7_closed_reversal_cancellation(){for kind in ["sale","purchase","customer_payment","supplier_payment","expense","transfer"]{let mut f=F::new();let id=f.create(kind,2);f.close(10,20);let before=state(&f.d);assert!(f.cancel(kind,id,10).is_err(),"{kind}");assert_eq!(state(&f.d),before);}}
#[test]fn item7_closed_receipt(){let mut f=F::new();let id=f.create("transfer",2);f.close(10,20);let before=state(&f.d);assert!(y::confirm_transfer_receipt_and_enqueue(&mut f.d,id,10).is_err());assert_eq!(state(&f.d),before);}
#[test]fn item7_closed_replace_atomic(){for kind in ["sale","purchase"]{for original_closed in [true,false]{let mut f=F::new();let id=f.create(kind,2);f.close(if original_closed{2}else{10},if original_closed{3}else{20});let before=state(&f.d);assert!(f.replace(kind,id,10).is_err());assert_eq!(posted(&f.d,kind,id),"posted");assert_eq!(state(&f.d),before);}}}
#[test]fn item7_approval_cancel_all_kinds(){for kind in ["sale","purchase","customer_payment","supplier_payment","expense","transfer","customer_opening_payment","supplier_opening_payment"]{let mut f=F::new();let id=f.create(kind,2);let before=state(&f.d);f.accountant();let err=f.cancel(kind,id,30).unwrap_err();assert!(err.to_string().contains("chờ"),"{kind}: {err}");assert_eq!(state(&f.d),before);let req=pending_id(&f.d);assert!(f.cancel(kind,id,30).is_err());assert_eq!(count(&f.d,"cancellation_requests"),1);assert!(g::decide_cancellation(&mut f.d,req,true,30).is_err());f.director();g::decide_cancellation(&mut f.d,req,false,30).unwrap();assert_eq!(state(&f.d),before);f.accountant();assert!(f.cancel(kind,id,30).unwrap_err().to_string().contains("chờ"));let req=pending_id(&f.d);f.director();g::decide_cancellation(&mut f.d,req,true,30).unwrap();assert_eq!(posted(&f.d,kind,id),"cancelled");assert_eq!(count(&f.d,"sync_outbox"),before["outbox"].as_i64().unwrap()+if kind.contains("opening"){0}else{1});let audits=g::list_audit(&f.d).unwrap();for action in ["request_cancellation","reject_cancellation","approve_cancellation"]{assert!(audits.iter().any(|a|a["action"]==action&&a["actor_role"]==if action=="request_cancellation"{"accountant"}else{"director"}));}}}
#[test]fn item7_approval_replace(){for kind in ["sale","purchase"]{for approve in [false,true]{let mut f=F::new();let id=f.create(kind,2);let before=state(&f.d);f.accountant();assert!(f.replace(kind,id,30).unwrap_err().to_string().contains("chờ"));assert_eq!(state(&f.d),before);let req=pending_id(&f.d);f.director();g::decide_cancellation(&mut f.d,req,approve,30).unwrap();assert_eq!(posted(&f.d,kind,id),if approve{"cancelled"}else{"posted"});if !approve{assert_eq!(state(&f.d),before)}else{assert_eq!(count(&f.d,"sync_outbox"),before["outbox"].as_i64().unwrap()+1);}}}}
#[test]fn item7_request_and_approval_recheck_original_and_decision_dates(){for close_before_request in [true,false]{for decision_closed in [true,false]{let mut f=F::new();let id=f.create("sale",2);f.accountant();if close_before_request{f.director();f.close(2,3);f.accountant();assert!(f.cancel("sale",id,30).is_err());assert_eq!(count(&f.d,"cancellation_requests"),0);}else{assert!(f.cancel("sale",id,30).is_err());let req=pending_id(&f.d);f.director();f.close(if decision_closed{30}else{2},if decision_closed{31}else{3});let before=state(&f.d);assert!(g::decide_cancellation(&mut f.d,req,true,30).is_err());assert_eq!(state(&f.d),before);assert_eq!(pending_id(&f.d),req);}}}}
#[test]fn item7_approval_unmapped_paired_original_rolls_back(){let mut f=F::new();let line=f.sell();let id=s::create_sale(&mut f.d,1,"retail",2,0,0,vec![line]).unwrap();y::store_device_token(&f.d,"invented-token").unwrap();f.accountant();assert!(f.cancel("sale",id,30).is_err());let req=pending_id(&f.d);f.director();let before=state(&f.d);assert!(g::decide_cancellation(&mut f.d,req,true,30).is_err());assert_eq!(pending_id(&f.d),req);assert_eq!(state(&f.d),before);}
#[test]fn item7_dependent_return_all_local_paths_and_approval_race(){for path in ["cancel","replace","request_cancel","request_replace","approve_cancel","approve_replace"]{let mut f=F::new();let id=f.create("sale",2);if path.starts_with("approve"){f.accountant();if path.ends_with("replace"){assert!(f.replace("sale",id,30).is_err())}else{assert!(f.cancel("sale",id,30).is_err())}f.director();}f.returned(id);let before=state(&f.d);if path.starts_with("request"){f.accountant();}let r=if path.starts_with("approve"){let req=pending_id(&f.d);let r=g::decide_cancellation(&mut f.d,req,true,30);assert_eq!(pending_id(&f.d),req);r}else if path.ends_with("replace"){f.replace("sale",id,30).map(|_|())}else{f.cancel("sale",id,30)};assert!(r.unwrap_err().to_string().contains("trả hàng"),"{path}");assert_eq!(state(&f.d),before);if path.starts_with("request"){assert_eq!(count(&f.d,"cancellation_requests"),0);}}}
#[test]fn item7_close_reopen_role_range_and_atomic_audit(){let mut f=F::new();f.accountant();assert!(g::close_period(&f.d,"fake",10,20).is_err());assert!(g::reopen_period(&f.d,"fake").is_err());f.director();f.close(10,20);assert!(g::close_period(&f.d,"fake",11,21).is_err());let e=l::ExpenseInput{expense_time:10,expense_type:"fuel".into(),amount:1,memo:"Thử".into()};assert!(l::create_expense(&mut f.d,"fake-closed",&e).is_err());g::reopen_period(&f.d,"fake").unwrap();l::create_expense(&mut f.d,"fake-open",&e).unwrap();let audits=g::list_audit(&f.d).unwrap();for action in ["close_period","reopen_period"]{let a=audits.iter().find(|a|a["action"]==action).unwrap();assert_eq!(a["actor_role"],"director");let m:Value=serde_json::from_str(a["metadata"].as_str().unwrap()).unwrap();assert_eq!(m["from_ts"],10);assert_eq!(m["to_ts"],20);}f.d.execute_batch("CREATE TRIGGER fail_audit BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'fake failure'); END;").unwrap();assert!(g::close_period(&f.d,"atomic",40,50).is_err());assert_eq!(f.d.query_row("SELECT COUNT(*) FROM period_closures WHERE period_key='atomic'",[],|r|r.get::<_,i64>(0)).unwrap(),0);}
#[test]fn item7_old_schema_request_migration_preserves_rejected(){let mut f=F::new();let id=f.create("sale",2);f.d.execute_batch("DROP TABLE cancellation_requests;CREATE TABLE cancellation_requests(id INTEGER PRIMARY KEY,document_type TEXT NOT NULL,document_id TEXT NOT NULL,document_time INTEGER NOT NULL,requested_by INTEGER NOT NULL REFERENCES app_users(id),requested_at INTEGER NOT NULL DEFAULT(unixepoch()),status TEXT NOT NULL,decided_by INTEGER,decided_at INTEGER,reason TEXT,UNIQUE(document_type,document_id));INSERT INTO cancellation_requests(document_type,document_id,document_time,requested_by,status,reason) VALUES('sale','1',2,1,'rejected','old fake');").unwrap();g::migrate(&f.d).unwrap();g::migrate(&f.d).unwrap();assert_eq!(count(&f.d,"cancellation_requests"),1);f.accountant();assert!(f.cancel("sale",id,30).unwrap_err().to_string().contains("chờ"));assert_eq!(count(&f.d,"cancellation_requests"),2);assert_eq!(f.d.query_row("SELECT reason FROM cancellation_requests WHERE id=1",[],|r|r.get::<_,String>(0)).unwrap(),"old fake");}
fn pair(f:&F,role:&str)->String{let code=y::create_pairing_code(&f.d,100).unwrap();y::pair_device(&f.d,&code,"fake-device","Fake actor",role,101).unwrap()}
fn push(f:&mut F,token:&str,role:&str,doc:y::QueuedDocument)->rusqlite::Result<y::PushResponse>{y::apply_push(&mut f.d,&y::PushRequest{protocol_version:1,device_id:"fake-device".into(),token:token.into(),user_name:"Fake actor".into(),user_role:role.into(),documents:vec![doc]},200)}
fn envelope(kind:&str,payload:Value,time:i64)->y::QueuedDocument{y::QueuedDocument{global_id:format!("fake-{kind}-{time}"),printed_number:format!("BH-FAKE-{kind}-{time}"),device_id:"fake-device".into(),document_type:kind.into(),payload,document_time:time}}
#[test]fn item7_server_accountant_corrections_rejected(){for kind in ["sale_cancel","purchase_cancel","sale_replace","purchase_replace","customer_payment_cancel","supplier_payment_cancel","expense_cancel","transfer_cancel"]{let mut f=F::new();let original_kind=kind.trim_end_matches("_cancel").trim_end_matches("_replace");let id=f.create(original_kind,2);let global:String=f.d.query_row("SELECT global_id FROM sync_local_documents WHERE local_type=?1 AND local_id=?2",params![original_kind,id],|r|r.get(0)).unwrap();let token=pair(&f,"accountant");let doc=envelope(kind,json!({"original_global_id":global,"transfer_global_id":global,"approved":true,"user_role":"director"}),30);let before=state(&f.d);assert!(push(&mut f,&token,"director",doc.clone()).is_err());assert!(!push(&mut f,&token,"accountant",doc).unwrap().acks[0].accepted,"{kind}");assert_eq!(state(&f.d),before);assert_eq!(count(&f.d,"sync_processed"),0);}}
#[test]fn item7_server_period_checks_create_and_cancel(){for kind in ["customer_payment","supplier_payment","expense","transfer","sale_cancel","purchase_cancel","sale_replace","purchase_replace","customer_payment_cancel","supplier_payment_cancel","expense_cancel","transfer_cancel"]{for original_closed in [false,true]{let mut f=F::new();let token=pair(&f,"director");let base=if kind.ends_with("_cancel")||kind.ends_with("_replace"){kind.trim_end_matches("_cancel").trim_end_matches("_replace")}else if kind=="customer_payment"{"sale"}else{"purchase"};let id=f.create(base,2);let global:String=f.d.query_row("SELECT global_id FROM sync_local_documents WHERE local_type=?1 AND local_id=?2",params![base,id],|r|r.get(0)).unwrap();let correction=kind.ends_with("_cancel")||kind.ends_with("_replace");if original_closed&&correction{f.close(2,3)}else{f.close(10,20)}let time=if original_closed&&correction{30}else{10};let payload=json!({"original_global_id":global,"transfer_global_id":global,"sale_global_id":global,"purchase_global_id":global,"amount":100,"expense_time":time,"expense_type":"fuel","memo":"Thử","freight":0,"lines":[{"product_code":"P","source_warehouse_code":"W","receiving_warehouse_code":"W2","quantity_milli":1000}]});let before=state(&f.d);let ack=push(&mut f,&token,"director",envelope(kind,payload,time)).unwrap().acks.remove(0);assert!(!ack.accepted,"{kind} {original_closed}: {ack:?}");assert!(ack.reason.as_deref().unwrap().contains("khóa"),"{kind}: {ack:?}");assert_eq!(state(&f.d),before);assert_eq!(count(&f.d,"sync_processed"),0);}}}
#[test]fn item7_server_dependent_return_cancel_and_replace(){for kind in ["sale_cancel","sale_replace"]{let mut f=F::new();let id=f.create("sale",2);f.returned(id);let global:String=f.d.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='sale' AND local_id=?1",[id],|r|r.get(0)).unwrap();let token=pair(&f,"director");let before=state(&f.d);let ack=push(&mut f,&token,"director",envelope(kind,json!({"original_global_id":global}),30)).unwrap().acks.remove(0);assert!(!ack.accepted);assert!(ack.reason.unwrap().contains("trả hàng"));assert_eq!(state(&f.d),before);}}

#[test]
fn item7_approved_corrections_reach_server_under_director_token() {
    for kind in ["sale", "purchase", "customer_payment", "supplier_payment", "expense", "transfer"] {
        for replace in [false, true] {
            if replace && kind != "sale" && kind != "purchase" { continue; }
            let mut server = F::new();
            let mut client = F::new();
            client.d.execute("UPDATE sync_state SET value='fake-device' WHERE key='device_id'", []).unwrap();
            let token = pair(&server, "director");
            y::store_device_token(&client.d, &token).unwrap();
            let id = client.create(kind, 2);
            let original_global: String = client.d.query_row("SELECT global_id FROM sync_local_documents WHERE local_type=?1 AND local_id=?2", params![kind, id], |r| r.get(0)).unwrap();
            client.accountant();
            let waiting = if replace { client.replace(kind, id, 30).map(|_| ()) } else { client.cancel(kind, id, 30) };
            assert!(waiting.unwrap_err().to_string().contains("chờ"));
            let req = pending_id(&client.d);
            client.director();
            g::decide_cancellation(&mut client.d, req, true, 31).unwrap();
            let documents = y::pending(&client.d).unwrap();
            let correction = documents.last().unwrap();
            assert_eq!(correction.document_type, format!("{kind}_{}", if replace { "replace" } else { "cancel" }));
            assert_eq!(correction.payload["original_global_id"], original_global);
            let request = y::PushRequest { protocol_version:1, device_id:"fake-device".into(), token:token.clone(), user_name:"Fake actor".into(), user_role:"director".into(), documents };
            let response = y::apply_push(&mut server.d, &request, 200).unwrap();
            assert!(response.acks.iter().all(|a| a.accepted), "{kind}: {response:?}");
            let server_id: i64 = server.d.query_row("SELECT local_id FROM sync_local_documents WHERE local_type=?1 AND global_id=?2", params![kind, original_global], |r| r.get(0)).unwrap();
            assert_eq!(posted(&server.d, kind, server_id), "cancelled");
            let audits = g::list_audit(&server.d).unwrap();
            assert!(audits.iter().any(|a| a["action"]=="cancel" && a["actor_role"]=="director" && a["actor_name"]=="Fake actor" && a["machine_id"]=="sync:fake-device:director"));
            let before = state(&server.d);
            assert!(y::apply_push(&mut server.d, &request, 201).unwrap().acks.iter().all(|a| a.accepted && a.already_present));
            assert_eq!(state(&server.d), before);
        }
    }
}

#[test]
fn item7_request_decision_and_direct_correction_roll_back_on_audit_failure() {
    for operation in ["request", "approve", "reject", "direct_cancel", "direct_replace"] {
        let mut f = F::new();
        let id = f.create("sale", 2);
        let mut req = 0;
        if operation=="approve" || operation=="reject" {
            f.accountant();
            assert!(f.cancel("sale", id, 30).is_err());
            req = pending_id(&f.d);
            f.director();
        } else if operation=="request" { f.accountant(); }
        let before = state(&f.d);
        let requests = count(&f.d, "cancellation_requests");
        f.d.execute_batch("CREATE TRIGGER fake_audit_failure BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'fake audit failure'); END;").unwrap();
        let result = match operation {
            "approve" | "reject" => g::decide_cancellation(&mut f.d, req, operation=="approve", 30),
            "direct_replace" => f.replace("sale", id, 30).map(|_| ()),
            _ => f.cancel("sale", id, 30),
        };
        assert!(result.is_err());
        assert_eq!(posted(&f.d, "sale", id), "posted");
        assert_eq!(state(&f.d), before);
        assert_eq!(count(&f.d, "cancellation_requests"), requests);
        if req!=0 { assert_eq!(pending_id(&f.d), req); }
    }
}

#[test]
fn item7_reopen_audit_failure_preserves_closed_range() {
    let mut f = F::new();
    f.close(10, 20);
    f.accountant();
    assert!(g::reopen_period(&f.d, "fake").is_err());
    f.director();
    f.d.execute_batch("CREATE TRIGGER fake_audit_failure BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'fake audit failure'); END;").unwrap();
    assert!(g::reopen_period(&f.d, "fake").is_err());
    let e = l::ExpenseInput { expense_time:10, expense_type:"fuel".into(), amount:1, memo:"Thử".into() };
    assert!(l::create_expense(&mut f.d, "fake-still-closed", &e).is_err());
    assert_eq!(f.d.query_row("SELECT status FROM period_closures WHERE period_key='fake'", [], |r| r.get::<_,String>(0)).unwrap(), "closed");
}

#[test]
fn item7_local_approval_without_sync_tables() {
    let mut f = F::new();
    let line = f.sell();
    let id = s::create_sale(&mut f.d, 1, "retail", 2, 0, 0, vec![line]).unwrap();
    f.d.execute_batch("DROP TABLE sync_local_documents; DROP TABLE sync_state; DROP TABLE sync_outbox;").unwrap();
    f.accountant();
    assert!(s::cancel_sale(&mut f.d, id, 30).unwrap_err().to_string().contains("chờ"));
    let req = pending_id(&f.d);
    f.director();
    g::decide_cancellation(&mut f.d, req, true, 30).unwrap();
    assert_eq!(posted(&f.d, "sale", id), "cancelled");
    assert_eq!(l::customer_balance(&f.d, 1).unwrap(), 0);
}

#[test]
fn item7_public_payment_expense_wrappers_request_instead_of_reversing() {
    for kind in ["customer_payment", "supplier_payment", "expense"] {
        let mut f = F::new();
        let id = f.create(kind, 2);
        let before = state(&f.d);
        f.accountant();
        let result = match kind {
            "customer_payment" => l::cancel_customer_payment(&mut f.d, id),
            "supplier_payment" => l::cancel_supplier_payment(&mut f.d, id),
            _ => l::cancel_expense(&mut f.d, id),
        };
        assert!(result.unwrap_err().to_string().contains("chờ"));
        assert_eq!(state(&f.d), before);
        assert_eq!(count(&f.d, "cancellation_requests"), 1);
    }
}

#[test]
fn item7_closed_stored_replacement_date_blocks_approval_atomically() {
    for kind in ["sale", "purchase"] {
        let mut f = F::new();
        let id = f.create(kind, 2);
        f.accountant();
        assert!(f.replace(kind, id, 30).unwrap_err().to_string().contains("chờ"));
        let req = pending_id(&f.d);
        f.director();
        f.close(30, 31);
        let before = state(&f.d);
        assert!(g::decide_cancellation(&mut f.d, req, true, 40).is_err());
        assert_eq!(state(&f.d), before);
        assert_eq!(posted(&f.d, kind, id), "posted");
        assert_eq!(pending_id(&f.d), req);
    }
}

#[test]
fn item7_server_receipt_and_deferred_reversal_dates_are_checked() {
    for kind in ["transfer_receipt", "sale_cancel", "purchase_cancel", "customer_payment_cancel", "supplier_payment_cancel", "expense_cancel"] {
        let mut f = F::new();
        let token = pair(&f, "director");
        let global = if kind=="transfer_receipt" {
            let id = f.create("transfer", 2);
            f.d.query_row("SELECT global_id FROM sync_local_documents WHERE local_type='transfer' AND local_id=?1", [id], |r|r.get::<_,String>(0)).unwrap()
        } else { "fake-not-arrived".into() };
        f.close(10, 20);
        let before = state(&f.d);
        let ack = push(&mut f, &token, "director", envelope(kind, json!({"original_global_id":global,"transfer_global_id":global}), 10)).unwrap().acks.remove(0);
        assert!(!ack.accepted);
        assert!(ack.reason.unwrap().contains("khóa"));
        assert_eq!(state(&f.d), before);
        assert_eq!(count(&f.d, "sync_cancellations"), 0);
    }
}

#[test]
fn item7_opening_reversal_cannot_use_a_closed_current_period() {
    for kind in ["customer_opening_payment", "supplier_opening_payment"] {
        let mut f = F::new();
        let id = f.create(kind, 2);
        let now = y::unix_now();
        f.close(now - 1, now + 3600);
        let before = state(&f.d);
        assert!(f.cancel(kind, id, now).unwrap_err().to_string().contains("khóa"));
        assert_eq!(state(&f.d), before);
        assert_eq!(posted(&f.d, kind, id), "posted");
    }
}

#[test]
fn item7_request_checks_original_date_for_every_supported_kind() {
    for kind in ["sale", "purchase", "customer_payment", "supplier_payment", "expense", "transfer", "customer_opening_payment", "supplier_opening_payment"] {
        let mut f = F::new();
        let id = f.create(kind, 2);
        f.close(2, 3);
        f.accountant();
        let before = state(&f.d);
        assert!(f.cancel(kind, id, 30).unwrap_err().to_string().contains("khóa"), "{kind}");
        if kind=="sale" || kind=="purchase" {
            assert!(f.replace(kind, id, 30).unwrap_err().to_string().contains("khóa"));
        }
        assert_eq!(count(&f.d, "cancellation_requests"), 0);
        assert_eq!(state(&f.d), before);
    }
}

#[test]
fn item7_server_deferred_payment_cancel_rechecks_date_and_correcting_actor() {
    for close_after_accept in [false, true] {
        let mut server = F::new();
        let mut client = F::new();
        client.d.execute("UPDATE sync_state SET value='fake-device' WHERE key='device_id'", []).unwrap();
        let token = pair(&server, "director");
        let id = client.create("customer_payment", 2);
        client.cancel("customer_payment", id, 30).unwrap();
        let documents = y::pending(&client.d).unwrap();
        let sale = documents.iter().find(|d| d.document_type=="sale").unwrap().clone();
        let payment = documents.iter().find(|d| d.document_type=="customer_payment").unwrap().clone();
        let cancel = documents.iter().find(|d| d.document_type=="customer_payment_cancel").unwrap().clone();
        assert!(push(&mut server, &token, "director", sale).unwrap().acks[0].accepted);
        assert!(push(&mut server, &token, "director", cancel).unwrap().acks[0].accepted);
        if close_after_accept { server.close(30, 31); }
        let accountant_token = pair(&server, "accountant");
        let before = state(&server.d);
        let ack = push(&mut server, &accountant_token, "accountant", payment).unwrap().acks.remove(0);
        // A device re-bound as accountant cannot execute a previously deferred
        // director correction. The original payment transaction rolls back.
        assert!(!ack.accepted);
        assert_eq!(state(&server.d), before);
        assert_eq!(count(&server.d, "customer_payments"), 0);
        assert_eq!(server.d.query_row("SELECT applied FROM sync_cancellations", [], |r|r.get::<_,i64>(0)).unwrap(), 0);
    }
}

#[test]
fn item7_paired_client_missing_mapping_table_still_fails_atomically() {
    let mut f = F::new();
    let line = f.sell();
    let id = s::create_sale(&mut f.d, 1, "retail", 2, 0, 0, vec![line]).unwrap();
    y::store_device_token(&f.d, "invented-token").unwrap();
    f.accountant();
    assert!(s::cancel_sale(&mut f.d, id, 30).is_err());
    let req = pending_id(&f.d);
    f.director();
    f.d.execute_batch("DROP TABLE sync_local_documents;").unwrap();
    let before = state(&f.d);
    assert!(g::decide_cancellation(&mut f.d, req, true, 30).unwrap_err().to_string().contains("máy chủ"));
    assert_eq!(state(&f.d), before);
    assert_eq!(pending_id(&f.d), req);
}
