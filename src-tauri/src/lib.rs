use std::{fs, path::PathBuf};

pub mod cost;
pub mod write_intent;
pub mod catalog;
pub mod purchasing;
pub mod sales;
pub mod sync;
pub mod sync_server;
pub mod transfers;
pub mod ledgers;
pub mod loans;
pub mod reports;
pub mod governance;
pub mod stocktake;
pub mod backup;
pub mod updates;

use rusqlite::Connection;
use std::sync::Mutex;
use tauri::Manager;

struct Database(Mutex<Connection>);

fn database_path(app_data_dir: PathBuf) -> Result<PathBuf, String> {
    fs::create_dir_all(&app_data_dir).map_err(|error| error.to_string())?;
    Ok(app_data_dir.join("wise.sqlite3"))
}

fn open_database(path: PathBuf) -> Result<Connection, String> {
    let db = Connection::open(path).map_err(|error| error.to_string())?;
    governance::migrate(&db).map_err(|error| error.to_string())?;
    catalog::migrate(&db).map_err(|error| error.to_string())?;
    purchasing::migrate(&db).map_err(|error| error.to_string())?;
    sales::migrate(&db).map_err(|error| error.to_string())?;
    sync::migrate(&db).map_err(|error| error.to_string())?;
    transfers::migrate(&db).map_err(|error| error.to_string())?;
    ledgers::migrate(&db).map_err(|error| error.to_string())?;
    stocktake::migrate(&db).map_err(|error| error.to_string())?;
    backup::migrate(&db).map_err(|error| error.to_string())?;
    write_intent::migrate(&db).map_err(|error| error.to_string())?;
    Ok(db)
}

// Shared startup seam used by the desktop setup and restart regression.
fn setup_sync_server(db: &Connection, path: PathBuf) -> sync_server::ServerRuntime {
    sync_server::ServerRuntime::autostart(db, path)
}

#[cfg(test)]
mod item11_12_tests;

fn with_db<T>(state: &Database, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let db = state.0.lock().map_err(|error| error.to_string())?;
    governance::current_actor(&db).map_err(|error| error.to_string())?;
    f(&db).map_err(|error| error.to_string())
}
// Only authentication/bootstrap commands may run without an active session.
fn with_auth_db<T>(state: &Database, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let db = state.0.lock().map_err(|error| error.to_string())?;
    f(&db).map_err(|error| error.to_string())
}
fn with_director_db<T>(state: &Database, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    with_db(state, |db| { governance::require_director(db)?; f(db) })
}
fn with_db_mut<T>(state: &Database, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let mut db = state.0.lock().map_err(|error| error.to_string())?;
    governance::current_actor(&db).map_err(|error| error.to_string())?;
    f(&mut db).map_err(|error| error.to_string())
}


