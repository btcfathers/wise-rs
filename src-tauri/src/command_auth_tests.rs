//! Exercise the actual registered Tauri IPC handlers with invented fixtures.
use super::*;
use serde_json::{json, Value};
use tauri::{test::{mock_builder, mock_context, noop_assets, MockRuntime}, webview::InvokeRequest};

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

struct Fixture {
    view: tauri::WebviewWindow<MockRuntime>,
    app: tauri::App<MockRuntime>,
    dir: TempDir,
    intent_scopes: Mutex<std::collections::HashMap<String,String>>,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = TempDir(std::env::temp_dir().join(format!("wise-command-auth-{}-{n}", std::process::id())));
        fs::create_dir_all(&dir.0).unwrap();
        let db = open_database(dir.0.join("fixture.sqlite3")).unwrap();
        let app = mock_builder().manage(Database(Mutex::new(db)))
            .manage(Mutex::new(sync_server::ServerRuntime::default()))
            .invoke_handler(command_handler())
            .build(mock_context(noop_assets())).unwrap();
        let view = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        Self { view, app, dir, intent_scopes:Mutex::new(Default::default()) }
    }

    fn invoke(&self, command: &str, mut args: Value) -> Result<Value, Value> {
        static INTENT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
        if args.get("intentId").is_none(){args["intentId"]=json!(format!("FAKE-IPC-INTENT-{:08}",INTENT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));}
        if args.get("intentScope").is_none() {
            let id=args["intentId"].as_str().unwrap().to_string();
            let mut scopes=self.intent_scopes.lock().unwrap();
            let mut current=String::new(); self.db(|c|current=write_intent::current_scope(c).unwrap_or_default());
            args["intentScope"]=json!(scopes.entry(id).or_insert(current));
        }
        tauri::test::get_ipc_response(&self.view, InvokeRequest {
            cmd: command.into(), callback: tauri::ipc::CallbackFn(0), error: tauri::ipc::CallbackFn(1),
            url: if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(args), headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.into(),
        }).map(|body| body.deserialize().unwrap())
    }

    fn director(&self) {
        self.invoke("set_current_user", json!({"name":"Giám đốc giả","role":"director","machineId":"FAKE","pin":"2468"})).unwrap();
    }

    fn configure(&self) {
        self.invoke("configure_backup", json!({"directory":self.dir.0.join("backups"),"intervalSeconds":60,"retentionCount":7})).unwrap();
    }

    fn db(&self, f: impl FnOnce(&Connection)) {
        let state = self.app.state::<Database>();
        let db = state.0.lock().unwrap();
        f(&db);
    }

    fn locked_by_restore(&self) {
        self.director();
        self.configure();
        let backup = self.invoke("backup_now", json!({})).unwrap();
        self.invoke("restore_backup", json!({"backupPath":backup["path"]})).unwrap();
        assert_eq!(self.invoke("auth_status", json!({})).unwrap()["needs_login"], true);
    }
}

// Supply well-typed arguments so denial must come from authorization, never IPC decoding.
fn args(f: &Fixture) -> Value {
    let mut input = json!({"directory":f.dir.0.join("forbidden"),"backupPath":f.dir.0.join("missing.sqlite3"),
        "intentId":"FAKE-AUTH-INTENT-0001","id":1,"productId":1,"warehouseId":1,"groupId":1,"supplierId":1,"customerId":1,
        "saleId":1,"purchaseId":1,"openingEntryId":1,"paymentId":1,"requestId":1,
        "code":"FAKE","name":"Hàng giả","specification":"","barcode":null,"baseUnit":"cái",
        "defaultWarehouseId":1,"retired":true,"numerator":1,"denominator":1,"query":"",
        "documentTime":200,"paymentTime":200,"expenseTime":200,"saleTime":200,"decisionTime":200,
        "basis":"value","freight":0,"discount":0,"paid":0,"lines":[],"tier":"retail",
        "retail":100,"trade":100,"project":100,"role":"server","periodKey":"FAKE"});
    input.as_object_mut().unwrap().extend(json!({
        "args":{},"originalScope":"FAKE-OLD-SCOPE","command":"create_expense","note":"Invented review",
        "entry":{},"fromTs":100,"toTs":300,"from":100,"to":300,"asOf":300,"approve":true,
        "globalId":"FAKE:1","documentId":"FAKE:2","resolution":"apply","serial":"FAKE",
        "serverAddr":"127.0.0.1:0","deviceId":"FAKE","userName":"Giả","userRole":"director",
        "token":"invented-token","expenseType":"fuel","amount":100,"memo":"Giả",
        "kind":"products","csv":"code,name\nFAKE,Hàng giả\n","dryRun":true,"now":200,
        "machineId":"FAKE","newPin":"1357","reason":"Kiểm kê giả"}).as_object().unwrap().clone());
    input
}

