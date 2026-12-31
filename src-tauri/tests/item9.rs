//! Invented local identities only; acceptance item 9 authentication regressions.
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use wise_lib::governance as g;

fn fresh() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    g::migrate(&db).unwrap();
    db
}

fn hash(db: &Connection) -> Vec<u8> {
    db.query_row("SELECT director_pin_hash FROM app_users WHERE role='director'", [], |r| r.get(0)).unwrap()
}

#[test]
fn item9_fresh_migrations_never_create_a_director_or_actor() {
    let mut db = fresh();
    g::migrate(&db).unwrap();
    let tx = db.transaction().unwrap();
    g::migrate_tx(&tx).unwrap();
    tx.commit().unwrap();
    assert!(g::current_actor(&db).is_err(), "fresh install must require explicit setup");
    assert_eq!(db.query_row("SELECT count(*) FROM app_users", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(db.query_row("SELECT count(*) FROM current_user", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn item9_first_run_blocks_director_actions_until_pin_setup() {
    let mut db = fresh();
    let err = g::close_period(&db, "FAKE-PERIOD", 1, 10).unwrap_err().to_string();
    assert!(err.contains("thiết lập") && err.contains("lần đầu"), "must explain first-run setup");
    let tx = db.transaction().unwrap();
    assert!(g::require_director_tx(&tx).is_err());
    tx.rollback().unwrap();
    assert!(g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", None).is_err());
    assert!(g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("")).is_err());
    g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
    g::close_period(&db, "FAKE-PERIOD", 1, 10).unwrap();
    g::set_current_user(&db, "Kế toán giả", "accountant", "FAKE", None).unwrap();
    assert!(g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("0000")).is_err());
    assert_eq!(g::current_actor(&db).unwrap().role, "accountant");
    assert_eq!(db.query_row("SELECT count(*) FROM audit_log WHERE action='failed_director_auth'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
    assert!(g::require_director(&db).is_ok());
}

#[test]
fn item9_new_pin_is_argon2id_phc_with_explicit_parameters() {
    let db = fresh();
    g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
    let encoded = String::from_utf8(hash(&db)).expect("PIN hash must be a PHC string");
    assert!(encoded.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
    assert_eq!(encoded.split('$').count(), 6);
    assert!(!serde_json::to_string(&g::list_audit(&db).unwrap()).unwrap().contains("2468"));
}

fn legacy_pinless() -> Connection {
    let db = fresh();
    // Model the previous migration without deleting any profile or history.
    db.execute("INSERT OR IGNORE INTO app_users(name,role,machine_id,created_at) VALUES('Local director','director','local',1)", []).unwrap();
    db.execute("INSERT OR REPLACE INTO current_user SELECT 1,id FROM app_users WHERE name='Local director'", []).unwrap();
    db.execute("INSERT INTO audit_log(actor_user_id,actor_name,actor_role,machine_id,action,object_type,object_id) SELECT id,name,role,machine_id,'invented_history','fixture','FAKE' FROM app_users WHERE name='Local director'", []).unwrap();
    db
}

#[test]
fn item9_legacy_pinless_profile_requires_setup_and_keeps_history() {
    let db = legacy_pinless();
    let err = g::require_director(&db).unwrap_err().to_string();
    assert!(err.contains("thiết lập") && err.contains("lần đầu"));
    let id: i64 = db.query_row("SELECT app_user_id FROM current_user", [], |r| r.get(0)).unwrap();
    assert!(g::set_current_user(&db, "Local director", "director", "local", None).is_err());
    g::set_current_user(&db, "Local director", "director", "local", Some("2468")).unwrap();
    assert_eq!(g::require_director(&db).unwrap().id, id);
    assert_eq!(db.query_row("SELECT count(*) FROM audit_log WHERE action='invented_history'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(hash(&db).starts_with(b"$argon2id$"));
}

#[test]
fn item9_legacy_sha_pin_rehashes_only_after_successful_login() {
    let db = legacy_pinless();
    let salt = vec![7u8; 16];
    let mut sha = Sha256::new();
    sha.update(&salt);
    sha.update(b"2468");
    let old_hash = sha.finalize().to_vec();
    db.execute("UPDATE app_users SET director_pin_hash=?1,director_pin_salt=?2", params![old_hash, salt]).unwrap();
    db.execute("UPDATE local_session SET needs_login=1", []).unwrap();
    assert!(g::set_current_user(&db, "Local director", "director", "local", Some("0000")).is_err());
    assert_eq!(hash(&db), old_hash);
    assert!(g::current_actor(&db).is_err());
    g::set_current_user(&db, "Local director", "director", "local", Some("2468")).unwrap();
    let upgraded = hash(&db);
    assert!(upgraded.starts_with(b"$argon2id$"));
    g::set_current_user(&db, "Local director", "director", "local", Some("2468")).unwrap();
    assert_eq!(hash(&db), upgraded, "Argon2 login must not downgrade or unnecessarily rewrite the hash");
}

#[test]
fn item9_restore_locked_pinless_profile_cannot_bootstrap_or_create_director() {
    let db = legacy_pinless();
    db.execute("UPDATE local_session SET needs_login=1", []).unwrap();
    assert!(g::set_current_user(&db, "Local director", "director", "local", Some("2468")).is_err());
    assert!(g::set_current_user(&db, "Giám đốc mới giả", "director", "FAKE", Some("2468")).is_err());
    assert!(g::set_director_pin(&db, "Local director", "local", "2468").is_err());
    assert!(g::current_actor(&db).is_err());
    assert!(db.query_row("SELECT director_pin_hash IS NULL FROM app_users WHERE name='Local director'", [], |r| r.get::<_, bool>(0)).unwrap());
}

#[test]
fn item9_first_profile_must_be_director_and_failed_setup_is_atomic() {
    let db = fresh();
    assert!(g::set_current_user(&db, "Kế toán giả", "accountant", "FAKE", None).is_err());
    db.execute_batch("CREATE TRIGGER fake_setup_failure BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'invented failure'); END;").unwrap();
    assert!(g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).is_err());
    for table in ["app_users", "current_user", "audit_log"] {
        assert_eq!(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
    assert!(g::auth_status(&db).unwrap().setup_required);
}

#[test]
fn item9_salts_are_random_and_phc_parameters_are_verifiable() {
    use argon2::{password_hash::{PasswordHash, PasswordVerifier}, Argon2};
    let a = fresh(); let b = fresh();
    for db in [&a, &b] { g::set_current_user(db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap(); }
    assert_ne!(hash(&a), hash(&b));
    let encoded = String::from_utf8(hash(&a)).unwrap();
    let parsed = PasswordHash::new(&encoded).unwrap();
    assert_eq!(parsed.hash.unwrap().len(), 32);
    let mut salt = [0; 64];
    assert_eq!(parsed.salt.unwrap().decode_b64(&mut salt).unwrap().len(), 16);
    assert!(Argon2::default().verify_password(b"2468", &parsed).is_ok());
    assert!(Argon2::default().verify_password(b"0000", &parsed).is_err());
    assert!(a.query_row("SELECT director_pin_salt IS NULL FROM app_users", [], |r| r.get::<_, bool>(0)).unwrap());
}

fn old_session_schema(db: &Connection) {
    db.execute_batch("DROP TABLE local_session;
        CREATE TABLE local_session(id INTEGER PRIMARY KEY CHECK(id=1),needs_login INTEGER NOT NULL CHECK(needs_login IN(0,1)));
        INSERT INTO local_session VALUES(1,0);").unwrap();
}

#[test]
fn item9_migrates_old_sessions_without_authenticating_pinless_director() {
    let db = legacy_pinless();
    // Another configured profile must not authenticate the old default director.
    db.execute("INSERT INTO app_users(name,role,machine_id,created_at,director_pin_hash) VALUES('Giám đốc khác giả','director','FAKE',1,?1)", [vec![1u8;32]]).unwrap();
    old_session_schema(&db);
    g::migrate(&db).unwrap();
    assert!(g::current_actor(&db).is_err());
    assert!(g::close_period(&db, "FAKE-PERIOD", 1, 10).is_err());
    assert!(g::set_current_user(&db, "Local director", "director", "local", Some("2468")).is_err());
    assert!(g::set_director_pin(&db, "Local director", "local", "2468").is_err());
    assert_eq!(db.query_row("SELECT count(*) FROM app_users", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
}

#[test]
fn item9_migrates_valid_old_sessions_and_keeps_accountant_behavior() {
    let db = fresh();
    g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
    old_session_schema(&db);
    g::migrate(&db).unwrap();
    assert!(g::require_director(&db).is_ok());
    g::set_current_user(&db, "Kế toán giả", "accountant", "FAKE", None).unwrap();
    old_session_schema(&db);
    g::migrate(&db).unwrap();
    assert_eq!(g::current_actor(&db).unwrap().role, "accountant");
    assert!(g::require_director(&db).is_err());
    assert!(g::set_current_user(&db, "Giám đốc mới giả", "director", "FAKE", Some("2468")).is_err());
    assert!(g::set_director_pin(&db, "Giám đốc giả", "FAKE", "1357").is_err());
}

#[test]
fn item9_malformed_argon2_never_falls_back_and_inactive_profile_cannot_reopen_setup() {
    let db = fresh();
    let actor = g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
    db.execute("UPDATE app_users SET director_pin_hash=?1 WHERE id=?2", params![b"$argon2id$malformed record is never legacy".to_vec(), actor.id]).unwrap();
    db.execute("UPDATE local_session SET needs_login=1", []).unwrap();
    let bad_hash = hash(&db);
    assert!(g::set_current_user(&db, "Giám đốc giả", "director", "FAKE", Some("2468")).is_err());
    assert_eq!(hash(&db), bad_hash);
    db.execute("UPDATE app_users SET active=0", []).unwrap();
    db.execute("UPDATE local_session SET needs_login=0", []).unwrap();
    assert!(!g::auth_status(&db).unwrap().setup_required);
    assert!(g::set_current_user(&db, "Giám đốc mới giả", "director", "FAKE", Some("2468")).is_err());
}