fn with_write<T: serde::Serialize>(state:&Database,id:&str,intent_scope:&str,command:&str,content:&serde_json::Value,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<serde_json::Value,String>{
    let mut db=state.0.lock().map_err(|e|e.to_string())?;
    governance::current_actor(&db).map_err(|e|e.to_string())?;
    write_intent::execute(&mut db,id,intent_scope,command,content,f)
}
#[tauri::command]
fn lookup_write_intent(db:tauri::State<'_,Database>,intent_id:String,intent_scope:String)->Result<Option<write_intent::Receipt>,String>{
    with_db(&db,|c|write_intent::lookup(c,&intent_id,&intent_scope))
}

// Recovery reads avoid schema migrations and do not use the write-replay authority.
#[tauri::command]
fn quarantine_write_intent(db:tauri::State<'_,Database>,intent_id:String,original_scope:String,command:String)->Result<bool,String>{
    let c=db.0.lock().map_err(|e|e.to_string())?;write_intent::quarantine(&c,&intent_id,&original_scope,&command).map_err(|e|e.to_string())
}
#[tauri::command]
fn recover_legacy_write_intent(db:tauri::State<'_,Database>,intent_id:String,original_scope:String,command:String,args:serde_json::Value,note:String)->Result<bool,String>{
    let c=db.0.lock().map_err(|e|e.to_string())?;write_intent::recover_legacy(&c,&intent_id,&original_scope,&command,&args,&note).map_err(|e|e.to_string())
}
#[tauri::command]
fn inspect_held_write_intent(db:tauri::State<'_,Database>,intent_id:String)->Result<write_intent::RecoveryStatus,String>{
    let c=db.0.lock().map_err(|e|e.to_string())?;write_intent::inspect_held(&c,&intent_id).map_err(|e|e.to_string())
}
#[tauri::command]
fn list_held_write_intents(db:tauri::State<'_,Database>)->Result<Vec<write_intent::RecoveryStatus>,String>{
    let c=db.0.lock().map_err(|e|e.to_string())?;write_intent::held_list(&c).map_err(|e|e.to_string())
}
#[tauri::command]
fn review_held_write_intent(db:tauri::State<'_,Database>,intent_id:String,note:String,acknowledge_uncertainty:Option<bool>)->Result<(),String>{
    let c=db.0.lock().map_err(|e|e.to_string())?;write_intent::review_held(&c,&intent_id,&note,acknowledge_uncertainty.unwrap_or(false)).map_err(|e|e.to_string())
}

#[tauri::command] fn configure_backup(db: tauri::State<'_,Database>, directory:String, interval_seconds:Option<i64>, retention_count:Option<i64>)->Result<backup::BackupSettings,String>{with_director_db(&db,|c|backup::configure(c,&directory,interval_seconds.unwrap_or(backup::DEFAULT_INTERVAL_SECONDS),retention_count.unwrap_or(backup::DEFAULT_RETENTION_COUNT)))}
#[tauri::command] fn backup_now(db: tauri::State<'_,Database>)->Result<backup::BackupArtifact,String>{with_director_db(&db,|c|backup::backup_now(c,backup::unix_now()))}
#[tauri::command] fn restore_backup(db: tauri::State<'_,Database>, backup_path:String, pre_restore_directory:Option<String>)->Result<backup::RestoreResult,String>{with_db_mut(&db,|c|backup::restore(c,&backup_path,pre_restore_directory.as_deref(),backup::unix_now()))}
#[tauri::command] fn backup_status(db: tauri::State<'_,Database>)->Result<backup::BackupStatus,String>{with_director_db(&db,backup::status)}
#[tauri::command] fn check_update_manifest(manifest_json:String)->Result<updates::UpdateCheck,String>{updates::check_manifest(env!("CARGO_PKG_VERSION"),sync::PROTOCOL_VERSION,&manifest_json)}

#[tauri::command] fn list_warehouses(db: tauri::State<'_, Database>) -> Result<Vec<catalog::Warehouse>, String> { with_db(&db, catalog::warehouses) }
#[tauri::command] fn save_warehouse(db: tauri::State<'_, Database>, id: Option<i64>, code: String, name: String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"code":code,"name":name}); with_write(&db,&intent_id,&intent_scope,"save_warehouse",&content, |c| catalog::save_warehouse(c,id,&code,&name)) }
#[tauri::command] fn retire_warehouse(db: tauri::State<'_, Database>, id: i64, retired: bool, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"retired":retired}); with_write(&db,&intent_id,&intent_scope,"retire_warehouse",&content, |c| catalog::retire_warehouse(c,id,retired)) }
#[tauri::command] fn delete_warehouse(db: tauri::State<'_, Database>, id: i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id}); with_write(&db,&intent_id,&intent_scope,"delete_warehouse",&content, |c| catalog::delete_warehouse(c,id)) }
#[tauri::command] fn list_groups(db: tauri::State<'_, Database>) -> Result<Vec<catalog::Group>, String> { with_db(&db, catalog::groups) }
#[tauri::command] fn save_group(db: tauri::State<'_, Database>, id: Option<i64>, name: String, default_warehouse_id: Option<i64>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"name":name,"default_warehouse_id":default_warehouse_id}); with_write(&db,&intent_id,&intent_scope,"save_group",&content, |c| catalog::save_group(c,id,&name,default_warehouse_id)) }
#[tauri::command] fn list_products(db: tauri::State<'_, Database>) -> Result<Vec<catalog::Product>, String> { with_db(&db, catalog::products) }
#[tauri::command] fn save_product(db: tauri::State<'_, Database>, id: Option<i64>, code: String, name: String, specification: String, barcode: Option<String>, group_id: Option<i64>, default_warehouse_id: Option<i64>, base_unit: Option<String>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"code":code,"name":name,"specification":specification,"barcode":barcode,"group_id":group_id,"default_warehouse_id":default_warehouse_id,"base_unit":base_unit}); with_write(&db,&intent_id,&intent_scope,"save_product",&content, |c| catalog::save_product(c,id,&code,&name,&specification,barcode.as_deref(),group_id,default_warehouse_id,base_unit.as_deref().unwrap_or(""))) }
#[tauri::command] fn retire_product(db: tauri::State<'_, Database>, id: i64, retired: bool, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"retired":retired}); with_write(&db,&intent_id,&intent_scope,"retire_product",&content, |c| catalog::set_product_retired(c,id,retired)) }
#[tauri::command] fn delete_group(db: tauri::State<'_, Database>, id: i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id}); with_write(&db,&intent_id,&intent_scope,"delete_group",&content, |c| catalog::delete_group(c,id)) }
#[tauri::command] fn delete_product(db: tauri::State<'_, Database>, id: i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id}); with_write(&db,&intent_id,&intent_scope,"delete_product",&content, |c| catalog::delete_product(c,id)) }
#[tauri::command] fn list_units(db: tauri::State<'_, Database>, product_id: i64) -> Result<Vec<catalog::Unit>, String> { with_db(&db, |c| catalog::units(c,product_id)) }
#[tauri::command] fn add_unit(db: tauri::State<'_, Database>, product_id: i64, name: String, numerator: i64, denominator: i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"product_id":product_id,"name":name,"numerator":numerator,"denominator":denominator}); with_write(&db,&intent_id,&intent_scope,"add_unit",&content, |c| catalog::add_unit(c,product_id,&name,numerator,denominator,false)) }
#[tauri::command] fn search_products(db: tauri::State<'_, Database>, query: String) -> Result<Vec<catalog::SearchResult>, String> { with_db(&db, |c| catalog::search(c,&query)) }
#[tauri::command] fn resolve_product_warehouse(db: tauri::State<'_, Database>, product_id: i64) -> Result<Option<i64>, String> { with_db(&db, |c| catalog::resolve_default(c,product_id)) }
#[tauri::command] fn list_suppliers(db: tauri::State<'_, Database>) -> Result<Vec<purchasing::Supplier>, String> { with_db(&db,purchasing::suppliers) }
#[tauri::command] fn save_supplier(db: tauri::State<'_, Database>, id: Option<i64>, code: String, name: String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"code":code,"name":name}); with_write(&db,&intent_id,&intent_scope,"save_supplier",&content,|c|purchasing::save_supplier(c,id,&code,&name)) }
#[tauri::command] fn list_purchases(db: tauri::State<'_, Database>) -> Result<Vec<purchasing::Purchase>, String> { with_db(&db,purchasing::purchases) }
#[tauri::command] fn create_purchase(db: tauri::State<'_, Database>, supplier_id:i64, document_time:i64, basis:String, freight:i64, discount:i64, paid:i64, lines:Vec<purchasing::PurchaseInputLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"supplier_id":supplier_id,"document_time":document_time,"basis":basis,"freight":freight,"discount":discount,"paid":paid,"lines":lines}); with_write(&db,&intent_id,&intent_scope,"create_purchase",&content,|c|sync::create_purchase_and_enqueue(c,supplier_id,document_time,&basis,freight,discount,paid,lines)) }
#[tauri::command] fn replace_purchase(db:tauri::State<'_,Database>,purchase_id:i64,supplier_id:i64,document_time:i64,basis:String,freight:i64,discount:i64,paid:i64,lines:Vec<purchasing::PurchaseInputLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"purchase_id":purchase_id,"supplier_id":supplier_id,"document_time":document_time,"basis":basis,"freight":freight,"discount":discount,"paid":paid,"lines":lines});with_write(&db,&intent_id,&intent_scope,"replace_purchase",&content,|c|sync::replace_purchase_and_enqueue(c,purchase_id,supplier_id,document_time,&basis,freight,discount,paid,lines))}
#[tauri::command] fn supplier_refund_receivable(db:tauri::State<'_,Database>,supplier_id:i64)->Result<i64,String>{with_db(&db,|c|ledgers::supplier_refund_receivable(c,supplier_id))}
#[tauri::command] fn list_sync_conflicts(db:tauri::State<'_,Database>)->Result<Vec<sync::SyncConflict>,String>{with_db(&db,sync::list_sync_conflicts)}
#[tauri::command] fn resolve_sync_conflict(db:tauri::State<'_,Database>,global_id:String,resolution:String,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"global_id":global_id,"resolution":resolution,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"resolve_sync_conflict",&content,|c|sync::resolve_sync_conflict(c,&global_id,&resolution,document_time))}
#[tauri::command] fn mark_sync_refund_paid(db:tauri::State<'_,Database>,global_id:String,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"global_id":global_id,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"mark_sync_refund_paid",&content,|c|sync::mark_sync_refund_paid(c,&global_id,document_time))}
#[tauri::command] fn cancel_purchase(db: tauri::State<'_, Database>, id:i64, document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"document_time":document_time}); with_write(&db,&intent_id,&intent_scope,"cancel_purchase",&content,|c|sync::cancel_purchase_and_enqueue(c,id,document_time)) }
#[tauri::command] fn list_customers(db: tauri::State<'_, Database>) -> Result<Vec<sales::Customer>,String> { with_db(&db,sales::customers) }
#[tauri::command] fn save_customer(db: tauri::State<'_, Database>,id:Option<i64>,code:String,name:String,kind:String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"code":code,"name":name,"kind":kind});with_write(&db,&intent_id,&intent_scope,"save_customer",&content,|c|sales::save_customer(c,id,&code,&name,&kind))}
#[tauri::command] fn list_prices(db:tauri::State<'_,Database>)->Result<Vec<sales::TierPrice>,String>{with_db(&db,sales::prices)}
#[tauri::command] fn set_product_prices(db:tauri::State<'_,Database>,product_id:i64,retail:i64,trade:i64,project:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"product_id":product_id,"retail":retail,"trade":trade,"project":project});with_write(&db,&intent_id,&intent_scope,"set_product_prices",&content,|c|sales::set_prices(c,product_id,retail,trade,project))}
#[tauri::command] fn set_current_user(db:tauri::State<'_,Database>,name:String,role:String,machine_id:String,pin:Option<String>)->Result<governance::Actor,String>{with_auth_db(&db,|c|governance::set_current_user(c,&name,&role,&machine_id,pin.as_deref()))}
#[tauri::command] fn set_director_pin(db:tauri::State<'_,Database>,name:String,machine_id:String,new_pin:String)->Result<(),String>{with_db(&db,|c|governance::set_director_pin(c,&name,&machine_id,&new_pin))}
#[tauri::command] fn current_user(db:tauri::State<'_,Database>)->Result<governance::Actor,String>{with_db(&db,governance::current_actor)}
#[tauri::command] fn auth_status(db:tauri::State<'_,Database>)->Result<governance::AuthStatus,String>{with_auth_db(&db,governance::auth_status)}
#[tauri::command] fn close_period(db:tauri::State<'_,Database>,period_key:String,from_ts:i64,to_ts:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"period_key":period_key,"from_ts":from_ts,"to_ts":to_ts});with_write(&db,&intent_id,&intent_scope,"close_period",&content,|c|governance::close_period(c,&period_key,from_ts,to_ts))}
#[tauri::command] fn reopen_period(db:tauri::State<'_,Database>,period_key:String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"period_key":period_key});with_write(&db,&intent_id,&intent_scope,"reopen_period",&content,|c|governance::reopen_period(c,&period_key))}
#[tauri::command] fn period_status(db:tauri::State<'_,Database>)->Result<serde_json::Value,String>{with_db(&db,governance::period_status)}
#[tauri::command] fn list_audit_log(db:tauri::State<'_,Database>)->Result<Vec<serde_json::Value>,String>{with_db(&db,governance::list_audit)}
#[tauri::command] fn list_cancellation_requests(db:tauri::State<'_,Database>)->Result<Vec<serde_json::Value>,String>{with_db(&db,governance::list_cancellation_requests)}
#[tauri::command] fn approve_cancellation(db:tauri::State<'_,Database>,request_id:i64,approve:bool,decision_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"request_id":request_id,"approve":approve,"decision_time":decision_time});with_write(&db,&intent_id,&intent_scope,"approve_cancellation",&content,|c|governance::decide_cancellation(c,request_id,approve,decision_time))}
#[tauri::command] fn list_sales(db:tauri::State<'_,Database>)->Result<Vec<sales::Sale>,String>{with_db(&db,sales::list_sales)}
#[tauri::command] fn create_sale(db:tauri::State<'_,Database>,customer_id:i64,tier:String,document_time:i64,discount:i64,paid:i64,lines:Vec<sales::SaleInputLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"customer_id":customer_id,"tier":tier,"document_time":document_time,"discount":discount,"paid":paid,"lines":lines});with_write(&db,&intent_id,&intent_scope,"create_sale",&content,|c|sync::create_sale_and_enqueue(c,customer_id,&tier,document_time,discount,paid,lines))}
#[tauri::command] fn cancel_sale(db:tauri::State<'_,Database>,id:i64,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"cancel_sale",&content,|c|sync::cancel_sale_and_enqueue(c,id,document_time))}
#[tauri::command] fn replace_sale(db:tauri::State<'_,Database>,sale_id:i64,customer_id:i64,tier:String,document_time:i64,discount:i64,paid:i64,lines:Vec<sales::SaleInputLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"sale_id":sale_id,"customer_id":customer_id,"tier":tier,"document_time":document_time,"discount":discount,"paid":paid,"lines":lines});with_write(&db,&intent_id,&intent_scope,"replace_sale",&content,|c|sync::replace_sale_and_enqueue(c,sale_id,customer_id,&tier,document_time,discount,paid,lines))}
#[tauri::command]
fn sync_status(db:tauri::State<'_,Database>,server:tauri::State<'_,Mutex<sync_server::ServerRuntime>>,role:String)->Result<sync::SyncStatus,String>{
    let mut status=with_db(&db,|c|sync::status(c,&role))?;
    status.server=Some(server.lock().map_err(|e|e.to_string())?.status());
    Ok(status)
}
#[tauri::command] fn negative_stock_list(db:tauri::State<'_,Database>)->Result<Vec<sync::NegativeStock>,String>{with_db(&db,sync::negative_stock)}
#[tauri::command] fn confirm_cross_warehouse(db:tauri::State<'_,Database>,global_id:String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"global_id":global_id});with_write(&db,&intent_id,&intent_scope,"confirm_cross_warehouse",&content,|c|sync::confirm_warehouse(c,&global_id))}
#[tauri::command] fn sync_now_command(db:tauri::State<'_,Database>,server_addr:String)->Result<sync::SyncStatus,String>{let addr:std::net::SocketAddr=server_addr.trim().parse().map_err(|_|"Địa chỉ máy chủ không hợp lệ; hãy nhập dạng IP:cổng trên mạng Tailscale.".to_string())?;with_db_mut(&db,|c|sync::sync_now(c,addr).map_err(rusqlite::Error::InvalidParameterName))}
#[tauri::command]
fn start_sync_server(db:tauri::State<'_,Database>,server:tauri::State<'_,Mutex<sync_server::ServerRuntime>>,server_addr:String)->Result<String,String>{
    let db=db.0.lock().map_err(|e|e.to_string())?;
    governance::require_director(&db).map_err(|e|e.to_string())?;
    let path=PathBuf::from(db.path().ok_or("Không tìm thấy cơ sở dữ liệu cục bộ.")?);
    server.lock().map_err(|e|e.to_string())?.start(&db,path,&server_addr)
}
#[tauri::command] fn create_pairing_code(db:tauri::State<'_,Database>)->Result<String,String>{with_director_db(&db,|c|sync::create_pairing_code(c,sync::unix_now()))}
#[tauri::command] fn pair_device(db:tauri::State<'_,Database>,code:String,device_id:String,user_name:String,user_role:String)->Result<String,String>{with_director_db(&db,|c|sync::pair_device(c,&code,&device_id,&user_name,&user_role,sync::unix_now()))}
#[tauri::command] fn store_sync_pairing(db:tauri::State<'_,Database>,token:String,user_name:String,user_role:String)->Result<(),String>{with_director_db(&db,|c|sync::store_paired_device(c,&token,&user_name,&user_role))}
#[tauri::command] fn revoke_sync_device(db:tauri::State<'_,Database>,device_id:String)->Result<(),String>{with_director_db(&db,|c|sync::revoke_device(c,&device_id))}
#[tauri::command] fn list_transfers(db:tauri::State<'_,Database>)->Result<Vec<transfers::Transfer>,String>{with_db(&db,transfers::list_transfers)}
#[tauri::command] fn cancel_transfer(db:tauri::State<'_,Database>,id:i64,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"cancel_transfer",&content,|c|sync::cancel_transfer_and_enqueue(c,id,document_time))}
#[tauri::command] fn lookup_warranty_serial(db:tauri::State<'_,Database>,serial:String)->Result<Option<transfers::WarrantySerial>,String>{with_db(&db,|c|transfers::lookup_serial(c,&serial))}
#[tauri::command] fn create_transfer(db:tauri::State<'_,Database>,document_time:i64,freight:i64,lines:Vec<transfers::TransferLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"document_time":document_time,"freight":freight,"lines":lines});with_write(&db,&intent_id,&intent_scope,"create_transfer",&content,|c|sync::create_transfer_and_enqueue(c,document_time,freight,lines))}
#[tauri::command] fn confirm_transfer_receipt(db:tauri::State<'_,Database>,id:i64,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"confirm_transfer_receipt",&content,|c|sync::confirm_transfer_receipt_and_enqueue(c,id,document_time))}
#[tauri::command] fn create_return(db:tauri::State<'_,Database>,document_time:i64,customer_id:Option<i64>,kind:String,lines:Vec<transfers::ReturnLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"document_time":document_time,"customer_id":customer_id,"kind":kind,"lines":lines});with_write(&db,&intent_id,&intent_scope,"create_return",&content,|c|sync::create_return_and_enqueue(c,document_time,customer_id,&kind,lines))}
#[tauri::command] fn register_warranty_serial(db:tauri::State<'_,Database>,serial:String,product_id:i64,warehouse_id:i64,document_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"serial":serial,"product_id":product_id,"warehouse_id":warehouse_id,"document_time":document_time});with_write(&db,&intent_id,&intent_scope,"register_warranty_serial",&content,|c|transfers::register_serial(c,&serial,product_id,warehouse_id,document_time))}
#[tauri::command] fn sell_warranty_serial(db:tauri::State<'_,Database>,serial:String,sale_id:i64,customer_id:i64,sale_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"serial":serial,"sale_id":sale_id,"customer_id":customer_id,"sale_time":sale_time});with_write(&db,&intent_id,&intent_scope,"sell_warranty_serial",&content,|c|transfers::sell_serial(c,&serial,sale_id,customer_id,sale_time))}
#[tauri::command] fn create_customer_payment(db:tauri::State<'_,Database>,sale_id:i64,payment_time:i64,amount:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"sale_id":sale_id,"payment_time":payment_time,"amount":amount});with_write(&db,&intent_id,&intent_scope,"create_customer_payment",&content,|c|sync::create_customer_payment_and_enqueue(c,sale_id,payment_time,amount))}
#[tauri::command] fn create_supplier_payment(db:tauri::State<'_,Database>,purchase_id:i64,payment_time:i64,amount:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"purchase_id":purchase_id,"payment_time":payment_time,"amount":amount});with_write(&db,&intent_id,&intent_scope,"create_supplier_payment",&content,|c|sync::create_supplier_payment_and_enqueue(c,purchase_id,payment_time,amount))}
#[tauri::command]
fn list_customer_opening_debts(db:tauri::State<'_,Database>,customer_id:i64)->Result<Vec<ledgers::OpeningDebt>,String>{with_db(&db,|c|ledgers::list_customer_opening_debts(c,customer_id))}
#[tauri::command]
fn list_supplier_opening_debts(db:tauri::State<'_,Database>,supplier_id:i64)->Result<Vec<ledgers::OpeningDebt>,String>{with_db(&db,|c|ledgers::list_supplier_opening_debts(c,supplier_id))}
#[tauri::command]
fn create_customer_opening_payment(db:tauri::State<'_,Database>,opening_entry_id:i64,payment_time:i64,amount:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"opening_entry_id":opening_entry_id,"payment_time":payment_time,"amount":amount});
    with_write(&db,&intent_id,&intent_scope,"create_customer_opening_payment",&content,|c|{
        let tx=write_intent::scope(c)?;
        let (global_id,_,_)=sync::next_identity(&tx,payment_time)?;
        let id=ledgers::create_opening_payment_tx(&tx,true,&global_id,opening_entry_id,payment_time,amount)?;
        tx.commit()?; Ok(id)
    })
}
#[tauri::command]
fn create_supplier_opening_payment(db:tauri::State<'_,Database>,opening_entry_id:i64,payment_time:i64,amount:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"opening_entry_id":opening_entry_id,"payment_time":payment_time,"amount":amount});
    with_write(&db,&intent_id,&intent_scope,"create_supplier_opening_payment",&content,|c|{
        let tx=write_intent::scope(c)?;
        let (global_id,_,_)=sync::next_identity(&tx,payment_time)?;
        let id=ledgers::create_opening_payment_tx(&tx,false,&global_id,opening_entry_id,payment_time,amount)?;
        tx.commit()?; Ok(id)
    })
}
#[tauri::command]
fn cancel_customer_opening_payment(db:tauri::State<'_,Database>,payment_id:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"payment_id":payment_id});with_write(&db,&intent_id,&intent_scope,"cancel_customer_opening_payment",&content,|c|ledgers::cancel_customer_opening_payment(c,payment_id))}
#[tauri::command]
fn cancel_supplier_opening_payment(db:tauri::State<'_,Database>,payment_id:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"payment_id":payment_id});with_write(&db,&intent_id,&intent_scope,"cancel_supplier_opening_payment",&content,|c|ledgers::cancel_supplier_opening_payment(c,payment_id))}
#[tauri::command] fn create_expense(db:tauri::State<'_,Database>,expense_type:String,expense_time:i64,amount:i64,memo:String, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"expense_type":expense_type,"expense_time":expense_time,"amount":amount,"memo":memo});with_write(&db,&intent_id,&intent_scope,"create_expense",&content,|c|sync::create_expense_and_enqueue(c,ledgers::ExpenseInput{expense_type,expense_time,amount,memo}))}
#[tauri::command] fn cancel_customer_payment(db:tauri::State<'_,Database>,id:i64,payment_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"payment_time":payment_time});with_write(&db,&intent_id,&intent_scope,"cancel_customer_payment",&content,|c|sync::cancel_customer_payment_and_enqueue(c,id,payment_time))}
#[tauri::command] fn cancel_supplier_payment(db:tauri::State<'_,Database>,id:i64,payment_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"payment_time":payment_time});with_write(&db,&intent_id,&intent_scope,"cancel_supplier_payment",&content,|c|sync::cancel_supplier_payment_and_enqueue(c,id,payment_time))}
#[tauri::command] fn cancel_expense(db:tauri::State<'_,Database>,id:i64,expense_time:i64, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"id":id,"expense_time":expense_time});with_write(&db,&intent_id,&intent_scope,"cancel_expense",&content,|c|sync::cancel_expense_and_enqueue(c,id,expense_time))}
#[tauri::command] fn profit_for_period(db:tauri::State<'_,Database>,from:i64,to:i64)->Result<ledgers::Profit,String>{with_db(&db,|c|ledgers::profit_for_period(c,from,to))}
#[tauri::command] fn customer_ageing(db:tauri::State<'_,Database>,customer_id:i64,as_of:i64)->Result<Vec<ledgers::AgeingBucket>,String>{with_db(&db,|c|ledgers::customer_ageing(c,customer_id,as_of))}
#[tauri::command] fn customer_refund_payable(db:tauri::State<'_,Database>,customer_id:i64)->Result<i64,String>{with_db(&db,|c|ledgers::customer_refund_payable(c,customer_id))}
#[tauri::command] fn supplier_ageing(db:tauri::State<'_,Database>,supplier_id:i64,as_of:i64)->Result<Vec<ledgers::AgeingBucket>,String>{with_db(&db,|c|ledgers::supplier_ageing(c,supplier_id,as_of))}
#[tauri::command] fn create_stocktake(db:tauri::State<'_,Database>,document_id:String,kind:String,document_time:i64,reason:String,lines:Vec<stocktake::StocktakeLine>, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"document_id":document_id,"kind":kind,"document_time":document_time,"reason":reason,"lines":lines});with_write(&db,&intent_id,&intent_scope,"create_stocktake",&content,|c|sync::create_stocktake_and_enqueue(c,&document_id,&kind,document_time,&reason,lines))}
#[tauri::command]
fn import_legacy_csv(db:tauri::State<'_,Database>,kind:String,csv:String,dry_run:bool,now:i64,intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{
    if dry_run {
        let c=db.0.lock().map_err(|e|e.to_string())?;
        // Do not run migrations or open a write-intent transaction during preview.
        governance::authenticated_actor(&c).map_err(|e|e.to_string())?;
        let previous:bool=c.query_row("PRAGMA query_only",[],|r|r.get(0)).map_err(|e|e.to_string())?;
        c.pragma_update(None,"query_only",true).map_err(|e|e.to_string())?;
        let result=stocktake::import_legacy_csv(&c,&kind,&csv,true,now);
        c.pragma_update(None,"query_only",previous).map_err(|e|e.to_string())?;
        return result.map_err(|e|e.to_string()).and_then(|v|serde_json::to_value(v).map_err(|e|e.to_string()));
    }
    let content=serde_json::json!({"kind":kind,"csv":csv,"dry_run":false,"now":now});
    with_write(&db,&intent_id,&intent_scope,"import_legacy_csv",&content,|c|stocktake::import_legacy_csv(c,&kind,&csv,false,now))
}
#[tauri::command] fn total_warehouse_report(db:tauri::State<'_,Database>,warehouse_id:Option<i64>,group_id:Option<i64>,as_of:i64)->Result<Vec<reports::StockRow>,String>{with_db(&db,|c|reports::total_warehouse(c,warehouse_id,group_id,as_of))}
#[tauri::command] fn revenue_by_product_report(db:tauri::State<'_,Database>,from:i64,to:i64)->Result<Vec<reports::RevenueRow>,String>{with_db(&db,|c|reports::revenue_by_product(c,from,to))}
#[tauri::command] fn revenue_by_industry_report(db:tauri::State<'_,Database>,from:i64,to:i64)->Result<Vec<reports::RevenueRow>,String>{with_db(&db,|c|reports::revenue_by_industry(c,from,to))}
#[tauri::command] fn profit_report(db:tauri::State<'_,Database>,from:i64,to:i64)->Result<ledgers::Profit,String>{with_db(&db,|c|reports::profit(c,from,to))}
#[tauri::command] fn stock_movement_report(db:tauri::State<'_,Database>,from:i64,to:i64,warehouse_id:Option<i64>,group_id:Option<i64>)->Result<Vec<reports::MovementRow>,String>{with_db(&db,|c|reports::stock_movement(c,from,to,warehouse_id,group_id))}
#[tauri::command] fn customer_ageing_report(db:tauri::State<'_,Database>,as_of:i64)->Result<reports::AgeingReport,String>{with_db(&db,|c|reports::ageing_report(c,true,as_of))}
#[tauri::command] fn supplier_ageing_report(db:tauri::State<'_,Database>,as_of:i64)->Result<reports::AgeingReport,String>{with_db(&db,|c|reports::ageing_report(c,false,as_of))}

#[tauri::command]
fn loan_report(db: tauri::State<'_, Database>, from:i64, to:i64) -> Result<serde_json::Value,String> {
    with_db(&db, |c| loans::report(c,from,to))
}
#[tauri::command]
fn post_loan(db: tauri::State<'_, Database>, entry:loans::Entry, intent_id:String,intent_scope:String)->Result<serde_json::Value,String>{let content=serde_json::json!({"entry":entry});
    with_write(&db,&intent_id,&intent_scope,"post_loan",&content, |c| loans::post(c,entry))
}

// Use the same command registry for the desktop and IPC authorization regressions.
fn command_handler<R: tauri::Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![recover_legacy_write_intent,quarantine_write_intent,inspect_held_write_intent,list_held_write_intents,review_held_write_intent,lookup_write_intent,loan_report,post_loan,list_warehouses,save_warehouse,retire_warehouse,delete_warehouse,list_groups,save_group,delete_group,list_products,save_product,retire_product,delete_product,list_units,add_unit,search_products,resolve_product_warehouse,list_suppliers,save_supplier,list_purchases,create_purchase,cancel_purchase,replace_purchase,list_sync_conflicts,supplier_refund_receivable,resolve_sync_conflict,mark_sync_refund_paid,list_customers,save_customer,list_prices,set_product_prices,set_current_user,set_director_pin,current_user,auth_status,close_period,reopen_period,period_status,list_audit_log,list_cancellation_requests,approve_cancellation,list_sales,create_sale,cancel_sale,replace_sale,sync_status,negative_stock_list,confirm_cross_warehouse,sync_now_command,start_sync_server,create_pairing_code,pair_device,store_sync_pairing,revoke_sync_device,list_transfers,confirm_transfer_receipt,cancel_transfer,lookup_warranty_serial,create_transfer,create_return,register_warranty_serial,sell_warranty_serial,create_customer_payment,create_supplier_payment,list_customer_opening_debts,list_supplier_opening_debts,create_customer_opening_payment,create_supplier_opening_payment,cancel_customer_opening_payment,cancel_supplier_opening_payment,create_expense,cancel_customer_payment,cancel_supplier_payment,cancel_expense,profit_for_period,customer_ageing,customer_refund_payable,supplier_ageing,total_warehouse_report,revenue_by_product_report,revenue_by_industry_report,profit_report,stock_movement_report,customer_ageing_report,supplier_ageing_report,create_stocktake,import_legacy_csv,configure_backup,backup_now,restore_backup,backup_status,check_update_manifest]
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let path = database_path(app_data_dir).map_err(std::io::Error::other)?;
            let db = open_database(path.clone()).map_err(std::io::Error::other)?;
            app.manage(Mutex::new(setup_sync_server(&db, path)));
            app.manage(Database(Mutex::new(db)));
            backup::spawn_scheduler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(command_handler())
        .run(tauri::generate_context!())
        .expect("failed to run WISE");
}

#[cfg(test)]
mod item5_tests;

#[cfg(test)]
mod item7_tests;

#[cfg(test)]
mod command_auth_tests;
