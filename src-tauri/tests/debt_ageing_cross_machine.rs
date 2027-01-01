//! Synthetic cross-machine fixtures: three independent on-disk SQLite databases.
use rusqlite::Connection;
use wise_lib::{catalog, governance, ledgers, purchasing, reports, sales, stocktake, sync, transfers};

const TIME: i64 = 1_798_779_600; // 2027-01-01 12:00 ICT.
const AS_OF: i64 = TIME + 43_199;
struct Machine { db: Connection, party: i64, w: i64, p: i64, u: i64 }
struct FixtureDir(std::path::PathBuf);
impl Drop for FixtureDir {fn drop(&mut self){std::fs::remove_dir_all(&self.0).unwrap();}}
// Fields drop in declaration order: stop listener, close SQLite, then remove files.
struct Lab { listener: Option<sync::RunningServer>, server: Machine, a: Machine, b: Machine, _dir: FixtureDir }
impl Lab {
    fn new(customer: bool) -> Self {
        static NEXT: std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
        let dir=std::env::temp_dir().join(format!("wise-ageing-{}-{}",std::process::id(),NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
        // Each parallel fixture owns a distinct directory, without external crates.
        let dir=dir.with_extension(format!("{}-{:?}",customer,std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let make=|name:&str| {
            let mut db=Connection::open(dir.join(format!("{name}.sqlite3"))).unwrap();
            governance::set_current_user(&db,"Fixture director","director",name,Some("2468")).unwrap();
            for m in [catalog::migrate,purchasing::migrate,sales::migrate,sync::migrate,transfers::migrate,ledgers::migrate,stocktake::migrate] {m(&db).unwrap();}
            db.execute("UPDATE sync_state SET value=?1 WHERE key='device_id'",[name]).unwrap();
            // Deliberately different local IDs; stable business codes are shared.
            if name=="FAKE-A" {sales::save_customer(&db,None,"OTHER-C","Khách giả khác","retail").unwrap();purchasing::save_supplier(&db,None,"OTHER-S","NCC giả khác").unwrap();}
            let c=sales::save_customer(&db,None,"FAKE-C","Khách giả","retail").unwrap();
            let s=purchasing::save_supplier(&db,None,"FAKE-S","NCC giả").unwrap();
            let w=catalog::save_warehouse(&db,None,"FAKE-W","Kho giả").unwrap();
            let p=catalog::save_product(&db,None,"FAKE-P","Hàng giả","",None,None,Some(w),"cái").unwrap();
            let u=catalog::units(&db,p).unwrap()[0].id;
            if customer {purchasing::create_purchase(&mut db,s,TIME-86_400,"value",0,0,100_000,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:1000,free_quantity:0,goods_value:100_000,value_weight:100_000}]).unwrap();}
            Machine {db,party:if customer{c}else{s},w,p,u}
        };
        let server=make("FAKE-SERVER");let a=make("FAKE-A");let b=make("FAKE-B");
        for (name,client) in [("FAKE-A",&a),("FAKE-B",&b)] {
            let code=sync::create_pairing_code(&server.db,TIME).unwrap();
            let token=sync::pair_device(&server.db,&code,name,"Fixture director","director",TIME+1).unwrap();
            sync::store_paired_device(&client.db,&token,"Fixture director","director").unwrap();
        }
        let listener=Some(sync::start_server("127.0.0.1:0".parse().unwrap(),dir.join("FAKE-SERVER.sqlite3")).unwrap());
        Self {listener,server,a,b,_dir:FixtureDir(dir)}
    }
    fn pull_a(&mut self) {sync::sync_now(&mut self.a.db,self.listener.as_ref().unwrap().addr).unwrap();}
    fn rows(m:&Machine,customer:bool)->rusqlite::Result<Vec<reports::AgeingSummary>> {
        if customer {reports::customer_ageing(&m.db,AS_OF)}else{reports::supplier_ageing(&m.db,AS_OF)}
    }
    fn total(m:&Machine,customer:bool)->i64 {Self::rows(m,customer).unwrap().iter().map(|r|r.total).sum()}
    fn import(&mut self,customer:bool) {
        let (kind,code)=if customer{("customer_debts","FAKE-C")}else{("supplier_debts","FAKE-S")};
        let csv=format!("source_id,code,amount,debt_date\nFAKE-OPENING,{code},300000,2027-01-01\n");
        let first=stocktake::import_legacy_csv(&mut self.a.db,kind,&csv,false,TIME).unwrap();assert_eq!(first.imported_rows,1);
        let replay=stocktake::import_legacy_csv(&mut self.a.db,kind,&csv,false,TIME+1).unwrap();assert_eq!(replay.skipped_rows,1);
    }
}

fn cross_machine(customer:bool) {
    let mut l=Lab::new(customer);
    if customer {sync::create_sale_and_enqueue(&mut l.b.db,l.b.party,"retail",TIME,0,0,vec![sales::SaleInputLine{product_id:l.b.p,warehouse_id:l.b.w,unit_id:l.b.u,quantity_milli:1000,unit_price:1_000_000}]).unwrap();}
    else {sync::create_purchase_and_enqueue(&mut l.b.db,l.b.party,TIME,"value",0,0,0,vec![purchasing::PurchaseInputLine{product_id:l.b.p,warehouse_id:l.b.w,paid_quantity:1000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();}
    sync::sync_now(&mut l.b.db,l.listener.as_ref().unwrap().addr).unwrap();l.pull_a();
    assert_eq!(Lab::total(&l.server,customer),1_000_000);
    assert_eq!(Lab::total(&l.a,customer),1_000_000,"client A aggregate must match server");
    let buckets=if customer {ledgers::customer_ageing(&l.a.db,l.a.party,AS_OF)}else{ledgers::supplier_ageing(&l.a.db,l.a.party,AS_OF)}.unwrap();
    assert_eq!(buckets.iter().map(|b|b.amount).sum::<i64>(),1_000_000,"per-party must match aggregate");
}
fn no_pull(customer:bool) {let l=Lab::new(customer);assert!(Lab::rows(&l.a,customer).is_err(),"unpulled client must not return an authoritative zero");}
fn opening_held(customer:bool) {
    let mut l=Lab::new(customer);l.import(customer);l.pull_a();
    assert_eq!(Lab::total(&l.a,customer),Lab::total(&l.server,customer),"unreconciled opening must not enter system report");
    let table=if customer{"customer_opening_entries"}else{"supplier_opening_entries"};
    assert_eq!(l.a.db.query_row::<i64,_,_>(&format!("SELECT SUM(amount) FROM {table}"),[],|r|r.get(0)).unwrap(),300_000);
    assert_eq!(l.server.db.query_row::<i64,_,_>(&format!("SELECT COUNT(*) FROM {table}"),[],|r|r.get(0)).unwrap(),0);
}
#[test] fn customer_cross_machine(){cross_machine(true)}
#[test] fn supplier_cross_machine(){cross_machine(false)}
#[test] fn customer_unpulled_is_incomplete(){no_pull(true)}
#[test] fn supplier_unpulled_is_incomplete(){no_pull(false)}
#[test] fn customer_opening_waits_for_reconciliation(){opening_held(true)}
#[test] fn supplier_opening_waits_for_reconciliation(){opening_held(false)}

impl Lab {
    fn debt_b(&mut self,customer:bool,time:i64,amount:i64)->i64 {
        if customer {sync::create_sale_and_enqueue(&mut self.b.db,self.b.party,"retail",time,0,0,vec![sales::SaleInputLine{product_id:self.b.p,warehouse_id:self.b.w,unit_id:self.b.u,quantity_milli:1000,unit_price:amount}])}
        else {sync::create_purchase_and_enqueue(&mut self.b.db,self.b.party,time,"value",0,0,0,vec![purchasing::PurchaseInputLine{product_id:self.b.p,warehouse_id:self.b.w,paid_quantity:1000,free_quantity:0,goods_value:amount,value_weight:amount}])}.unwrap()
    }
    fn sync_b(&mut self){sync::sync_now(&mut self.b.db,self.listener.as_ref().unwrap().addr).unwrap();}
    fn request(&self)->sync::PullRequest {
        sync::PullRequest {device_id:"FAKE-A".into(),token:self.a.db.query_row("SELECT value FROM sync_state WHERE key='device_token'",[],|r|r.get(0)).unwrap(),user_name:"Fixture director".into(),user_role:"director".into(),offset:0,snapshot_id:None,ageing_version:Some(1)}
    }
    fn pages(&self)->Vec<sync::PullPage> {
        let mut req=self.request();let mut pages=Vec::new();
        loop {let page=sync::apply_pull(&self.server.db,&req,TIME).unwrap();
            assert!(serde_json::to_vec(&page).unwrap().len()<=sync::PULL_MAX_BYTES);
            assert!(page.rows.len()<=sync::PULL_MAX_ROWS);
            let next=page.next_offset;req.snapshot_id=Some(page.snapshot_id.clone());pages.push(page);
            if let Some(offset)=next {req.offset=offset;}else{break;}
        }pages
    }
}

fn history_and_replay(customer:bool) {
    let mut l=Lab::new(customer);let doc=l.debt_b(customer,TIME,1_000_000);
    let replay=sync::PushRequest {protocol_version:sync::PROTOCOL_VERSION,device_id:"FAKE-B".into(),token:l.b.db.query_row("SELECT value FROM sync_state WHERE key='device_token'",[],|r|r.get(0)).unwrap(),user_name:"Fixture director".into(),user_role:"director".into(),documents:sync::pending(&l.b.db).unwrap()};
    l.sync_b();assert!(sync::apply_push(&mut l.server.db,&replay,TIME+1).unwrap().acks[0].already_present);
    let payment=if customer {sync::create_customer_payment_and_enqueue(&mut l.b.db,doc,TIME+2*86400,600_000)}else{sync::create_supplier_payment_and_enqueue(&mut l.b.db,doc,TIME+2*86400,600_000)}.unwrap();
    l.sync_b();l.pull_a();
    assert_eq!(Lab::total(&l.a,customer),1_000_000);
    let at=|db:&Connection,t|reports::ageing_report(db,customer,t).unwrap().total;
    assert_eq!(at(&l.a.db,AS_OF+2*86400),Some(400_000));
    if customer {sync::cancel_customer_payment_and_enqueue(&mut l.b.db,payment,TIME+3*86400)}else{sync::cancel_supplier_payment_and_enqueue(&mut l.b.db,payment,TIME+3*86400)}.unwrap();
    l.sync_b();l.pull_a();
    assert_eq!(at(&l.a.db,AS_OF+2*86400),Some(400_000));
    assert_eq!(at(&l.a.db,AS_OF+3*86400),Some(1_000_000));
    let changes=l.a.db.total_changes();
    for day in 0..5 {
        let client=reports::ageing_report(&l.a.db,customer,AS_OF+day*86400).unwrap();
        let server=reports::ageing_report(&l.server.db,customer,AS_OF+day*86400).unwrap();
        assert_eq!(client.total,server.total);assert_eq!(client.status,"stale");
    }
    assert_eq!(l.a.db.total_changes(),changes,"reports cannot write history or caches");
    if customer {sales::cancel_sale(&mut l.b.db,doc,TIME+4*86400)}else{purchasing::cancel_purchase(&mut l.b.db,doc,TIME+4*86400)}.unwrap();
    l.sync_b();l.pull_a();
    assert_eq!(at(&l.a.db,AS_OF+3*86400),Some(1_000_000));
    let after=if customer {reports::customer_ageing(&l.a.db,AS_OF+4*86400)}else{reports::supplier_ageing(&l.a.db,AS_OF+4*86400)}.unwrap();
    assert_eq!(after.iter().map(|r|r.total).sum::<i64>(),0);
    assert_eq!(at(&l.a.db,AS_OF+4*86400),None,"cached zero is withheld, even after a valid cancellation");
}
#[test] fn customer_history_and_replay_after_pull(){history_and_replay(true)}
#[test] fn supplier_history_and_replay_after_pull(){history_and_replay(false)}

fn offline_and_pending(customer:bool) {
    let mut l=Lab::new(customer);
    let unpulled=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();
    assert_eq!(unpulled.status,"incomplete");assert_eq!(unpulled.total,None);assert!(unpulled.rows.is_empty());
    l.pull_a();let id=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap().snapshot_id.unwrap();
    l.debt_b(customer,TIME,1_000_000);l.sync_b();
    // Cached empty report must not present zero while B's debt is unknown on A.
    let cached=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(cached.status,"stale");assert_eq!(cached.total,None);
    let addr=l.listener.take().unwrap().addr; // dropping the listener is a real disconnect
    assert!(sync::sync_now(&mut l.a.db,addr).is_err());
    let failed=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(failed.total,None);assert_eq!(failed.snapshot_id.as_deref(),Some(id.as_str()));assert!(failed.reasons.iter().any(|r|r.contains("chưa hoàn tất")));
    l.import(customer);
    let held=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(held.status,"incomplete");assert_eq!(held.pending_openings,1);assert_eq!(held.total,None);assert!(held.reasons.iter().any(|r|r.contains("chờ đối soát")));
    // Restore the transport; a complete pull still cannot ACK a local-only import.
    l.listener=Some(sync::start_server("127.0.0.1:0".parse().unwrap(),l._dir.0.join("FAKE-SERVER.sqlite3")).unwrap());l.pull_a();
    let held=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(held.total,Some(1_000_000));assert_eq!(held.pending_openings,1);
    // Pending/conflicted outbox is disclosed separately from the server projection.
    sync::create_expense_and_enqueue(&mut l.a.db,ledgers::ExpenseInput{expense_type:"fuel".into(),expense_time:TIME,amount:10_000,memo:"Giả".into()}).unwrap();
    for status in ["pending","failed","conflict"] {
        l.a.db.execute("UPDATE sync_outbox SET status=?1",[status]).unwrap();
        let report=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(report.status,"incomplete");assert_eq!(report.total,Some(1_000_000));assert!(report.reasons.iter().any(|r|r.contains("1 phiếu")));
    }
}
#[test] fn customer_offline_pending_and_opening_status(){offline_and_pending(true)}
#[test] fn supplier_offline_pending_and_opening_status(){offline_and_pending(false)}

// Reply to real HTTP requests with captured, invented pages, including malformed
// or interrupted sequences. Requests are fully consumed before replying.
fn feed_pages(client:&mut Connection,pages:Vec<sync::PullPage>)->Result<sync::SyncStatus,String> {
    use std::io::{Read,Write};
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
    let thread=std::thread::spawn(move || {
        for page in pages {
            let (mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut request=Vec::new();loop {
                let mut byte=[0];stream.read_exact(&mut byte).unwrap();request.push(byte[0]);
                if request.ends_with(b"\r\n\r\n") {break;}
            }
            let header=String::from_utf8(request).unwrap();let len:usize=header.lines().find_map(|l|l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
            stream.read_exact(&mut vec![0;len]).unwrap();
            let body=serde_json::to_string(&page).unwrap();write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let result=sync::sync_now(client,addr);thread.join().unwrap();result
}

#[test] fn paging_is_atomic_and_rejects_incomplete_mixed_and_old_snapshots() {
    let mut l=Lab::new(false);l.debt_b(false,TIME,1_000_000);l.sync_b();l.pull_a();
    let before=reports::ageing_report(&l.a.db,false,AS_OF).unwrap().snapshot_id;
    for i in 0..160 {sales::save_customer(&l.server.db,None,&format!("FAKE-PAGED-{i}"),"Khách giả phân trang","retail").unwrap();}
    let pages=l.pages();assert!(pages.len()>2);
    // Old-schema requests remain compatible; no new row kinds leak to old clients.
    let mut old=l.request();old.ageing_version=None;
    let legacy=sync::apply_pull(&l.server.db,&old,TIME).unwrap();assert!(legacy.rows.iter().all(|r|r.get("ageing_snapshot").is_none() && r["kind"]!="ageing"));
    let pages=l.pages();
    for mode in ["interrupted","id","time","offset","truncated"] {
        let mut bad=pages.clone();
        match mode {
            "interrupted"=>{bad.truncate(1);},
            "id"=>{bad.truncate(2);bad[1].snapshot_id="FAKE-WRONG".into();},
            "time"=>{bad.truncate(2);bad[1].snapshot_at+=1;},
            "offset"=>{bad.truncate(1);bad[0].next_offset=Some(9999);},
            _=>{bad.truncate(1);bad[0].next_offset=None;},
        }
        assert!(feed_pages(&mut l.a.db,bad).is_err(),"{mode}");
        let report=reports::ageing_report(&l.a.db,false,AS_OF).unwrap();assert_eq!(report.snapshot_id,before);assert_eq!(report.total,Some(1_000_000));assert!(report.reasons.iter().any(|r|r.contains("chưa hoàn tất")));
    }
    // Server data added after page materialization cannot leak into later pages.
    let csv="source_id,code,amount,debt_date\nFAKE-SERVER-OPENING,FAKE-S,300000,2027-01-01\n";
    stocktake::import_legacy_csv(&mut l.server.db,"supplier_debts",csv,false,TIME).unwrap();
    feed_pages(&mut l.a.db,pages).unwrap();assert_eq!(Lab::total(&l.a,false),1_000_000);
    l.pull_a();assert_eq!(Lab::total(&l.a,false),1_300_000);
    // A valid older server may sync stock, but cannot claim debt completeness.
    let mut legacy=legacy;legacy.next_offset=None;
    feed_pages(&mut l.a.db,vec![legacy]).unwrap();
    let report=reports::ageing_report(&l.a.db,false,AS_OF).unwrap();assert_eq!(report.total,None);assert_eq!(report.status,"incomplete");
}

#[test] fn re_pairing_invalidates_the_previous_server_debt_snapshot() {
    let mut l=Lab::new(true);l.debt_b(true,TIME,1_000_000);l.sync_b();l.pull_a();
    assert_eq!(Lab::total(&l.a,true),1_000_000);
    let token=l.request().token;sync::store_paired_device(&l.a.db,&token,"Fixture director","director").unwrap();
    let report=reports::ageing_report(&l.a.db,true,AS_OF).unwrap();assert_eq!(report.total,None);assert!(report.snapshot_id.is_none());
}

#[test] fn restore_invalidates_debt_cache_until_another_complete_pull() {
    use wise_lib::backup;
    let mut l=Lab::new(false);l.debt_b(false,TIME,1_000_000);l.sync_b();l.pull_a();
    let backups=l._dir.0.join("backups");backup::configure(&l.a.db,backups.to_str().unwrap(),86400,3).unwrap();
    let saved=backup::backup_now(&l.a.db,TIME).unwrap();
    l.import(false); // Newly retained local-only history must survive recovery.
    backup::restore(&mut l.a.db,&saved.path,None,TIME+1).unwrap();
    let report=reports::ageing_report(&l.a.db,false,AS_OF).unwrap();assert_eq!(report.status,"incomplete");assert_eq!(report.total,None);assert_eq!(report.pending_openings,1);
    governance::set_current_user(&l.a.db,"Fixture director","director","FAKE-A",Some("2468")).unwrap();
    l.pull_a();let report=reports::ageing_report(&l.a.db,false,AS_OF).unwrap();assert_eq!(report.total,Some(1_000_000));assert_eq!(report.pending_openings,1);
}

#[test] fn server_openings_and_unknown_business_codes_are_included_after_pull() {
    let mut l=Lab::new(true);
    sales::save_customer(&l.server.db,None,"FAKE-REMOTE-ONLY","Khách giả chỉ ở máy chủ","retail").unwrap();
    for (kind,code) in [("customer_debts","FAKE-REMOTE-ONLY"),("supplier_debts","FAKE-S")] {
        let csv=format!("source_id,code,amount,debt_date\nFAKE-SERVER-OPENING,{code},300000,2027-01-01\n");
        stocktake::import_legacy_csv(&mut l.server.db,kind,&csv,false,TIME).unwrap();
    }
    l.pull_a();
    for customer in [true,false] {assert_eq!(Lab::total(&l.a,customer),300_000);let report=reports::ageing_report(&l.a.db,customer,AS_OF).unwrap();assert_eq!(report.pending_openings,0);assert_eq!(report.total,Some(300_000));}
    let rows=Lab::rows(&l.a,true).unwrap();assert_eq!(rows.iter().find(|r|r.code=="FAKE-REMOTE-ONLY").unwrap().total,300_000);
}

#[test] fn client_b_openings_remain_held_on_b_and_absent_from_a_and_server() {
    let mut l=Lab::new(true);
    for (customer,kind,code) in [(true,"customer_debts","FAKE-C"),(false,"supplier_debts","FAKE-S")] {
        let csv=format!("source_id,code,amount,debt_date\nFAKE-B-OPENING,{code},300000,2027-01-01\n");
        for _ in 0..2 {stocktake::import_legacy_csv(&mut l.b.db,kind,&csv,false,TIME).unwrap();}
        l.sync_b();l.pull_a();
        let b=reports::ageing_report(&l.b.db,customer,AS_OF).unwrap();assert_eq!(b.pending_openings,1);assert_eq!(b.status,"incomplete");assert_eq!(b.total,None);assert!(b.reasons.iter().any(|r|r.contains("chờ đối soát")));
        assert_eq!(Lab::total(&l.a,customer),0);assert_eq!(Lab::total(&l.server,customer),0);
    }
}
