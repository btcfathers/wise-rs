//! Bank loans are authoritative on the standalone/server database.
//! Plans never post expenses. Only accrued, non-capitalized interest affects profit.
use crate::{governance, sync};
use rusqlite::{params, Connection, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const LIMIT: i64 = 9_007_199_254_740_991;
fn invalid(message: &str) -> Error {
    Error::InvalidParameterName(message.into())
}
pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS loan_events(
 id INTEGER PRIMARY KEY,contract TEXT NOT NULL COLLATE NOCASE,reference TEXT NOT NULL COLLATE NOCASE,
 kind TEXT NOT NULL CHECK(kind IN ('draw','plan','accrue','pay','reverse')),
 bank TEXT NOT NULL,at INTEGER NOT NULL,due INTEGER NOT NULL,
 principal INTEGER NOT NULL CHECK(principal>=0),interest INTEGER NOT NULL CHECK(interest>=0),
 memo TEXT NOT NULL,reverses INTEGER UNIQUE REFERENCES loan_events(id),
 UNIQUE(contract,reference));
 CREATE TABLE IF NOT EXISTS loan_rates(
 event_id INTEGER PRIMARY KEY REFERENCES loan_events(id),annual INTEGER NOT NULL,extra INTEGER NOT NULL);
 CREATE TRIGGER IF NOT EXISTS loan_rates_no_change BEFORE UPDATE ON loan_rates BEGIN SELECT RAISE(ABORT,'immutable rates'); END;
 CREATE TRIGGER IF NOT EXISTS loan_rates_no_delete BEFORE DELETE ON loan_rates BEGIN SELECT RAISE(ABORT,'immutable rates'); END;
 CREATE TABLE IF NOT EXISTS loan_terms(
 draw_id INTEGER PRIMARY KEY REFERENCES loan_events(id), rate_bp INTEGER NOT NULL,
 first_due INTEGER NOT NULL, months INTEGER NOT NULL);
 CREATE TRIGGER IF NOT EXISTS loan_terms_no_change BEFORE UPDATE ON loan_terms BEGIN SELECT RAISE(ABORT,'immutable loan terms'); END;
 CREATE TRIGGER IF NOT EXISTS loan_terms_no_delete BEFORE DELETE ON loan_terms BEGIN SELECT RAISE(ABORT,'immutable loan terms'); END;
 CREATE INDEX IF NOT EXISTS loan_history ON loan_events(contract,at,id);
 CREATE TRIGGER IF NOT EXISTS loan_no_change BEFORE UPDATE ON loan_events BEGIN SELECT RAISE(ABORT,'immutable loan entry'); END;
 CREATE TRIGGER IF NOT EXISTS loan_no_delete BEFORE DELETE ON loan_events BEGIN SELECT RAISE(ABORT,'immutable loan entry'); END;
 CREATE VIEW IF NOT EXISTS active_loan_events AS SELECT e.* FROM loan_events e WHERE e.reverses IS NULL AND NOT EXISTS(SELECT 1 FROM loan_events r WHERE r.reverses=e.id);")
}

