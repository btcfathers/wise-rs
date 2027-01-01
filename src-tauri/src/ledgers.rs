use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct AgeingBucket { pub label: String, pub amount: i64 }
#[derive(Clone, Debug, Serialize)]
pub struct Profit { pub revenue:i64, pub returns:i64, pub cost_of_goods:i64, pub expenses:i64, pub interest_expense:i64, pub operating_expenses:i64, pub profit:i64 }
#[derive(Clone, Debug, Deserialize)]
pub struct ExpenseInput { pub expense_type:String, pub expense_time:i64, pub amount:i64, pub memo:String }

#[derive(Clone, Debug, Serialize)]
pub struct OpeningDebt {
    pub id: i64,
    pub party_id: i64,
    pub source_id: Option<String>,
    pub debt_time: Option<i64>,
    pub amount: i64,
    pub remaining: i64,
}

// Both migration entry points create opening tables before invoking this upgrade.
pub(crate) fn migrate_opening_debts(db: &Connection) -> rusqlite::Result<()> {
    for party in ["customer", "supplier"] {
        let table = format!("{party}_opening_entries");
        let columns = db.prepare(&format!("PRAGMA table_info({table})"))?
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (column, sql_type) in [("source_id", "TEXT"), ("debt_time", "INTEGER")] {
            if !columns.iter().any(|c| c == column) {
                db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {sql_type};"))?;
            }
        }
        // SQL identifiers below come only from the fixed customer/supplier loop.
        db.execute_batch(&format!("
            CREATE UNIQUE INDEX IF NOT EXISTS {party}_opening_source_idx
                ON {table}(source_id) WHERE source_id IS NOT NULL;
            CREATE TABLE IF NOT EXISTS {party}_opening_payments(
                id INTEGER PRIMARY KEY, global_id TEXT NOT NULL UNIQUE,
                opening_entry_id INTEGER NOT NULL REFERENCES {table}(id) ON DELETE RESTRICT,
                {party}_id INTEGER NOT NULL REFERENCES {party}s(id) ON DELETE RESTRICT,
                payment_time INTEGER NOT NULL, amount INTEGER NOT NULL CHECK(amount>0),
                status TEXT NOT NULL CHECK(status IN('posted','cancelled'))
            );
            CREATE TABLE IF NOT EXISTS {party}_opening_payment_entries(
                id INTEGER PRIMARY KEY,
                payment_id INTEGER NOT NULL REFERENCES {party}_opening_payments(id) ON DELETE RESTRICT,
                opening_entry_id INTEGER NOT NULL REFERENCES {table}(id) ON DELETE RESTRICT,
                {party}_id INTEGER NOT NULL REFERENCES {party}s(id) ON DELETE RESTRICT,
                amount INTEGER NOT NULL,
                kind TEXT NOT NULL CHECK(kind IN('payment','reversal')),
                CHECK((kind='payment' AND amount<0) OR (kind='reversal' AND amount>0)),
                UNIQUE(payment_id,kind)
            );
            CREATE INDEX IF NOT EXISTS {party}_opening_payment_entry_idx
                ON {party}_opening_payment_entries(opening_entry_id);
            CREATE TRIGGER IF NOT EXISTS {party}_opening_payments_fields_immutable
                BEFORE UPDATE OF id,global_id,opening_entry_id,{party}_id,payment_time,amount
                ON {party}_opening_payments BEGIN SELECT RAISE(ABORT,'opening payment document is immutable'); END;
            CREATE TRIGGER IF NOT EXISTS {party}_opening_payments_status
                BEFORE UPDATE OF status ON {party}_opening_payments
                WHEN OLD.status!='posted' OR NEW.status!='cancelled'
                BEGIN SELECT RAISE(ABORT,'opening payment can only be cancelled once'); END;
            CREATE TRIGGER IF NOT EXISTS {party}_opening_payments_no_delete
                BEFORE DELETE ON {party}_opening_payments BEGIN SELECT RAISE(ABORT,'opening payment document is immutable'); END;
            CREATE TRIGGER IF NOT EXISTS {party}_opening_payment_entries_no_update
                BEFORE UPDATE ON {party}_opening_payment_entries BEGIN SELECT RAISE(ABORT,'opening payment ledger is append-only'); END;
            CREATE TRIGGER IF NOT EXISTS {party}_opening_payment_entries_no_delete
                BEFORE DELETE ON {party}_opening_payment_entries BEGIN SELECT RAISE(ABORT,'opening payment ledger is append-only'); END;
        "))?;
    }
    Ok(())
}

fn opening_debts(db: &Connection, customer: bool, party_id: i64) -> rusqlite::Result<Vec<OpeningDebt>> {
    let party = if customer { "customer" } else { "supplier" };
    let mut stmt = db.prepare(&format!(
        "SELECT o.id,o.{party}_id,o.source_id,o.debt_time,o.amount,
            o.amount+COALESCE((SELECT SUM(e.amount) FROM {party}_opening_payment_entries e WHERE e.opening_entry_id=o.id),0)
         FROM {party}_opening_entries o WHERE o.{party}_id=?1 ORDER BY o.id"))?;
    let rows = stmt.query_map([party_id], |r| Ok(OpeningDebt {
        id: r.get(0)?, party_id: r.get(1)?, source_id: r.get(2)?, debt_time: r.get(3)?,
        amount: r.get(4)?, remaining: r.get(5)?,
    }))?.collect();
    rows
}

pub fn list_customer_opening_debts(db: &Connection, customer_id: i64) -> rusqlite::Result<Vec<OpeningDebt>> {
    opening_debts(db, true, customer_id)
}
pub fn list_supplier_opening_debts(db: &Connection, supplier_id: i64) -> rusqlite::Result<Vec<OpeningDebt>> {
    opening_debts(db, false, supplier_id)
}

pub(crate) fn create_opening_payment_tx(tx: &Transaction<'_>, customer: bool, global_id: &str, opening_entry_id: i64, payment_time: i64, amount: i64) -> rusqlite::Result<i64> {
    let invalid = |message: &str| rusqlite::Error::InvalidParameterName(message.into());
    if amount <= 0 { return Err(invalid("Số thu/trả nợ đầu kỳ phải lớn hơn 0 đồng.")); }
    if global_id.trim().is_empty() { return Err(invalid("Thiếu mã phiếu thu/trả nợ đầu kỳ.")); }
    let party = if customer { "customer" } else { "supplier" };
    let (party_id, remaining): (i64, i64) = tx.query_row(&format!(
        "SELECT o.{party}_id,o.amount+COALESCE((SELECT SUM(e.amount) FROM {party}_opening_payment_entries e WHERE e.opening_entry_id=o.id),0)
         FROM {party}_opening_entries o WHERE o.id=?1"), [opening_entry_id], |r| Ok((r.get(0)?,r.get(1)?)))
        .optional()?.ok_or_else(|| invalid("Khoản nợ đầu kỳ không tồn tại."))?;
    if amount > remaining { return Err(invalid("Số thu/trả vượt số dư nợ đầu kỳ.")); }
    crate::governance::guard_document_time_tx(tx, payment_time)?;
    tx.execute(&format!("INSERT INTO {party}_opening_payments(global_id,opening_entry_id,{party}_id,payment_time,amount,status) VALUES(?1,?2,?3,?4,?5,'posted')"),
        params![global_id,opening_entry_id,party_id,payment_time,amount])?;
    let id = tx.last_insert_rowid();
    tx.execute(&format!("INSERT INTO {party}_opening_payment_entries(payment_id,opening_entry_id,{party}_id,amount,kind) VALUES(?1,?2,?3,?4,'payment')"),
        params![id,opening_entry_id,party_id,-amount])?;
    crate::governance::audit_tx(tx, "create", &format!("{party}_opening_payment"), &id.to_string(), "{}")?;
    Ok(id)
}

pub fn create_customer_opening_payment(db: &mut Connection, global_id: &str, opening_entry_id: i64, payment_time: i64, amount: i64) -> rusqlite::Result<i64> {
    let tx = db.transaction()?;
    let id = create_opening_payment_tx(&tx, true, global_id, opening_entry_id, payment_time, amount)?;
    tx.commit()?; Ok(id)
}
pub fn create_supplier_opening_payment(db: &mut Connection, global_id: &str, opening_entry_id: i64, payment_time: i64, amount: i64) -> rusqlite::Result<i64> {
    let tx = db.transaction()?;
    let id = create_opening_payment_tx(&tx, false, global_id, opening_entry_id, payment_time, amount)?;
    tx.commit()?; Ok(id)
}

fn cancel_opening_payment(db: &mut Connection, customer: bool, payment_id: i64) -> rusqlite::Result<()> {
    let kind=if customer {"customer_opening_payment"} else {"supplier_opening_payment"};
    crate::governance::correct_document(db,kind,payment_id,crate::sync::unix_now(),None).map(|_|())
}
pub(crate) fn cancel_opening_payment_tx(tx:&Transaction<'_>,customer:bool,payment_id:i64,time:i64)->rusqlite::Result<()> {
    crate::governance::require_director_tx(tx)?;
    let party=if customer {"customer"}else{"supplier"};
    crate::governance::guard_correction_tx(tx,&format!("{party}_opening_payment"),payment_id,time)?;
    let (opening,party_id,amount):(i64,i64,i64)=tx.query_row(&format!("SELECT opening_entry_id,{party}_id,amount FROM {party}_opening_payments WHERE id=?1"),[payment_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    tx.execute(&format!("INSERT INTO {party}_opening_payment_entries(payment_id,opening_entry_id,{party}_id,amount,kind) VALUES(?1,?2,?3,?4,'reversal')"),params![payment_id,opening,party_id,amount])?;
    tx.execute(&format!("UPDATE {party}_opening_payments SET status='cancelled' WHERE id=?1"),[payment_id])?;
    Ok(())
}

pub fn cancel_customer_opening_payment(db: &mut Connection, payment_id: i64) -> rusqlite::Result<()> {
    cancel_opening_payment(db, true, payment_id)
}
pub fn cancel_supplier_opening_payment(db: &mut Connection, payment_id: i64) -> rusqlite::Result<()> {
    cancel_opening_payment(db, false, payment_id)
}

pub fn migrate(db:&Connection)->rusqlite::Result<()> { db.execute_batch("PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS sync_supplier_adjustments(supplier_id INTEGER PRIMARY KEY,amount INTEGER NOT NULL,refund INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sync_supplier_refunds(global_id TEXT PRIMARY KEY,payload_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sync_customer_adjustments(customer_id INTEGER PRIMARY KEY,amount INTEGER NOT NULL,refund INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sync_refunds(global_id TEXT PRIMARY KEY,kind TEXT NOT NULL,party_id INTEGER NOT NULL,amount INTEGER NOT NULL CHECK(amount>=0),status TEXT NOT NULL CHECK(status IN('pending','paid')),created_at INTEGER NOT NULL,paid_at INTEGER);
CREATE TRIGGER IF NOT EXISTS sync_refunds_content_immutable BEFORE UPDATE OF global_id,kind,party_id,amount,created_at ON sync_refunds BEGIN SELECT RAISE(ABORT,'refund evidence is immutable'); END;
CREATE TRIGGER IF NOT EXISTS sync_refunds_evidence_no_delete BEFORE DELETE ON sync_refunds BEGIN SELECT RAISE(ABORT,'refund evidence is immutable'); END;

CREATE TABLE IF NOT EXISTS customer_payments(id INTEGER PRIMARY KEY,global_id TEXT NOT NULL UNIQUE,sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE RESTRICT,customer_id INTEGER NOT NULL REFERENCES customers(id) ON DELETE RESTRICT,payment_time INTEGER NOT NULL,amount INTEGER NOT NULL CHECK(amount>0),status TEXT NOT NULL CHECK(status IN('posted','cancelled')));
CREATE TABLE IF NOT EXISTS customer_payment_entries(id INTEGER PRIMARY KEY,payment_id INTEGER NOT NULL REFERENCES customer_payments(id) ON DELETE RESTRICT,sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE RESTRICT,customer_id INTEGER NOT NULL REFERENCES customers(id) ON DELETE RESTRICT,amount INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('payment','reversal')));
CREATE TABLE IF NOT EXISTS supplier_payments(id INTEGER PRIMARY KEY,global_id TEXT NOT NULL UNIQUE,purchase_id INTEGER NOT NULL REFERENCES purchases(id) ON DELETE RESTRICT,supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,payment_time INTEGER NOT NULL,amount INTEGER NOT NULL CHECK(amount>0),status TEXT NOT NULL CHECK(status IN('posted','cancelled')));
CREATE TABLE IF NOT EXISTS supplier_payment_entries(id INTEGER PRIMARY KEY,payment_id INTEGER NOT NULL REFERENCES supplier_payments(id) ON DELETE RESTRICT,purchase_id INTEGER NOT NULL REFERENCES purchases(id) ON DELETE RESTRICT,supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,amount INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('payment','reversal')));
CREATE TABLE IF NOT EXISTS expenses(id INTEGER PRIMARY KEY,global_id TEXT NOT NULL UNIQUE,expense_time INTEGER NOT NULL,expense_type TEXT NOT NULL CHECK(expense_type IN('rent','fuel','wages','operating')),amount INTEGER NOT NULL CHECK(amount>0),memo TEXT NOT NULL,status TEXT NOT NULL CHECK(status IN('posted','cancelled')));
CREATE TABLE IF NOT EXISTS expense_entries(id INTEGER PRIMARY KEY,expense_id INTEGER NOT NULL REFERENCES expenses(id) ON DELETE RESTRICT,amount INTEGER NOT NULL,kind TEXT NOT NULL CHECK(kind IN('expense','reversal')));
CREATE TABLE IF NOT EXISTS customer_opening_entries(id INTEGER PRIMARY KEY,customer_id INTEGER NOT NULL REFERENCES customers(id) ON DELETE RESTRICT,amount INTEGER NOT NULL CHECK(amount>=0),import_key TEXT NOT NULL UNIQUE,source_id TEXT,debt_time INTEGER);
CREATE TABLE IF NOT EXISTS supplier_opening_entries(id INTEGER PRIMARY KEY,supplier_id INTEGER NOT NULL REFERENCES suppliers(id) ON DELETE RESTRICT,amount INTEGER NOT NULL CHECK(amount>=0),import_key TEXT NOT NULL UNIQUE,source_id TEXT,debt_time INTEGER);
CREATE INDEX IF NOT EXISTS customer_payments_sale_idx ON customer_payments(sale_id,payment_time); CREATE INDEX IF NOT EXISTS supplier_payments_purchase_idx ON supplier_payments(purchase_id,payment_time); CREATE INDEX IF NOT EXISTS expenses_time_idx ON expenses(expense_time);
CREATE TRIGGER IF NOT EXISTS customer_payment_entries_no_update BEFORE UPDATE ON customer_payment_entries BEGIN SELECT RAISE(ABORT,'customer payment ledger is append-only'); END; CREATE TRIGGER IF NOT EXISTS customer_payment_entries_no_delete BEFORE DELETE ON customer_payment_entries BEGIN SELECT RAISE(ABORT,'customer payment ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS supplier_payment_entries_no_update BEFORE UPDATE ON supplier_payment_entries BEGIN SELECT RAISE(ABORT,'supplier payment ledger is append-only'); END; CREATE TRIGGER IF NOT EXISTS supplier_payment_entries_no_delete BEFORE DELETE ON supplier_payment_entries BEGIN SELECT RAISE(ABORT,'supplier payment ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS expense_entries_no_update BEFORE UPDATE ON expense_entries BEGIN SELECT RAISE(ABORT,'expense ledger is append-only'); END; CREATE TRIGGER IF NOT EXISTS expense_entries_no_delete BEFORE DELETE ON expense_entries BEGIN SELECT RAISE(ABORT,'expense ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS customer_opening_no_update BEFORE UPDATE ON customer_opening_entries BEGIN SELECT RAISE(ABORT,'customer opening ledger is append-only'); END; CREATE TRIGGER IF NOT EXISTS customer_opening_no_delete BEFORE DELETE ON customer_opening_entries BEGIN SELECT RAISE(ABORT,'customer opening ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS supplier_opening_no_update BEFORE UPDATE ON supplier_opening_entries BEGIN SELECT RAISE(ABORT,'supplier opening ledger is append-only'); END; CREATE TRIGGER IF NOT EXISTS supplier_opening_no_delete BEFORE DELETE ON supplier_opening_entries BEGIN SELECT RAISE(ABORT,'supplier opening ledger is append-only'); END;
CREATE TRIGGER IF NOT EXISTS customer_payments_no_delete BEFORE DELETE ON customer_payments BEGIN SELECT RAISE(ABORT,'customer payment document is immutable'); END; CREATE TRIGGER IF NOT EXISTS supplier_payments_no_delete BEFORE DELETE ON supplier_payments BEGIN SELECT RAISE(ABORT,'supplier payment document is immutable'); END; CREATE TRIGGER IF NOT EXISTS expenses_no_delete BEFORE DELETE ON expenses BEGIN SELECT RAISE(ABORT,'expense document is immutable'); END;")?; migrate_opening_debts(db)?; crate::loans::migrate(db) }

pub(crate) fn owed(tx:&Transaction<'_>, table:&str, id:i64)->rusqlite::Result<i64>{let q=if table=="sale"{"SELECT COALESCE((SELECT SUM(amount) FROM customer_entries WHERE sale_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_payment_entries WHERE sale_id=?1),0)"}else{"SELECT COALESCE((SELECT SUM(amount) FROM supplier_entries WHERE purchase_id=?1),0)+COALESCE((SELECT SUM(amount) FROM supplier_payment_entries WHERE purchase_id=?1),0)"};tx.query_row(q,[id],|r|r.get(0))}
pub(crate) fn create_customer_payment_tx(tx:&Transaction<'_>,global:&str,sale_id:i64,time:i64,amount:i64)->rusqlite::Result<i64>{crate::governance::guard_document_time_tx(tx,time)?;if amount<=0{return Err(rusqlite::Error::InvalidParameterName("Số thu phải lớn hơn 0 đồng.".into()))}let (c,status):(i64,String)=tx.query_row("SELECT customer_id,status FROM sales WHERE id=?1",[sale_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;if status!="posted"||amount>owed(tx,"sale",sale_id)?{return Err(rusqlite::Error::InvalidParameterName("Phiếu bán không hợp lệ hoặc số thu vượt số dư.".into()))}tx.execute("INSERT INTO customer_payments(global_id,sale_id,customer_id,payment_time,amount,status) VALUES(?1,?2,?3,?4,?5,'posted')",params![global,sale_id,c,time,amount])?;let id=tx.last_insert_rowid();tx.execute("INSERT INTO customer_payment_entries(payment_id,sale_id,customer_id,amount,kind) VALUES(?1,?2,?3,?4,'payment')",params![id,sale_id,c,-amount])?;crate::governance::audit_tx(tx,"create","customer_payment",&id.to_string(),"{}")?;Ok(id)}
pub(crate) fn create_supplier_payment_tx(tx:&Transaction<'_>,global:&str,purchase_id:i64,time:i64,amount:i64)->rusqlite::Result<i64>{crate::governance::guard_document_time_tx(tx,time)?;if amount<=0{return Err(rusqlite::Error::InvalidParameterName("Số trả phải lớn hơn 0 đồng.".into()))}let (s,status):(i64,String)=tx.query_row("SELECT supplier_id,status FROM purchases WHERE id=?1",[purchase_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;if status!="posted"||amount>owed(tx,"purchase",purchase_id)?{return Err(rusqlite::Error::InvalidParameterName("Phiếu nhập không hợp lệ hoặc số trả vượt số dư.".into()))}tx.execute("INSERT INTO supplier_payments(global_id,purchase_id,supplier_id,payment_time,amount,status) VALUES(?1,?2,?3,?4,?5,'posted')",params![global,purchase_id,s,time,amount])?;let id=tx.last_insert_rowid();tx.execute("INSERT INTO supplier_payment_entries(payment_id,purchase_id,supplier_id,amount,kind) VALUES(?1,?2,?3,?4,'payment')",params![id,purchase_id,s,-amount])?;Ok(id)}
pub(crate) fn create_expense_tx(tx:&Transaction<'_>,global:&str,e:&ExpenseInput)->rusqlite::Result<i64>{if e.amount<=0||e.memo.trim().is_empty()||!matches!(e.expense_type.as_str(),"rent"|"fuel"|"wages"|"operating"){return Err(rusqlite::Error::InvalidParameterName("Chi phí cần loại hợp lệ, nội dung và số tiền nguyên đồng dương.".into()))}crate::governance::guard_document_time_tx(tx,e.expense_time)?;tx.execute("INSERT INTO expenses(global_id,expense_time,expense_type,amount,memo,status) VALUES(?1,?2,?3,?4,?5,'posted')",params![global,e.expense_time,e.expense_type,e.amount,e.memo.trim()])?;let id=tx.last_insert_rowid();tx.execute("INSERT INTO expense_entries(expense_id,amount,kind) VALUES(?1,?2,'expense')",params![id,e.amount])?;crate::governance::audit_tx(tx,"create","expense",&id.to_string(),"{}")?;Ok(id)}
pub fn create_customer_payment(db:&mut Connection,g:&str,s:i64,t:i64,a:i64)->rusqlite::Result<i64>{let tx=db.transaction()?;let id=create_customer_payment_tx(&tx,g,s,t,a)?;tx.commit()?;Ok(id)} pub fn create_supplier_payment(db:&mut Connection,g:&str,p:i64,t:i64,a:i64)->rusqlite::Result<i64>{let tx=db.transaction()?;let id=create_supplier_payment_tx(&tx,g,p,t,a)?;tx.commit()?;Ok(id)} pub fn create_expense(db:&mut Connection,g:&str,e:&ExpenseInput)->rusqlite::Result<i64>{let tx=db.transaction()?;let id=create_expense_tx(&tx,g,e)?;tx.commit()?;Ok(id)}
pub(crate) fn raw_customer_balance(db:&Connection,id:i64)->rusqlite::Result<i64>{db.query_row("SELECT COALESCE((SELECT SUM(amount) FROM customer_entries WHERE customer_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_payment_entries WHERE customer_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_opening_entries WHERE customer_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_opening_payment_entries WHERE customer_id=?1),0)",[id],|r|r.get(0))} pub(crate) fn raw_supplier_balance(db:&Connection,id:i64)->rusqlite::Result<i64>{db.query_row("SELECT COALESCE((SELECT SUM(amount) FROM supplier_entries WHERE supplier_id=?1),0)+COALESCE((SELECT SUM(amount) FROM supplier_payment_entries WHERE supplier_id=?1),0)+COALESCE((SELECT SUM(amount) FROM supplier_opening_entries WHERE supplier_id=?1),0)+COALESCE((SELECT SUM(amount) FROM supplier_opening_payment_entries WHERE supplier_id=?1),0)",[id],|r|r.get(0))}
pub fn customer_balance(db:&Connection,id:i64)->rusqlite::Result<i64>{
    Ok(raw_customer_balance(db,id)?+db.query_row("SELECT COALESCE((SELECT amount FROM sync_customer_adjustments WHERE customer_id=?1),0)",[id],|r|r.get::<_,i64>(0))?)
}
pub(crate) fn raw_customer_refund_payable(db:&Connection,id:i64)->rusqlite::Result<i64>{
    let net:i64=db.query_row("SELECT COALESCE((SELECT SUM(amount) FROM customer_entries WHERE customer_id=?1),0)+COALESCE((SELECT SUM(amount) FROM customer_payment_entries WHERE customer_id=?1),0)",[id],|r|r.get(0))?;
    let refunds:i64=db.query_row("SELECT COALESCE(SUM(amount),0) FROM sync_refunds WHERE kind='customer_payment' AND party_id=?1 AND status='pending'",[id],|r|r.get(0))?;
    Ok((-net).max(0)+refunds)
}
pub fn customer_refund_payable(db:&Connection,id:i64)->rusqlite::Result<i64>{
    Ok(raw_customer_refund_payable(db,id)?+db.query_row("SELECT COALESCE((SELECT refund FROM sync_customer_adjustments WHERE customer_id=?1),0)",[id],|r|r.get::<_,i64>(0))?)
}
pub(crate) fn raw_supplier_refund_receivable(db:&Connection,id:i64)->rusqlite::Result<i64>{
    db.query_row("SELECT COALESCE(SUM(amount),0) FROM sync_refunds WHERE kind='supplier_payment' AND party_id=?1 AND status='pending'",[id],|r|r.get(0))
}

pub fn supplier_balance(db:&Connection,id:i64)->rusqlite::Result<i64> {
    Ok(raw_supplier_balance(db,id)?+db.query_row("SELECT COALESCE((SELECT amount FROM sync_supplier_adjustments WHERE supplier_id=?1),0)",[id],|r|r.get::<_,i64>(0))?)
}
pub fn supplier_refund_receivable(db:&Connection,id:i64)->rusqlite::Result<i64> {
    Ok(raw_supplier_refund_receivable(db,id)?+db.query_row("SELECT COALESCE((SELECT refund FROM sync_supplier_adjustments WHERE supplier_id=?1),0)",[id],|r|r.get::<_,i64>(0))?)
}

pub(crate) fn cancel_customer_payment_tx(tx:&Transaction<'_>,id:i64,time:i64)->rusqlite::Result<()>{crate::governance::require_director_tx(tx)?;crate::governance::guard_correction_tx(tx,"customer_payment",id,time)?;crate::governance::audit_tx(tx,"cancel","customer_payment",&id.to_string(),"{}")?;let(s,c,a,status):(i64,i64,i64,String)=tx.query_row("SELECT sale_id,customer_id,amount,status FROM customer_payments WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;if status!="posted"{return Err(rusqlite::Error::InvalidParameterName("Phiếu thu đã hủy.".into()))}tx.execute("INSERT INTO customer_payment_entries(payment_id,sale_id,customer_id,amount,kind) VALUES(?1,?2,?3,?4,'reversal')",params![id,s,c,a])?;tx.execute("UPDATE customer_payments SET status='cancelled' WHERE id=?1",[id])?;Ok(())}
pub(crate) fn cancel_supplier_payment_tx(tx:&Transaction<'_>,id:i64,time:i64)->rusqlite::Result<()>{crate::governance::require_director_tx(tx)?;crate::governance::guard_correction_tx(tx,"supplier_payment",id,time)?;crate::governance::audit_tx(tx,"cancel","supplier_payment",&id.to_string(),"{}")?;let(p,s,a,status):(i64,i64,i64,String)=tx.query_row("SELECT purchase_id,supplier_id,amount,status FROM supplier_payments WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;if status!="posted"{return Err(rusqlite::Error::InvalidParameterName("Phiếu trả đã hủy.".into()))}tx.execute("INSERT INTO supplier_payment_entries(payment_id,purchase_id,supplier_id,amount,kind) VALUES(?1,?2,?3,?4,'reversal')",params![id,p,s,a])?;tx.execute("UPDATE supplier_payments SET status='cancelled' WHERE id=?1",[id])?;Ok(())}
pub(crate) fn cancel_expense_tx(tx:&Transaction<'_>,id:i64,time:i64)->rusqlite::Result<()>{crate::governance::require_director_tx(tx)?;crate::governance::guard_correction_tx(tx,"expense",id,time)?;crate::governance::audit_tx(tx,"cancel","expense",&id.to_string(),"{}")?;let(a,status):(i64,String)=tx.query_row("SELECT amount,status FROM expenses WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;if status!="posted"{return Err(rusqlite::Error::InvalidParameterName("Phiếu chi đã hủy.".into()))}tx.execute("INSERT INTO expense_entries(expense_id,amount,kind) VALUES(?1,?2,'reversal')",params![id,-a])?;tx.execute("UPDATE expenses SET status='cancelled' WHERE id=?1",[id])?;Ok(())}
pub fn cancel_customer_payment(db:&mut Connection,id:i64)->rusqlite::Result<()>{crate::sync::cancel_customer_payment_and_enqueue(db,id,crate::sync::unix_now())}
pub fn cancel_supplier_payment(db:&mut Connection,id:i64)->rusqlite::Result<()>{crate::sync::cancel_supplier_payment_and_enqueue(db,id,crate::sync::unix_now())}
pub fn cancel_expense(db:&mut Connection,id:i64)->rusqlite::Result<()>{crate::sync::cancel_expense_and_enqueue(db,id,crate::sync::unix_now())}
fn bucket(days:i64)->usize{if days<=0{0}else if days<=30{1}else if days<=60{2}else if days<=90{3}else{4}}
// Payment entries do not store effective timestamps. Resolve reversals from the
// existing local approval or applied sync cancellation, never from wall-clock
// audit time or the payment's original date.
fn payment_reversal_time(db: &Connection, kind: &str, id: i64, global: &str) -> rusqlite::Result<i64> {
    let has_table = |name: &str| db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name], |r| r.get::<_, bool>(0));
    let mut time: Option<i64> = None;
    if has_table("cancellation_requests")? {
        time = db.query_row(
            "SELECT MIN(decided_at) FROM cancellation_requests
             WHERE document_type=?1 AND document_id=?2 AND status='approved' AND action='cancel'",
            params![kind, id.to_string()], |r| r.get(0))?;
    }
    if has_table("sync_cancellations")? {
        let synced: Option<i64> = db.query_row(
            "SELECT MIN(document_time) FROM sync_cancellations
             WHERE document_type=?1 AND original_global_id=?2 AND applied=1",
            params![format!("{kind}_cancel"), global], |r| r.get(0))?;
        time = time.into_iter().chain(synced).min();
    }
    time.ok_or_else(|| rusqlite::Error::InvalidParameterName(
        "Không xác định được ngày hiệu lực bút toán đảo thu/trả cũ; chưa thể lập tuổi nợ lịch sử.".into()))
}

/// Read-only, effective-time debt projection. Source keys are snapshot-local;
/// party business codes, never SQLite party IDs, cross machines.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct AgeingFact {
    pub source_key: String,
    pub debt_time: Option<i64>,
    pub cancelled_at: Option<i64>,
    pub effective_time: Option<i64>,
    pub amount: i64,
}

fn payment_facts(db: &Connection, prefix: &str, link: &str, id: i64,
    source: &AgeingFact, facts: &mut Vec<AgeingFact>) -> rusqlite::Result<()> {
    let mut stmt = db.prepare(&format!(
        "SELECT e.amount,e.kind,p.id,p.global_id,p.payment_time
         FROM {prefix}_payment_entries e JOIN {prefix}_payments p ON p.id=e.payment_id
         WHERE e.{link}=?1"))?;
    for row in stmt.query_map([id], |r| Ok((r.get::<_,i64>(0)?, r.get::<_,String>(1)?,
        r.get::<_,i64>(2)?, r.get::<_,String>(3)?, r.get::<_,i64>(4)?)))? {
        let (amount, kind, payment, global, original_time) = row?;
        let time = if kind == "reversal" {
            payment_reversal_time(db, &format!("{prefix}_payment"), payment, &global)?
        } else { original_time };
        facts.push(AgeingFact {effective_time:Some(time), amount, ..source.clone()});
    }
    Ok(())
}

pub(crate) fn ageing_facts(db: &Connection, customer: bool, id: i64, cutoff: Option<i64>) -> rusqlite::Result<Vec<AgeingFact>> {
    let through=cutoff.unwrap_or(i64::MAX);
    let mut facts = Vec::new();
    let (party, documents, link) = if customer {
        ("customer", "sales", "sale_id")
    } else { ("supplier", "purchases", "purchase_id") };
    let mut stmt = db.prepare(&format!(
        "SELECT id,document_time,total-paid,status FROM {documents}
         WHERE {party}_id=?1 AND document_time<=?2 ORDER BY id"))?;
    let has_returns = customer && db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='returns')",
        [], |r| r.get::<_,bool>(0))?;
    for row in stmt.query_map(params![id, through], |r| Ok((r.get::<_,i64>(0)?,
        r.get::<_,i64>(1)?, r.get::<_,i64>(2)?, r.get::<_,String>(3)?)))? {
        let (document, time, initial, status) = row?;
        let cancelled_at = if status == "cancelled" {
            let reversal = if customer { format!("sale:{document}:cancel") }
                else { format!("{document}:cancel") };
            Some(db.query_row(
                "SELECT MIN(document_time) FROM stock_entries WHERE document_id=?1 AND kind='reversal'",
                [reversal], |r| r.get::<_,i64>(0))?)
        } else {None};
        if cutoff.is_some() && cancelled_at.is_some_and(|t| t<=through) {continue;}
        let source=AgeingFact {source_key:format!("document:{document}"),debt_time:Some(time),
            cancelled_at,effective_time:Some(time),amount:initial};
        facts.push(source.clone());
        payment_facts(db,party,link,document,&source,&mut facts)?;
        if has_returns {
            let mut returns=db.prepare(
                "SELECT r.document_time,rl.sale_amount FROM return_lines rl
                 JOIN returns r ON r.id=rl.return_id JOIN sale_lines sl ON sl.id=rl.original_sale_line_id
                 WHERE sl.sale_id=?1 ORDER BY rl.id")?;
            for row in returns.query_map([document],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))? {
                let (time,amount)=row?;
                facts.push(AgeingFact {effective_time:Some(time),amount:-amount,..source.clone()});
            }
        }
    }
    let mut openings = db.prepare(&format!(
        "SELECT id,debt_time,amount FROM {party}_opening_entries
         WHERE {party}_id=?1 AND (debt_time IS NULL OR debt_time<=?2) ORDER BY id"))?;
    for row in openings.query_map(params![id, through], |r| Ok((r.get::<_,i64>(0)?,
        r.get::<_,Option<i64>>(1)?, r.get::<_,i64>(2)?)))? {
        let (opening, time, initial) = row?;
        let source=AgeingFact {source_key:format!("opening:{opening}"),debt_time:time,
            cancelled_at:None,effective_time:time,amount:initial};
        facts.push(source.clone());
        payment_facts(db,&format!("{party}_opening"),"opening_entry_id",opening,&source,&mut facts)?;
    }
    Ok(facts)
}

pub(crate) fn ageing_from_facts(facts: &[AgeingFact], as_of:i64) -> Vec<AgeingBucket> {
    let mut nets=std::collections::BTreeMap::<&str,(Option<i64>,i64)>::new();
    for fact in facts {
        if fact.debt_time.is_some_and(|t|t>as_of) || fact.effective_time.is_some_and(|t|t>as_of)
            || fact.cancelled_at.is_some_and(|t|t<=as_of) {continue;}
        let net=nets.entry(&fact.source_key).or_insert((fact.debt_time,0));
        net.1+=fact.amount;
    }
    let mut amounts=[0;5];
    for (time,net) in nets.into_values() {
        if net>0 {amounts[time.map(|t|bucket((as_of-t).div_euclid(86_400))).unwrap_or(0)]+=net;}
    }
    ["chua_den_han", "1-30", "31-60", "61-90", "tren_90"].into_iter()
        .zip(amounts).map(|(label,amount)| AgeingBucket {label:label.into(),amount}).collect()
}

fn ageing(db: &Connection, customer: bool, id: i64, as_of: i64) -> rusqlite::Result<Vec<AgeingBucket>> {
    if crate::sync::is_paired_client(db)? {
        return crate::reports::cached_party_ageing(db,customer,id,as_of);
    }
    Ok(ageing_from_facts(&ageing_facts(db,customer,id,Some(as_of))?,as_of))
}
pub fn customer_ageing(db:&Connection,id:i64,as_of:i64)->rusqlite::Result<Vec<AgeingBucket>>{ageing(db,true,id,as_of)} pub fn supplier_ageing(db:&Connection,id:i64,as_of:i64)->rusqlite::Result<Vec<AgeingBucket>>{ageing(db,false,id,as_of)}
pub fn profit_for_period(db:&Connection,from:i64,to:i64)->rusqlite::Result<Profit> {
    let revenue:i64=db.query_row("SELECT COALESCE(SUM(total),0) FROM sales WHERE status='posted' AND document_time>=?1 AND document_time<?2",params![from,to],|r|r.get(0))?;
    let has_adjustments:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sync_cost_adjustments')",[],|r|r.get(0))?;
    let has_local_documents:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sync_local_documents')",[],|r|r.get(0))?;
    // Local sale ledger IDs can predate their outbox identity. Prefer the
    // synced identity when present, falling back to the local replay cost.
    let sold_sql=if has_adjustments && has_local_documents {
        "SELECT COALESCE(SUM(COALESCE(a.cost_value,local.cost_value,l.cost_value)),0) FROM sale_lines l JOIN sales s ON s.id=l.sale_id
         LEFT JOIN sync_local_documents d ON d.local_type='sale' AND d.local_id=s.id
         LEFT JOIN sync_cost_adjustments a ON a.global_id=d.global_id AND a.line_index=(SELECT COUNT(*) FROM sale_lines prior WHERE prior.sale_id=l.sale_id AND prior.id<l.id)
         LEFT JOIN sync_cost_adjustments local ON local.global_id='sale:'||s.id AND local.line_index=(SELECT COUNT(*) FROM sale_lines prior WHERE prior.sale_id=l.sale_id AND prior.id<l.id)
         WHERE s.status='posted' AND s.document_time>=?1 AND s.document_time<?2"
    } else if has_adjustments {
        "SELECT COALESCE(SUM(COALESCE(a.cost_value,l.cost_value)),0) FROM sale_lines l JOIN sales s ON s.id=l.sale_id
         LEFT JOIN sync_cost_adjustments a ON a.global_id='sale:'||s.id AND a.line_index=(SELECT COUNT(*) FROM sale_lines prior WHERE prior.sale_id=l.sale_id AND prior.id<l.id)
         WHERE s.status='posted' AND s.document_time>=?1 AND s.document_time<?2"
    } else {
        "SELECT COALESCE(SUM(l.cost_value),0) FROM sale_lines l JOIN sales s ON s.id=l.sale_id WHERE s.status='posted' AND s.document_time>=?1 AND s.document_time<?2"
    };
    let sold_cogs:i64=db.query_row(sold_sql,params![from,to],|r|r.get(0))?;
    let returned_sql=if has_adjustments {
        "SELECT COALESCE(SUM(COALESCE(a.cost_value,rl.value)),0) FROM return_lines rl JOIN returns r ON r.id=rl.return_id
         LEFT JOIN sync_cost_adjustments a ON a.global_id=r.global_id AND a.line_index=(SELECT COUNT(*) FROM return_lines prior WHERE prior.return_id=rl.return_id AND prior.id<rl.id)
         WHERE r.status='posted' AND rl.original_sale_line_id IS NOT NULL AND r.document_time>=?1 AND r.document_time<?2"
    } else {
        "SELECT COALESCE(SUM(rl.value),0) FROM return_lines rl JOIN returns r ON r.id=rl.return_id WHERE r.status='posted' AND rl.original_sale_line_id IS NOT NULL AND r.document_time>=?1 AND r.document_time<?2"
    };
    let returned_cost:i64=db.query_row(returned_sql,params![from,to],|r|r.get(0))?;
    let cogs=sold_cogs-returned_cost;
    let returns:i64=db.query_row("SELECT COALESCE(SUM(rl.sale_amount),0) FROM return_lines rl JOIN returns r ON r.id=rl.return_id WHERE r.status='posted' AND r.document_time>=?1 AND r.document_time<?2",params![from,to],|r|r.get(0))?;
    let expenses:i64=db.query_row("SELECT COALESCE(SUM(e.amount),0) FROM expense_entries e JOIN expenses x ON x.id=e.expense_id WHERE x.status='posted' AND x.expense_time>=?1 AND x.expense_time<?2",params![from,to],|r|r.get(0))?;
    let interest_expense=crate::loans::interest(db,from,to)?;
    let operating_expenses=expenses;
    let overflow=||rusqlite::Error::InvalidParameterName("Tổng vượt giới hạn số tiền".into());
    let expenses=expenses.checked_add(interest_expense).ok_or_else(overflow)?;
    let profit=i64::try_from(i128::from(revenue)-i128::from(returns)-i128::from(cogs)-i128::from(expenses)).map_err(|_|overflow())?;
    Ok(Profit{revenue,returns,cost_of_goods:cogs,expenses,interest_expense,operating_expenses,profit})
}


#[cfg(test)] mod tests { use super::*; use crate::{catalog,purchasing,sales,transfers};
fn setup()->(Connection,i64,i64,i64,i64){let mut d=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&d,"Local director","director","local",Some("2468")).unwrap();catalog::migrate(&d).unwrap();purchasing::migrate(&d).unwrap();sales::migrate(&d).unwrap();crate::sync::migrate(&d).unwrap();transfers::migrate(&d).unwrap();migrate(&d).unwrap();let w=catalog::save_warehouse(&d,None,"W","Kho giả").unwrap();let p=catalog::save_product(&d,None,"P","Hàng giả","",None,None,Some(w),"cái").unwrap();let u=catalog::units(&d,p).unwrap()[0].id;sales::set_prices(&d,p,150_000,150_000,150_000).unwrap();let s=purchasing::save_supplier(&d,None,"S","NCC giả").unwrap();purchasing::create_purchase(&mut d,s,0,"value",100_000,0,0,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:w,paid_quantity:10_000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();(d,w,p,u,s)}
#[test]fn customer_receipts_supplier_payments_and_reversal_are_exact(){let(mut d,w,p,u,s)=setup();let sale=sales::create_sale(&mut d,1,"retail",86_400,0,0,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1_000,unit_price:150_000}]).unwrap();let a=create_customer_payment(&mut d,"cp-1",sale,90_000,50_000).unwrap();assert_eq!(customer_balance(&d,1).unwrap(),100_000);create_customer_payment(&mut d,"cp-2",sale,91_000,70_000).unwrap();assert_eq!(customer_balance(&d,1).unwrap(),30_000);cancel_customer_payment(&mut d,a).unwrap();assert_eq!(customer_balance(&d,1).unwrap(),80_000);let purchase:i64=d.query_row("SELECT id FROM purchases",[],|r|r.get(0)).unwrap();create_supplier_payment(&mut d,"sp-1",purchase,1,400_000).unwrap();create_supplier_payment(&mut d,"sp-2",purchase,2,300_000).unwrap();assert_eq!(supplier_balance(&d,s).unwrap(),400_000);assert_eq!(d.query_row("SELECT COUNT(*) FROM customer_payments",[],|r|r.get::<_,i64>(0)).unwrap(),2);}
#[test]fn ageing_uses_inclusive_boundaries(){let(d,_w,_p,_u,s)=setup();let a=supplier_ageing(&d,s,90*86_400).unwrap();assert_eq!(a[3].amount,1_100_000);let b=supplier_ageing(&d,s,91*86_400).unwrap();assert_eq!(b[4].amount,1_100_000);}
#[test]fn period_expenses_leave_stock_value_and_import_freight_in_cogs(){let(mut d,w,p,u,_)=setup();let stock:i64=d.query_row("SELECT value FROM stock_balances WHERE product_id=?1 AND warehouse_id=?2",params![p,w],|r|r.get(0)).unwrap();let sale=sales::create_sale(&mut d,1,"retail",10,0,0,vec![sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:1_000,unit_price:150_000}]).unwrap();create_expense(&mut d,"rent",&ExpenseInput{expense_type:"rent".into(),expense_time:10,amount:50_000,memo:"Kho giả".into()}).unwrap();create_expense(&mut d,"fuel",&ExpenseInput{expense_type:"fuel".into(),expense_time:11,amount:20_000,memo:"Xăng giả".into()}).unwrap();create_expense(&mut d,"wages",&ExpenseInput{expense_type:"wages".into(),expense_time:12,amount:30_000,memo:"Lương giả".into()}).unwrap();let pr=profit_for_period(&d,0,100).unwrap();assert_eq!(pr.cost_of_goods,110_000);assert_eq!(pr.expenses,100_000);assert_eq!(pr.revenue,150_000);assert_eq!(pr.profit,-60_000);assert_eq!(d.query_row("SELECT value FROM stock_balances WHERE product_id=?1 AND warehouse_id=?2",params![p,w],|r|r.get::<_,i64>(0)).unwrap(),stock-110_000);let line:i64=d.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale],|r|r.get(0)).unwrap();transfers::create_return(&mut d,"ret-1",20,Some(1),"customer",vec![transfers::ReturnLine{product_id:p,warehouse_id:w,quantity_milli:500,original_sale_line_id:Some(line),damaged:false}]).unwrap();assert_eq!(profit_for_period(&d,0,100).unwrap().returns,75_000);}
#[test]fn expense_reversal_keeps_original_row(){let(mut d,_,_,_,_)=setup();let id=create_expense(&mut d,"e-1",&ExpenseInput{expense_type:"operating".into(),expense_time:10,amount:20_000,memo:"Chi phí giả".into()}).unwrap();cancel_expense(&mut d,id).unwrap();assert_eq!(profit_for_period(&d,0,100).unwrap().expenses,0);assert_eq!(d.query_row("SELECT COUNT(*) FROM expenses WHERE id=?1",[id],|r|r.get::<_,i64>(0)).unwrap(),1);assert_eq!(d.query_row("SELECT COUNT(*) FROM expense_entries WHERE expense_id=?1",[id],|r|r.get::<_,i64>(0)).unwrap(),2);}
#[test]
fn gate1_net_debt_blocks_over_collection_and_over_payment_including_immediate_payments() {
    let (mut d, w, p, u, s) = setup();
    // Customer: sale 150_000, paid immediately 50_000 -> net owed 100_000.
    let sale = sales::create_sale(&mut d, 1, "retail", 10, 0, 50_000,
        vec![sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u, quantity_milli: 1_000, unit_price: 150_000 }]).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 100_000);
    // Partial collection, then cancelling it restores the exact net owed.
    let first = create_customer_payment(&mut d, "gate1-cp-1", sale, 11, 60_000).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 40_000);
    cancel_customer_payment(&mut d, first).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 100_000);
    create_customer_payment(&mut d, "gate1-cp-2", sale, 12, 60_000).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 40_000);
    // Second collection above the remaining net must be blocked, recording nothing.
    let payments_before: i64 = d.query_row("SELECT COUNT(*) FROM customer_payments", [], |r| r.get(0)).unwrap();
    let err = create_customer_payment(&mut d, "gate1-cp-over", sale, 13, 40_001).unwrap_err();
    assert!(err.to_string().contains("vượt số dư"), "{err}");
    assert_eq!(customer_balance(&d, 1).unwrap(), 40_000);
    assert_eq!(d.query_row("SELECT COUNT(*) FROM customer_payments", [], |r| r.get::<_, i64>(0)).unwrap(), payments_before);
    // Collecting exactly the remainder reaches zero; one more dong is blocked.
    create_customer_payment(&mut d, "gate1-cp-3", sale, 14, 40_000).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 0);
    assert!(create_customer_payment(&mut d, "gate1-cp-extra", sale, 15, 1).is_err());
    assert_eq!(customer_balance(&d, 1).unwrap(), 0);
    // Sale paid in full immediately: net is zero, never negative, nothing collectable.
    let paid_sale = sales::create_sale(&mut d, 1, "retail", 16, 0, 150_000,
        vec![sales::SaleInputLine { product_id: p, warehouse_id: w, unit_id: u, quantity_milli: 1_000, unit_price: 150_000 }]).unwrap();
    assert_eq!(customer_balance(&d, 1).unwrap(), 0);
    assert!(create_customer_payment(&mut d, "gate1-cp-paid", paid_sale, 17, 1).is_err());
    assert_eq!(customer_balance(&d, 1).unwrap(), 0);

    // Supplier: setup purchase total 1_100_000 (goods 1_000_000 + freight 100_000), unpaid.
    let purchase: i64 = d.query_row("SELECT id FROM purchases ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 1_100_000);
    create_supplier_payment(&mut d, "gate1-sp-1", purchase, 20, 400_000).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 700_000);
    let supplier_payments_before: i64 = d.query_row("SELECT COUNT(*) FROM supplier_payments", [], |r| r.get(0)).unwrap();
    let err = create_supplier_payment(&mut d, "gate1-sp-over", purchase, 21, 700_001).unwrap_err();
    assert!(err.to_string().contains("vượt số dư"), "{err}");
    assert_eq!(supplier_balance(&d, s).unwrap(), 700_000);
    assert_eq!(d.query_row("SELECT COUNT(*) FROM supplier_payments", [], |r| r.get::<_, i64>(0)).unwrap(), supplier_payments_before);
    create_supplier_payment(&mut d, "gate1-sp-2", purchase, 22, 700_000).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 0);
    assert!(create_supplier_payment(&mut d, "gate1-sp-extra", purchase, 23, 1).is_err());
    // Purchase paid in full immediately: net zero, never negative, nothing payable.
    let paid_purchase = purchasing::create_purchase(&mut d, s, 24, "value", 0, 0, 200_000,
        vec![purchasing::PurchaseInputLine { product_id: p, warehouse_id: w, paid_quantity: 1_000, free_quantity: 0, goods_value: 200_000, value_weight: 200_000 }]).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 0);
    assert!(create_supplier_payment(&mut d, "gate1-sp-paid", paid_purchase, 25, 1).is_err());
    assert_eq!(supplier_balance(&d, s).unwrap(), 0);
    // Purchase partly paid immediately: only the remainder is payable.
    let partial_purchase = purchasing::create_purchase(&mut d, s, 26, "value", 0, 0, 100_000,
        vec![purchasing::PurchaseInputLine { product_id: p, warehouse_id: w, paid_quantity: 1_000, free_quantity: 0, goods_value: 300_000, value_weight: 300_000 }]).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 200_000);
    assert!(create_supplier_payment(&mut d, "gate1-sp-partial-over", partial_purchase, 27, 200_001).is_err());
    create_supplier_payment(&mut d, "gate1-sp-partial", partial_purchase, 28, 200_000).unwrap();
    assert_eq!(supplier_balance(&d, s).unwrap(), 0);
}

}