fn registered_commands() -> Vec<&'static str> {
    include_str!("lib.rs").split("tauri::generate_handler![").nth(1).unwrap()
        .split(']').next().unwrap().split(',').map(str::trim).collect()
}

fn denied(f: &Fixture, command: &str, message: &str) {
    let result = f.invoke(command, args(f));
    assert!(result.is_err(), "{command} must reject this session");
    assert!(result.unwrap_err().as_str().unwrap().contains(message), "{command} must return the authorization reason");
}

fn all_business_denied(f: &Fixture, message: &str) {
    for command in registered_commands() {
        if !matches!(command, "auth_status" | "set_current_user" | "check_update_manifest") {
            denied(f, command, message);
        }
    }
    assert!(!f.dir.0.join("forbidden").exists());
    f.db(|db| {
        assert_eq!(db.query_row("SELECT count(*) FROM warehouses", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(db.query_row("SELECT count(*) FROM sync_state WHERE key='machine_role'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    });
    assert!(f.app.state::<Mutex<sync_server::ServerRuntime>>().lock().unwrap().status().listening_addr.is_none());
}

#[test]
fn command_auth_first_run_denies_every_business_command() {
    let f = Fixture::new();
    assert_eq!(f.invoke("auth_status", json!({})).unwrap()["setup_required"], true);
    all_business_denied(&f, "thiết lập");
}

#[test]
fn command_auth_manual_server_and_backup_matrix() {
    let mut bypasses = Vec::new();
    for session in ["signed_out", "accountant", "restore_locked"] {
        let f = Fixture::new();
        f.director();
        f.configure();
        match session {
            "signed_out" => f.db(|db| { db.execute("UPDATE local_session SET authenticated_user_id=NULL", []).unwrap(); }),
            "accountant" => { f.invoke("set_current_user", json!({"name":"Kế toán giả","role":"accountant","machineId":"FAKE"})).unwrap(); },
            _ => f.locked_by_restore(),
        }
        let mut failures = Vec::new();
        for command in ["start_sync_server", "backup_now", "configure_backup"] {
            let reason = if session == "accountant" { "Giám đốc" } else { "đăng nhập" };
            match f.invoke(command, args(&f)) {
                Err(error) if error.as_str().is_some_and(|s| s.contains(reason)) => {},
                _ => failures.push(command),
            }
        }
        if !failures.is_empty() {
            bypasses.push((session, failures));
            continue;
        }
        assert!(!f.dir.0.join("forbidden").exists());
        f.db(|db| {
            let expected = if session == "restore_locked" { 2 } else { 0 };
            assert_eq!(db.query_row("SELECT count(*) FROM backup_history", [], |r| r.get::<_, i64>(0)).unwrap(), expected);
            assert_eq!(db.query_row("SELECT count(*) FROM sync_state WHERE key='machine_role'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        });
    }
    assert!(bypasses.is_empty(), "commands must deny before side effects: {bypasses:?}");
}

#[test]
fn command_auth_signed_out_denies_every_business_command_even_with_stale_actor() {
    let f = Fixture::new();
    f.director();
    f.configure();
    f.db(|db| { db.execute("UPDATE local_session SET authenticated_user_id=NULL", []).unwrap(); });
    all_business_denied(&f, "đăng nhập");
}

#[test]
fn command_auth_restore_lock_denies_every_business_command_until_current_pin_login() {
    let f = Fixture::new();
    f.locked_by_restore();
    let history = f.invoke("backup_now", json!({}));
    assert!(history.is_err(), "restore-locked backup export must fail");
    all_business_denied(&f, "đăng nhập lại");
    assert!(f.invoke("set_current_user", json!({"name":"Giám đốc giả","role":"director","machineId":"FAKE","pin":"0000"})).is_err());
    denied(&f, "start_sync_server", "đăng nhập lại");
    f.director();
    assert!(f.invoke("list_sales", json!({})).is_ok());
    assert!(f.invoke("backup_now", json!({})).is_ok());
    assert!(f.invoke("start_sync_server", args(&f)).is_ok());
}

#[test]
fn command_auth_accountant_keeps_business_access_but_cannot_administer() {
    let f = Fixture::new();
    f.director();
    f.configure();
    f.invoke("set_current_user", json!({"name":"Kế toán giả","role":"accountant","machineId":"FAKE"})).unwrap();
    for command in ["start_sync_server", "configure_backup", "backup_now", "backup_status", "restore_backup",
        "create_pairing_code", "pair_device", "store_sync_pairing", "revoke_sync_device",
        "set_director_pin", "set_product_prices", "close_period", "reopen_period", "approve_cancellation"] {
        denied(&f, command, "Giám đốc");
    }
    for command in ["list_sales", "list_products", "list_prices", "profit_report", "list_audit_log"] {
        assert!(f.invoke(command, args(&f)).is_ok(), "accountant retains {command}");
    }
    f.invoke("save_warehouse", json!({"code":"FAKE-W","name":"Kho giả"})).unwrap();
    f.invoke("create_expense", json!({"expenseType":"fuel","expenseTime":200,"amount":100,"memo":"Giả"})).unwrap();
    assert!(!f.dir.0.join("forbidden").exists());
    f.db(|db| {
        assert_eq!(db.query_row("SELECT count(*) FROM backup_history", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(db.query_row("SELECT count(*) FROM sync_pairing", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    });
}

#[test]
fn command_auth_director_opens_and_exports_but_stale_or_locked_session_cannot_reopen() {
    let f = Fixture::new();
    f.director();
    f.configure();
    let backup = f.invoke("backup_now", json!({})).unwrap();
    assert!(PathBuf::from(backup["path"].as_str().unwrap()).is_file());
    let bound = f.invoke("start_sync_server", args(&f)).unwrap();
    let bound = bound.as_str().unwrap();
    assert!(std::net::TcpStream::connect(bound).is_ok());
    f.db(|db| { db.execute("UPDATE local_session SET authenticated_user_id=NULL", []).unwrap(); });
    assert!(f.invoke("start_sync_server", json!({"serverAddr":bound})).is_err(), "idempotent reopen still requires director");
    f.director();
    f.invoke("restore_backup", json!({"backupPath":backup["path"]})).unwrap();
    assert!(f.invoke("start_sync_server", json!({"serverAddr":bound})).is_err());
    // Saved configuration was approved by the director. Internal startup still
    // listens with the persisted restore lock, without opening an IPC bypass.
    let state = f.app.state::<Mutex<sync_server::ServerRuntime>>();
    *state.lock().unwrap() = sync_server::ServerRuntime::default();
    f.db(|db| {
        let runtime = setup_sync_server(db, PathBuf::from(db.path().unwrap()));
        assert_eq!(runtime.status().listening_addr.as_deref(), Some(bound));
        assert!(std::net::TcpStream::connect(bound).is_ok());
        assert!(governance::current_actor(db).is_err());
    });
}

#[test]
fn bank_loan_ipc_separates_forecast_accrual_and_payment() {
    let f = Fixture::new();
    f.director();
    for entry in [
        json!({"kind":"draw","contract":"DEMO","reference":"V1","at":100,"due":800,"principal":1000000,"bank":"Ngân hàng giả"}),
        json!({"kind":"plan","contract":"DEMO","reference":"L1","at":120,"due":600,"principal":100000,"interest":7000}),
        json!({"kind":"accrue","contract":"DEMO","reference":"A1","at":130,"interest":7000}),
        json!({"kind":"pay","contract":"DEMO","reference":"P1","at":140,"principal":100000,"interest":5000}),
    ] {
        f.invoke("post_loan",json!({"entry":entry})).unwrap();
    }
    let period=json!({"from":100,"to":150});
    let loan=f.invoke("loan_report",period.clone()).unwrap();
    assert_eq!(loan["principal"],900000);
    assert_eq!(loan["interest"],2000);
    assert_eq!(loan["expense"],7000);
    let result=f.invoke("profit_report",period).unwrap();
    assert_eq!(result["profit"],-7000);
    assert_eq!(result["interest_expense"],7000);
    assert_eq!(result["operating_expenses"],0);
}

#[path="p0_tests.rs"]
mod p0_tests;