#[derive(Deserialize, Serialize, Debug, Clone, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Entry {
    pub contract: String,
    pub reference: String,
    pub bank: String,
    pub kind: String,
    pub at: i64,
    pub due: i64,
    pub principal: i64,
    pub interest: i64,
    pub memo: String,
    pub target: i64,
    pub rate_bp: i64,
    pub extra_bp: i64,
    pub months: i64,
    pub first_due: i64,
}
#[derive(Default)]
struct Loan {
    bank: String,
    maturity: i64,
    principal: i64,
    interest: i64,
    drawn: i64,
    paid: i64,
    paid_interest: i64,
    events: Vec<Value>,
    plans: BTreeMap<i64, (i64, i64)>,
    last: i64,
    last_time: i64,
    start: i64,
    dates: Vec<i64>,
    rates: BTreeMap<i64, (i64, i64)>,
    extended: Option<i64>,
    payments: Vec<(i64, i64)>,
}
fn add(a: i64, b: i64) -> Result<i64> {
    a.checked_add(b)
        .filter(|n| (0..=LIMIT).contains(n))
        .ok_or_else(|| invalid("Số tiền vượt giới hạn hoặc thanh toán vượt dư nợ."))
}
fn ledger(db: &Connection, to: i64) -> Result<BTreeMap<String, Loan>> {
    let mut stmt=db.prepare("SELECT id,contract,reference,bank,kind,at,due,principal,interest,memo,rate_bp,first_due,months,annual,extra FROM active_loan_events LEFT JOIN loan_terms ON draw_id=id LEFT JOIN loan_rates ON event_id=id WHERE at<?1 OR (kind='plan' AND annual IS NOT NULL AND due<?1) ORDER BY at,id")?;
    let mut rows = stmt.query([to])?;
    let mut loans = BTreeMap::<String, Loan>::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let contract: String = row.get(1)?;
        let reference: String = row.get(2)?;
        let bank: String = row.get(3)?;
        let mut kind: String = row.get(4)?;
        let annual: Option<i64> = row.get(13)?;
        let extra = row.get::<_, Option<i64>>(14)?.unwrap_or(0);
        if kind == "plan" && annual.is_some() {
            kind = "rate".into();
        }
        let at: i64 = row.get(5)?;
        let due: i64 = row.get(6)?;
        let p: i64 = row.get(7)?;
        let i: i64 = row.get(8)?;
        let memo: String = row.get(9)?;
        let l = loans.entry(contract).or_default();
        if kind != "draw" && l.drawn == 0 {
            return Err(invalid("Không tìm thấy hợp đồng vay."));
        }
        match kind.as_str() {
            "draw" => {
                if l.drawn != 0 {
                    return Err(invalid("Mã hợp đồng đã tồn tại."));
                }
                if let Some(rate) = row.get::<_, Option<i64>>(10)? {
                    l.rates.insert(day(at), (rate, extra));
                    l.extended = annual.map(|_| day(at));
                    l.dates = monthly_dates(db, row.get(11)?, row.get(12)?)?;
                    l.start = day(at);
                }
                l.bank = bank;
                l.maturity = due;
                l.drawn = p;
                l.principal = p;
            }
            "rate" => {
                if l.dates.is_empty()
                    || day(due) <= l.start
                    || l.rates.insert(day(due), (annual.unwrap(), extra)).is_some()
                {
                    return Err(invalid(
                        "Mốc lãi suất trùng ngày hoặc khoản vay không có lịch tự động.",
                    ));
                }
                l.extended = Some(l.extended.map_or(day(due), |d| d.min(day(due))));
            }
            "plan" => {
                if !l.dates.is_empty() {
                    return Err(invalid("Khoản vay đã có lịch tự động."));
                }
                if due > l.maturity || l.plans.insert(due, (p, i)).is_some() {
                    return Err(invalid("Lịch trùng hạn hoặc sau đáo hạn."));
                }
            }
            "accrue" => l.interest = add(l.interest, i)?,
            "pay" => {
                l.payments.push((day(at), p));
                l.principal = add(l.principal, -p)?;
                l.interest = add(l.interest, -i)?;
                l.paid = add(l.paid, p)?;
                l.paid_interest = add(l.paid_interest, i)?;
            }
            _ => return Err(invalid("Loại giao dịch không hợp lệ.")),
        }
        // Backdated notices adjust the open-period estimate as of their
        // effective date but only appear in the journal when recorded.
        if at >= to {
            continue;
        }
        l.last = id;
        l.last_time = at;
        l.events.push(json!({"id":id,"kind":kind,"at":at,"due":due,"principal":p,"interest":i,"memo":memo,"reference":reference}));
    }
    Ok(loans)
}
const DAY: i64 = 86400;
fn day(at: i64) -> i64 {
    (at + 25200) / DAY
}

// Anchor every month to the first due day, even after a short February.
fn monthly_dates(db: &Connection, first: i64, n: i64) -> Result<Vec<i64>> {
    if !(1..=600).contains(&n) || !(1..=253402214399).contains(&first) {
        return Err(invalid("Chọn ngày trả đầu và từ 1 đến 600 kỳ."));
    }
    let mut stmt=db.prepare("WITH RECURSIVE seq(k) AS (VALUES(0) UNION ALL SELECT k+1 FROM seq WHERE k+1<?2),
    dates AS (SELECT k,date(?1,'unixepoch','+7 hours','start of month','+'||k||' months') AS m FROM seq)
    SELECT unixepoch(m)+86400*min(CAST(strftime('%d',?1,'unixepoch','+7 hours') AS INTEGER),
    CAST(strftime('%d',m,'+1 month','-1 day') AS INTEGER))-25201 FROM dates ORDER BY k")?;
    let dates = stmt
        .query_map(params![first, n], |r| r.get(0))?
        .collect::<Result<Vec<i64>>>()?;
    Ok(dates)
}

fn rates(l: &Loan, d: i64) -> (i64, i64) {
    l.rates
        .range(..=d)
        .next_back()
        .map(|(_, v)| *v)
        .unwrap_or_default()
}

fn rounded(weight: i128) -> Result<i64> {
    add(
        0,
        i64::try_from((weight + 1_825_000) / 3_650_000)
            .map_err(|_| invalid("Lãi vượt giới hạn."))?,
    )
}

// Each interval is [start,end). Split at payment and rate boundaries.
// Regular interest covers all outstanding principal. The additional rate
// covers only unpaid scheduled principal after the previous due day.
fn monthly(l: &Loan, to: i64) -> Result<(Vec<Value>, i64, i64)> {
    let mut out = Vec::new();
    let mut payments = l.payments.iter().peekable();
    let mut balance = l.drawn;
    let mut start = l.start;
    let mut paid = l.paid;
    let mut remaining = l.principal;
    let mut paid_i = l.paid_interest;
    let mut due_interest = 0;
    let mut total_extra = 0;
    let n = l.dates.len() as i64;
    let cutoff = day(to);
    let mut scheduled = 0;
    let mut older = 0;
    let tail = (l.extended.is_some_and(|d| cutoff > d) && cutoff > day(l.maturity))
        .then_some(cutoff * DAY - 25200);
    for (idx, due) in l.dates.iter().copied().chain(tail).enumerate() {
        let after = idx == l.dates.len();
        let end = day(due);
        let mut regular = 0i128;
        let mut penalty = 0i128;
        let mut cursor = if after {
            start.max(l.extended.unwrap())
        } else {
            start
        };
        while cursor < end {
            while let Some(&(_, p)) = payments.next_if(|&&(t, _)| t <= cursor) {
                balance = add(balance, -p)?;
            }
            let (base, extra) = rates(l, cursor);
            let change = l.rates.range(cursor + 1..).next().map_or(end, |(&d, _)| d);
            let next = end.min(change).min(payments.peek().map_or(end, |x| x.0));
            regular += i128::from(balance) * i128::from(next - cursor) * i128::from(base);
            // On a due date only arrears from older instalments incur a surcharge.
            if cursor == start && cursor < cutoff {
                let prior = (balance - (l.drawn - older)).max(0);
                penalty += i128::from(prior) * i128::from(extra);
            }
            let overdue = (balance - (l.drawn - scheduled)).max(0);
            let days = (next.min(cutoff) - cursor.max(start + 1)).max(0);
            penalty += i128::from(overdue) * i128::from(days) * i128::from(extra);
            cursor = next;
        }
        let charge = rounded(regular)?;
        let fee = rounded(penalty)?;
        total_extra = add(total_extra, fee)?;
        due_interest = add(due_interest, fee)?;
        if after || day(to - 1) >= end {
            due_interest = add(due_interest, charge)?;
        }
        let amount = if after {
            0
        } else {
            l.drawn / n + if idx as i64 == n - 1 { l.drawn % n } else { 0 }
        };
        older = scheduled;
        scheduled = add(scheduled, amount)?;
        let principal = (amount - paid).max(0);
        paid = (paid - amount).max(0);
        remaining = add(remaining, -principal)?;
        let unpaid_fee = (fee - paid_i).max(0);
        paid_i = (paid_i - fee).max(0);
        let interest = add((charge - paid_i).max(0), unpaid_fee)?;
        paid_i = (paid_i - charge).max(0);
        if !after && due >= to {
            balance = add(balance, -principal)?;
        }
        if principal > 0 || interest > 0 {
            out.push(json!({"due":if after{l.maturity}else{due},"principal":principal,"interest":interest,
               "penalty":unpaid_fee,"after":after,"days":end-start,"period":idx+1,"remaining":remaining}));
        }
        start = end;
    }
    Ok((
        out,
        (due_interest - l.paid_interest - l.interest).max(0),
        total_extra,
    ))
}
fn schedule(l: &Loan) -> Result<Vec<Value>> {
    let mut plans = l.plans.clone();
    let scheduled = plans.values().try_fold(0, |s, (p, _)| add(s, *p))?;
    if scheduled > l.drawn {
        return Err(invalid("Tổng lịch trả gốc vượt số tiền vay."));
    }
    plans.entry(l.maturity).or_default().0 += l.drawn - scheduled;
    let (mut paid, mut paid_interest) = (l.paid, l.paid_interest);
    let mut result = Vec::new();
    for (due, (p, i)) in plans {
        let principal = (p - paid).max(0);
        let interest = (i - paid_interest).max(0);
        paid = (paid - p).max(0);
        paid_interest = (paid_interest - i).max(0);
        if principal > 0 || interest > 0 {
            result.push(json!({"due":due,"principal":principal,"interest":interest}));
        }
    }
    Ok(result)
}

pub fn interest(db: &Connection, from: i64, to: i64) -> Result<i64> {
    if sync::is_paired_client(db)? {
        return Ok(0);
    }
    db.query_row("SELECT COALESCE(SUM(interest),0) FROM active_loan_events WHERE kind='accrue' AND at>=?1 AND at<?2",params![from,to],|r|r.get(0))
}

pub fn report(db: &Connection, from: i64, to: i64) -> Result<Value> {
    if sync::is_paired_client(db)? {
        return Ok(json!({"available":false}));
    }
    if from < 0 || to <= from {
        return Err(invalid("Kỳ báo cáo không hợp lệ."));
    }
    let mut rows = Vec::new();
    let (mut principal, mut accrued) = (0, 0);
    for (contract, l) in ledger(db, to)? {
        principal = add(principal, l.principal)?;
        accrued = add(accrued, l.interest)?;
        let cutoff = to.min(crate::backup::unix_now() + 1);
        let (current, extra) = rates(&l, day(cutoff - 1));
        let history: Vec<_> = l
            .rates
            .iter()
            .map(
                |(&d, &(base, fee))| json!({"effective":d*DAY-25200,"rate_bp":base,"extra_bp":fee}),
            )
            .collect();
        let (plan, suggested, penalty) = if l.dates.is_empty() {
            (schedule(&l)?, 0, 0)
        } else {
            monthly(&l, cutoff)?
        };
        rows.push(
            json!({"contract":contract,"bank":l.bank,"principal":l.principal,"interest":l.interest,
 "rate_bp":current,"extra_bp":extra,"rates":history,"penalty":penalty,"months":l.dates.len(),"suggested":suggested,"drawn":l.drawn,"maturity":l.maturity,"events":l.events,"plan":plan,"last":l.last}),
        );
    }
    Ok(
        json!({"available":true,"principal":principal,"interest":accrued,"expense":add(0,interest(db,from,to)?)?,"rows":rows}),
    )
}

pub fn post(db: &Connection, mut e: Entry) -> Result<i64> {
    let tx = crate::write_intent::scope(db)?;
    governance::current_actor(&tx)?;
    if sync::is_paired_client(&tx)? {
        return Err(invalid("Chỉ ghi sổ vay trên máy chủ hoặc máy độc lập."));
    }
    e.contract = e.contract.trim().to_uppercase();
    e.reference = e.reference.trim().to_uppercase();
    e.bank = e.bank.trim().into();
    if e.contract.is_empty()
        || e.reference.is_empty()
        || e.contract.len() > 100
        || e.reference.len() > 120
        || e.bank.len() > 300
        || e.memo.len() > 1000
    {
        return Err(invalid("Kiểm tra mã hợp đồng, số chứng từ và nội dung."));
    }
    let now = crate::backup::unix_now();
    let existing = ledger(&tx, i64::MAX)?;
    let loan = existing.get(&e.contract);
    let p = add(0, e.principal)?;
    let i = add(0, e.interest)?;
    if !(0..=10000).contains(&e.extra_bp) || !(0..=10000).contains(&e.rate_bp) {
        return Err(invalid("Lãi suất phải từ 0 đến 100%/năm."));
    }
    if e.kind == "rate" {
        if e.first_due != 0
            || e.months != 0
            || !(1..=253402214399).contains(&e.due)
            || e.due % DAY != DAY - 25200
            || p + i != 0
            || !loan.is_some_and(|l| !l.dates.is_empty() && day(e.due) > l.start && l.principal > 0)
        {
            return Err(invalid(
                "Chọn khoản vay tự động còn dư gốc và ngày áp dụng sau ngày giải ngân.",
            ));
        }
    } else if e.months != 0 || e.first_due != 0 || e.rate_bp != 0 || e.extra_bp != 0 {
        if e.kind != "draw"
            || !(0..=10000).contains(&e.rate_bp)
            || e.months > p
            || e.at <= 0
            || e.at > now
            || !(1..=253402214399).contains(&e.first_due)
            || day(e.first_due) <= day(e.at)
        {
            return Err(invalid(
                "Kiểm tra gốc, lãi suất (0–100%/năm) và ngày trả đầu sau ngày giải ngân.",
            ));
        }
        e.due = *monthly_dates(&tx, e.first_due, e.months)?.last().unwrap();
    }
    let mut reverse = None;
    if e.kind == "reverse" {
        governance::require_director_tx(&tx)?;
        let l = loan.ok_or_else(|| invalid("Không tìm thấy hợp đồng."))?;
        if l.last != e.target || e.memo.trim().is_empty() {
            return Err(invalid("Chỉ được đảo dòng cuối và phải ghi lý do."));
        }
        reverse = Some(l.last);
        e.at = l.last_time;
        e.due = 0;
        e.principal = 0;
        e.interest = 0;
    } else {
        if e.at <= 0 || e.at > now || loan.is_some_and(|l| e.at < l.last_time) {
            return Err(invalid(
                "Ghi theo thứ tự thời gian, không ghi trước ngày thực tế.",
            ));
        }
        let valid = match e.kind.as_str() {
            "draw" => loan.is_none() && !e.bank.is_empty() && p > 0 && i == 0 && e.due >= e.at,
            "rate" => true,
            "plan" => loan.is_some() && p + i > 0 && e.due >= e.at,
            "accrue" => loan.is_some() && p == 0 && i > 0 && e.due == 0,
            "pay" => loan.is_some() && p + i > 0 && e.due == 0,
            _ => false,
        };
        if !valid || e.due > 253402214399 {
            return Err(invalid(
                "Kiểm tra hợp đồng, loại nghiệp vụ, số tiền và hạn trả.",
            ));
        }
    }
    governance::guard_document_time_tx(&tx, e.at)?;
    let effective = if e.kind == "rate" {
        Some(e.due)
    } else if let Some(target) = reverse {
        tx.query_row("SELECT MAX(due) FROM loan_events JOIN loan_rates ON event_id=id WHERE id=?1 AND kind='plan'",[target],|r|r.get::<_,Option<i64>>(0))?
    } else {
        None
    };
    if let Some(d) = effective {
        let closed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM period_closures WHERE status='closed' AND to_ts>?1 AND from_ts<=?2)",params![d,now.max(d)],|r|r.get(0))?;
        if closed {
            return Err(invalid("Không thể đổi lãi suất qua kỳ đã khóa."));
        }
    }
    // A rate notice is an immutable, non-cash plan with a typed side table.
    // This preserves existing SQLite checks and the normal reversal path.
    let stored = if e.kind == "rate" { "plan" } else { &e.kind };
    let count=tx.execute("INSERT INTO loan_events(contract,reference,bank,kind,at,due,principal,interest,memo,reverses) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(contract,reference) DO NOTHING",params![e.contract,e.reference,e.bank,stored,e.at,e.due,e.principal,e.interest,e.memo,reverse])?;
    if count != 1 {
        return Err(invalid("Trùng số chứng từ trong hợp đồng. Không ghi thêm."));
    }
    let id = tx.last_insert_rowid();
    if e.kind == "rate" || e.months > 0 {
        tx.execute(
            "INSERT INTO loan_rates(event_id,annual,extra) VALUES(?1,?2,?3)",
            params![id, e.rate_bp, e.extra_bp],
        )?;
    }
    if e.months > 0 {
        tx.execute(
            "INSERT INTO loan_terms(draw_id,rate_bp,first_due,months) VALUES(?1,?2,?3,?4)",
            params![id, e.rate_bp, e.first_due, e.months],
        )?;
    }
    // Validate the resulting balances before the transaction becomes visible.
    report(&tx, 0, i64::MAX)?;
    governance::audit_tx(
        &tx,
        &e.kind,
        "bank_loan",
        &id.to_string(),
        &json!({"reference":e.reference,"reverses":reverse,"at":e.at,"effective":e.due,"base":e.rate_bp,"extra":e.extra_bp}).to_string(),
    )?;
    tx.commit()?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(kind: &str, at: i64, p: i64, i: i64) -> Entry {
        Entry {
            kind: kind.into(),
            at,
            principal: p,
            interest: i,
            contract: "test-01".into(),
            bank: "Ngân hàng giả".into(),
            reference: format!("{kind}-{at}"),
            ..Entry::default()
        }
    }
    fn db() -> Connection {
        let mut c = crate::open_database(":memory:".into()).unwrap();
        governance::set_current_user(&c, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
        post(
            &mut c,
            Entry {
                due: 900,
                ..sample("draw", 100, 1000, 0)
            },
        )
        .unwrap();
        c
    }
    #[test]
    fn principal_interest_and_forecast_are_separate() {
        let mut c = db();
        post(
            &mut c,
            Entry {
                due: 500,
                ..sample("plan", 110, 200, 70)
            },
        )
        .unwrap();
        assert_eq!(crate::reports::profit(&c, 0, 200).unwrap().profit, 0);
        post(&mut c, sample("accrue", 200, 0, 70)).unwrap();
        post(&mut c, sample("pay", 300, 100, 40)).unwrap();
        let prior = report(&c, 0, 300).unwrap();
        assert_eq!(prior["interest"], 70);
        assert_eq!(prior["principal"], 1000);
        let r = report(&c, 300, 301).unwrap();
        assert_eq!(r["principal"], 900);
        assert_eq!(r["interest"], 30);
        assert_eq!(r["rows"][0]["plan"][0]["principal"], 100);
        assert_eq!(r["rows"][0]["plan"][0]["interest"], 30);
        assert_eq!(r["rows"][0]["plan"][1]["principal"], 800);
        assert_eq!(r["expense"], 0);
        assert_eq!(crate::reports::profit(&c, 300, 301).unwrap().profit, 0);
        assert_eq!(crate::reports::profit(&c, 0, 301).unwrap().profit, -70);
        crate::ledgers::create_expense(
            &mut c,
            "op",
            &crate::ledgers::ExpenseInput {
                expense_type: "fuel".into(),
                expense_time: 250,
                amount: 8,
                memo: "Giả".into(),
            },
        )
        .unwrap();
        let result = crate::reports::profit(&c, 0, 301).unwrap();
        assert_eq!(
            (
                result.interest_expense,
                result.operating_expenses,
                result.expenses,
                result.profit
            ),
            (70, 8, 78, -78)
        );
        assert_eq!(
            crate::reports::ageing_report(&c, false, 301).unwrap().total,
            Some(0)
        );
    }
    #[test]
    fn rollback_duplicates_and_authorization() {
        let mut c = db();
        let e = sample("accrue", 120, 0, 20);
        let id = post(&mut c, e.clone()).unwrap();
        for bad in [
            e,
            sample("pay", 150, 1001, 0),
            sample("pay", 150, 0, 21),
            sample("pay", 90, 10, 0),
            Entry {
                due: 500,
                ..sample("plan", 130, 1001, 0)
            },
        ] {
            assert!(post(&mut c, bad).is_err());
        }
        let rev = Entry {
            target: id,
            memo: "Sai chứng từ".into(),
            ..sample("reverse", 0, 0, 0)
        };
        governance::set_current_user(&c, "Kế toán giả", "accountant", "FAKE", None).unwrap();
        assert!(post(&mut c, rev.clone()).is_err());
        governance::set_current_user(&c, "Giám đốc giả", "director", "FAKE", Some("2468")).unwrap();
        post(&mut c, rev.clone()).unwrap();
        assert!(post(&mut c, rev).is_err());
        assert_eq!(interest(&c, 0, 500).unwrap(), 0);
        assert_eq!(
            c.query_row(
                "SELECT count(*) FROM audit_log WHERE object_type='bank_loan'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            3
        );
        assert!(c.execute("DELETE FROM loan_events", []).is_err());
        assert!(c.execute("UPDATE loan_events SET principal=0", []).is_err());
    }
    #[test]
    fn period_and_pairing_guards() {
        let mut c = db();
        let id = post(&mut c, sample("accrue", 220, 0, 12)).unwrap();
        governance::close_period(&c, "TEST", 200, 300).unwrap();
        assert!(post(&mut c, sample("pay", 250, 1, 1)).is_err());
        assert!(post(
            &mut c,
            Entry {
                target: id,
                memo: "Sai".into(),
                ..sample("reverse", 0, 0, 0)
            }
        )
        .is_err());
        c.execute(
            "INSERT OR REPLACE INTO sync_state(key,value) VALUES('device_token','fixture')",
            [],
        )
        .unwrap();
        assert!(post(&mut c, sample("pay", 310, 1, 1)).is_err());
        assert_eq!(report(&c, 0, 400).unwrap()["available"], false);
        assert_eq!(
            crate::ledgers::profit_for_period(&c, 0, 400)
                .unwrap()
                .interest_expense,
            0
        );
    }

    fn date(c: &Connection, iso: &str) -> i64 {
        c.query_row("SELECT unixepoch(?1)-25200", [iso], |r| r.get(0))
            .unwrap()
    }
    fn auto(c: &Connection) -> Entry {
        Entry {
            contract: "AUTO".into(),
            months: 3,
            first_due: date(c, "2024-01-31") + 86399,
            rate_bp: 1000,
            ..sample("draw", date(c, "2023-12-31"), 10950001, 0)
        }
    }
    #[test]
    fn calendar_and_declining_interest() {
        let mut c = db();
        let e = auto(&c);
        post(&mut c, e.clone()).unwrap();
        let r = report(&c, 0, e.at + 1).unwrap();
        let row = r["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["contract"] == "AUTO")
            .unwrap();
        let plan = &row["plan"];
        assert_eq!(plan[0]["interest"], 93000);
        assert_eq!(plan[0]["remaining"], 7300001);
        assert_eq!(plan[2]["remaining"], 0);
        assert_eq!(plan[1]["due"], date(&c, "2024-02-29") + 86399);
        assert_eq!(plan[1]["interest"], 58000);
        assert_eq!(plan[2]["due"], date(&c, "2024-03-31") + 86399);
        assert_eq!(plan[2]["principal"], 3650001);
        assert_eq!(plan[2]["interest"], 31000);
        assert_eq!(r["expense"], 0);
        assert_eq!(
            monthly_dates(&c, date(&c, "2025-01-31"), 2).unwrap()[1],
            date(&c, "2025-02-28") + 86399
        );
    }
    #[test]
    fn actual_prepayment_late_payment_and_accrual() {
        let mut c = db();
        let e = auto(&c);
        post(&mut c, e.clone()).unwrap();
        let cut = date(&c, "2024-03-01");
        let check = |c: &Connection| {
            report(c, 0, cut).unwrap()["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["contract"] == "AUTO")
                .unwrap()
                .clone()
        };
        assert_eq!(check(&c)["suggested"], 180000);
        let pay = Entry {
            contract: "AUTO".into(),
            ..sample("pay", e.at + 10 * DAY, 3650000, 0)
        };
        post(&mut c, pay).unwrap();
        assert_eq!(check(&c)["plan"][0]["interest"], 72000);
        assert_eq!(check(&c)["suggested"], 130000);
        let accrual = Entry {
            contract: "AUTO".into(),
            ..sample("accrue", cut - 1, 0, 130000)
        };
        post(&mut c, accrual).unwrap();
        assert_eq!(check(&c)["suggested"], 0);
        assert_eq!(report(&c, 0, cut).unwrap()["expense"], 130000);
    }
    #[test]
    fn automatic_terms_are_validated_and_exclude_manual_plans() {
        let mut c = db();
        let e = auto(&c);
        for bad in [
            Entry {
                months: 601,
                ..e.clone()
            },
            Entry {
                rate_bp: -1,
                ..e.clone()
            },
            Entry {
                first_due: e.at,
                ..e.clone()
            },
        ] {
            assert!(post(&mut c, bad).is_err());
        }
        post(&mut c, e.clone()).unwrap();
        assert!(post(
            &mut c,
            Entry {
                contract: "AUTO".into(),
                due: e.first_due,
                ..sample("plan", e.at + 1, 1, 0)
            }
        )
        .is_err());
    }

    fn floating(c: &Connection) -> Entry {
        Entry {
            contract: "VAR".into(),
            months: 3,
            first_due: date(c, "2026-02-01") + 86399,
            rate_bp: 1000,
            extra_bp: 500,
            ..sample("draw", date(c, "2026-01-01"), 36500000, 0)
        }
    }
    fn snapshot(c: &Connection, end: &str) -> Value {
        report(c, 0, date(c, end)).unwrap()["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["contract"] == "VAR")
            .unwrap()
            .clone()
    }
    #[test]
    fn split_rate_preserves_earlier_period_and_charges_only_unpaid_principal() {
        let mut c = db();
        let e = floating(&c);
        post(&mut c, e.clone()).unwrap();
        for (d, p) in [("2026-02-01", 5000000), ("2026-02-11", 7166666)] {
            let payment = Entry {
                contract: e.contract.clone(),
                ..sample("pay", date(&c, d), p, 0)
            };
            post(&mut c, payment).unwrap();
        }
        let before = snapshot(&c, "2026-03-02");
        let rate = Entry {
            contract: e.contract.clone(),
            rate_bp: 1200,
            extra_bp: 500,
            due: date(&c, "2026-02-16"),
            ..sample("rate", date(&c, "2026-02-12"), 0, 0)
        };
        let id = post(&mut c, rate.clone()).unwrap();
        let after = snapshot(&c, "2026-03-02");
        assert_eq!(before["plan"][0], after["plan"][0]);
        assert_eq!(after["plan"][0]["interest"], 310000);
        assert_eq!(after["plan"][1]["penalty"], 8836);
        assert_eq!(after["plan"][1]["interest"], 223635 + 8836);
        assert_eq!(after["suggested"], 310000 + 223635 + 8836);
        assert_eq!(after["interest"], 0);
        assert_eq!(snapshot(&c, "2026-02-15")["rate_bp"], 1000);
        assert_eq!(snapshot(&c, "2026-02-17")["rate_bp"], 1200);
        assert!(post(
            &mut c,
            Entry {
                reference: "DUP".into(),
                ..rate.clone()
            }
        )
        .is_err());
        let rev = Entry {
            contract: e.contract,
            target: id,
            memo: "Sai ngày".into(),
            ..sample("reverse", 0, 0, 0)
        };
        post(&mut c, rev).unwrap();
        assert_eq!(snapshot(&c, "2026-03-02")["plan"], before["plan"]);
    }
    #[test]
    fn exact_due_boundary_and_post_maturity_days() {
        let mut c = db();
        let e = Entry {
            months: 1,
            ..floating(&c)
        };
        post(&mut c, e.clone()).unwrap();
        let rate = Entry {
            contract: e.contract.clone(),
            rate_bp: 1200,
            extra_bp: 500,
            due: date(&c, "2026-02-01"),
            ..sample("rate", e.at + 10, 0, 0)
        };
        post(&mut c, rate).unwrap();
        let v = snapshot(&c, "2026-02-05");
        assert_eq!(v["plan"][0]["interest"], 310000);
        assert_eq!(v["penalty"], 15000);
        assert_eq!(v["plan"][1]["interest"], 48000 + 15000);
        let pay = Entry {
            contract: e.contract,
            ..sample("pay", date(&c, "2026-02-05"), 36500000, 0)
        };
        post(&mut c, pay).unwrap();
        assert_eq!(snapshot(&c, "2026-03-01")["suggested"], 373000);
    }
    #[test]
    fn multiple_changes_and_older_arrears_on_next_due_day() {
        let mut c = db();
        let e = Entry {
            principal: 10950000,
            ..floating(&c)
        };
        post(&mut c, e.clone()).unwrap();
        for (i, d) in ["2026-02-01", "2026-02-11"].iter().enumerate() {
            let r = Entry {
                contract: e.contract.clone(),
                rate_bp: if i == 0 { 1200 } else { 800 },
                extra_bp: 500,
                due: date(&c, d),
                ..sample("rate", e.at + 1 + i as i64, 0, 0)
            };
            post(&mut c, r).unwrap();
        }
        let v = snapshot(&c, "2026-03-03");
        assert_eq!(v["plan"][1]["interest"], 36000 + 43200 + 13500);
        assert_eq!(v["penalty"], 13500 + 500 + 1000);
        let locked = date(&c, "2026-03-03");
        governance::close_period(&c, "X", locked, locked + DAY).unwrap();
        assert!(post(
            &mut c,
            Entry {
                contract: e.contract,
                rate_bp: 900,
                due: locked,
                ..sample("rate", locked + DAY, 0, 0)
            }
        )
        .is_err());
    }

    #[test]
    fn late_notice_applies_by_effective_date_without_rewriting_booked_expense() {
        let mut c = db();
        let e = floating(&c);
        post(&mut c, e.clone()).unwrap();
        let accrual = Entry {
            contract: e.contract.clone(),
            ..sample("accrue", date(&c, "2026-02-01"), 0, 310000)
        };
        post(&mut c, accrual).unwrap();
        let old = snapshot(&c, "2026-02-10");
        let r = Entry {
            contract: e.contract,
            rate_bp: 1150,
            extra_bp: 500,
            due: date(&c, "2026-02-16"),
            ..sample("rate", date(&c, "2026-03-10"), 0, 0)
        };
        post(&mut c, r).unwrap();
        assert_eq!(snapshot(&c, "2026-02-10"), old);
        let revised = snapshot(&c, "2026-03-02");
        assert_eq!(revised["rate_bp"], 1150);
        assert_eq!(revised["events"].as_array().unwrap().len(), 2);
        assert_eq!(revised["plan"][0], old["plan"][0]);
        assert_eq!(interest(&c, 0, date(&c, "2026-04-01")).unwrap(), 310000);
    }
}
