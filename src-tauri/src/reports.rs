//! Read-only reports built from the existing append-only ledgers.
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::ledgers;

// Assign line ordinals over the complete document before applying report filters.
// Replay costs replace provisional sale and return values; all other ledger rows,
// including cancellation reversals, retain their recorded values.
const EFFECTIVE_STOCK_ENTRIES: &str = "
    SELECT se.*,CASE WHEN se.kind='sale' THEN COALESCE(-a.cost_value,se.value_delta)
                     WHEN se.kind='return' THEN COALESCE(a.cost_value,se.value_delta)
                     ELSE se.value_delta END AS effective_value_delta
    FROM (SELECT *,ROW_NUMBER() OVER (PARTITION BY document_id,kind ORDER BY id)-1 AS line_index
          FROM stock_entries) se
    LEFT JOIN sync_cost_adjustments a ON se.kind IN ('sale','return')
      AND a.global_id=se.document_id AND a.line_index=se.line_index";

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct StockRow {
    pub product_id: i64,
    pub product_code: String,
    pub product_name: String,
    pub group_id: Option<i64>,
    pub group_name: Option<String>,
    pub warehouse_id: Option<i64>,
    pub warehouse_name: Option<String>,
    pub quantity_milli: i64,
    pub stock_value: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct RevenueRow {
    pub key_id: i64,
    pub code: String,
    pub name: String,
    pub quantity_milli: i64,
    pub returned_quantity_milli: i64,
    pub revenue: i64,
    pub returns: i64,
    pub net_revenue: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MovementRow {
    pub product_id: i64,
    pub product_code: String,
    pub product_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    pub opening_quantity_milli: i64,
    pub opening_value: i64,
    pub inbound_quantity_milli: i64,
    pub inbound_value: i64,
    pub outbound_quantity_milli: i64,
    pub outbound_value: i64,
    pub closing_quantity_milli: i64,
    pub closing_value: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgeingSummary {
    pub party_id: i64,
    pub code: String,
    pub name: String,
    pub buckets: Vec<ledgers::AgeingBucket>,
    pub total: i64,
}

pub fn total_warehouse(
    db: &Connection,
    warehouse_id: Option<i64>,
    group_id: Option<i64>,
    as_of: i64,
) -> rusqlite::Result<Vec<StockRow>> {
    let mut stmt = db.prepare(&format!(
        "WITH effective_stock_entries AS ({EFFECTIVE_STOCK_ENTRIES})
         SELECT p.id,p.code,p.name,p.group_id,g.name,
                CASE WHEN ?1 IS NULL THEN NULL ELSE ?1 END,
                CASE WHEN ?1 IS NULL THEN NULL ELSE w.name END,
                COALESCE(SUM(se.quantity_delta),0),COALESCE(SUM(se.effective_value_delta),0)
         FROM effective_stock_entries se
         JOIN products p ON p.id=se.product_id
         LEFT JOIN product_groups g ON g.id=p.group_id
         JOIN warehouses w ON w.id=se.warehouse_id
         WHERE se.document_time < ?2
           AND (?1 IS NULL OR se.warehouse_id=?1)
           AND (?3 IS NULL OR p.group_id=?3)
         GROUP BY p.id,p.code,p.name,p.group_id,g.name
         ORDER BY p.code",
    ))?;
    let rows = stmt.query_map(params![warehouse_id, as_of, group_id], |r| {
        Ok(StockRow {
            product_id: r.get(0)?, product_code: r.get(1)?, product_name: r.get(2)?,
            group_id: r.get(3)?, group_name: r.get(4)?, warehouse_id: r.get(5)?,
            warehouse_name: r.get(6)?, quantity_milli: r.get(7)?, stock_value: r.get(8)?,
        })
    })?.collect();
    rows
}

fn revenue_rows(db: &Connection, from: i64, to: i64, by_warehouse: bool) -> rusqlite::Result<Vec<RevenueRow>> {
    // Sales and returns are aggregated separately and merged, so a period with
    // only returns (including surplus returns with no original sale line)
    // still produces a row and totals reconcile with the profit ledger.
    let (sale_key, sale_join) = if by_warehouse {
        ("l.warehouse_id", "JOIN warehouses w ON w.id=l.warehouse_id")
    } else {
        ("l.product_id", "JOIN products p ON p.id=l.product_id")
    };
    let sale_code = if by_warehouse { "w.code" } else { "p.code" };
    let sale_name = if by_warehouse { "w.name" } else { "p.name" };
    // The dynamic fragments are fixed internal SQL, not user input.
    let sales_sql = format!(
        "SELECT {sale_key},{sale_code},{sale_name},SUM(l.base_quantity),SUM(l.line_total)
         FROM sale_lines l JOIN sales s ON s.id=l.sale_id {sale_join}
         WHERE s.status='posted' AND s.document_time>=?1 AND s.document_time<?2
         GROUP BY {sale_key},{sale_code},{sale_name}");
    let return_key = if by_warehouse { "COALESCE(osl.warehouse_id,rl.warehouse_id)" } else { "rl.product_id" };
    let return_join = if by_warehouse {
        "JOIN warehouses w ON w.id=COALESCE(osl.warehouse_id,rl.warehouse_id)"
    } else {
        "JOIN products p ON p.id=rl.product_id"
    };
    let returns_sql = format!(
        "SELECT {return_key},{sale_code},{sale_name},SUM(rl.quantity_milli),SUM(rl.sale_amount)
         FROM return_lines rl JOIN returns rr ON rr.id=rl.return_id
         LEFT JOIN sale_lines osl ON osl.id=rl.original_sale_line_id
         LEFT JOIN sales ors ON ors.id=osl.sale_id
         {return_join}
         WHERE rr.status='posted' AND rr.document_time>=?1 AND rr.document_time<?2
           AND (rl.original_sale_line_id IS NULL OR ors.status='posted')
         GROUP BY {return_key},{sale_code},{sale_name}");
    let mut rows: std::collections::BTreeMap<i64, RevenueRow> = std::collections::BTreeMap::new();
    let mut stmt = db.prepare(&sales_sql)?;
    for row in stmt.query_map(params![from, to], |r| Ok((
        r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
        r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))? {
        let (key_id, code, name, quantity_milli, revenue) = row?;
        rows.insert(key_id, RevenueRow { key_id, code, name, quantity_milli,
            returned_quantity_milli: 0, revenue, returns: 0, net_revenue: revenue });
    }
    drop(stmt);
    let mut stmt = db.prepare(&returns_sql)?;
    for row in stmt.query_map(params![from, to], |r| Ok((
        r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
        r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))? {
        let (key_id, code, name, returned_quantity_milli, returns) = row?;
        let entry = rows.entry(key_id).or_insert(RevenueRow { key_id, code, name,
            quantity_milli: 0, returned_quantity_milli: 0, revenue: 0, returns: 0, net_revenue: 0 });
        entry.returned_quantity_milli += returned_quantity_milli;
        entry.returns += returns;
        entry.net_revenue = entry.revenue - entry.returns;
    }
    let mut out: Vec<RevenueRow> = rows.into_values().collect();
    out.sort_by(|a, b| a.code.cmp(&b.code));
    Ok(out)
}

pub fn revenue_by_product(db: &Connection, from: i64, to: i64) -> rusqlite::Result<Vec<RevenueRow>> { revenue_rows(db, from, to, false) }
pub fn revenue_by_industry(db: &Connection, from: i64, to: i64) -> rusqlite::Result<Vec<RevenueRow>> { revenue_rows(db, from, to, true) }

pub fn profit(db: &Connection, from: i64, to: i64) -> rusqlite::Result<ledgers::Profit> {
    ledgers::profit_for_period(db, from, to)
}

pub fn stock_movement(db: &Connection, from: i64, to: i64, warehouse_id: Option<i64>, group_id: Option<i64>) -> rusqlite::Result<Vec<MovementRow>> {
    let mut stmt = db.prepare(&format!(
        "WITH effective_stock_entries AS ({EFFECTIVE_STOCK_ENTRIES})
         SELECT p.id,p.code,p.name,w.id,w.name,
          COALESCE(SUM(CASE WHEN se.document_time < ?1 THEN se.quantity_delta ELSE 0 END),0),
          COALESCE(SUM(CASE WHEN se.document_time < ?1 THEN se.effective_value_delta ELSE 0 END),0),
          COALESCE(SUM(CASE WHEN se.document_time>=?1 AND se.document_time<?2 AND se.quantity_delta>0 THEN se.quantity_delta ELSE 0 END),0),
          COALESCE(SUM(CASE WHEN se.document_time>=?1 AND se.document_time<?2 AND se.effective_value_delta>0 THEN se.effective_value_delta ELSE 0 END),0),
          COALESCE(SUM(CASE WHEN se.document_time>=?1 AND se.document_time<?2 AND se.quantity_delta<0 THEN -se.quantity_delta ELSE 0 END),0),
          COALESCE(SUM(CASE WHEN se.document_time>=?1 AND se.document_time<?2 AND se.effective_value_delta<0 THEN -se.effective_value_delta ELSE 0 END),0)
         FROM effective_stock_entries se JOIN products p ON p.id=se.product_id
         JOIN warehouses w ON w.id=se.warehouse_id
         WHERE (?3 IS NULL OR se.warehouse_id=?3) AND (?4 IS NULL OR p.group_id=?4)
         GROUP BY p.id,p.code,p.name,w.id,w.name ORDER BY w.name,p.code"))?;
    let rows = stmt.query_map(params![from,to,warehouse_id,group_id], |r| {
        let oq:i64=r.get(5)?; let ov:i64=r.get(6)?; let iq:i64=r.get(7)?; let iv:i64=r.get(8)?;
        let xq:i64=r.get(9)?; let xv:i64=r.get(10)?;
        Ok(MovementRow { product_id:r.get(0)?, product_code:r.get(1)?, product_name:r.get(2)?, warehouse_id:r.get(3)?, warehouse_name:r.get(4)?,
            opening_quantity_milli:oq, opening_value:ov, inbound_quantity_milli:iq, inbound_value:iv,
            outbound_quantity_milli:xq, outbound_value:xv, closing_quantity_milli:oq+iq-xq, closing_value:ov+iv-xv })
    })?.collect();
    rows
}

fn summaries(db: &Connection, as_of: i64, customer: bool) -> rusqlite::Result<Vec<AgeingSummary>> {
    if crate::sync::is_paired_client(db)? {return cached_ageing(db,customer,as_of);}
    let sql = if customer { "SELECT id,code,name FROM customers ORDER BY code" } else { "SELECT id,code,name FROM suppliers ORDER BY code" };
    let mut stmt=db.prepare(sql)?;
    let parties=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    parties.into_iter().map(|(id,code,name)| {
        let buckets=if customer { ledgers::customer_ageing(db,id,as_of)? } else { ledgers::supplier_ageing(db,id,as_of)? };
        let total=buckets.iter().map(|b|b.amount).sum(); Ok(AgeingSummary{party_id:id,code,name,buckets,total})
    }).collect()
}
pub fn customer_ageing(db:&Connection, as_of:i64)->rusqlite::Result<Vec<AgeingSummary>> { summaries(db,as_of,true) }
pub fn supplier_ageing(db:&Connection, as_of:i64)->rusqlite::Result<Vec<AgeingSummary>> { summaries(db,as_of,false) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog, purchasing, sales, sync, transfers};

    fn setup() -> (Connection,i64,i64,i64,i64,i64) {
        let mut db=Connection::open_in_memory().unwrap();crate::governance::set_current_user(&db,"Local director","director","local",Some("2468")).unwrap(); catalog::migrate(&db).unwrap(); purchasing::migrate(&db).unwrap(); sales::migrate(&db).unwrap(); sync::migrate(&db).unwrap(); transfers::migrate(&db).unwrap();
        let a=catalog::save_warehouse(&db,None,"A","Kho A").unwrap(); let b=catalog::save_warehouse(&db,None,"B","Kho B").unwrap();
        let g=catalog::save_group(&db,None,"Nhom ong",Some(a)).unwrap(); let p=catalog::save_product(&db,None,"P","Ong gia","",None,Some(g),Some(a),"cai").unwrap(); let u=catalog::units(&db,p).unwrap()[0].id;
        let s=purchasing::save_supplier(&db,None,"SUP","NCC gia").unwrap();
        purchasing::create_purchase(&mut db,s,10,"quantity",0,0,0,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:a,paid_quantity:10_000,free_quantity:0,goods_value:1_000_000,value_weight:1_000_000}]).unwrap();
        purchasing::create_purchase(&mut db,s,11,"quantity",0,0,0,vec![purchasing::PurchaseInputLine{product_id:p,warehouse_id:b,paid_quantity:5_000,free_quantity:0,goods_value:600_000,value_weight:600_000}]).unwrap();
        (db,a,b,g,p,u)
    }
    fn line(p:i64,w:i64,u:i64,q:i64,price:i64)->sales::SaleInputLine { sales::SaleInputLine{product_id:p,warehouse_id:w,unit_id:u,quantity_milli:q,unit_price:price} }

    #[test] fn total_stock_filters_and_values_sum_multiple_warehouses() { let (db,a,b,g,p,_)=setup(); let all=total_warehouse(&db,None,None,20).unwrap(); assert_eq!(all[0].quantity_milli,15_000); assert_eq!(all[0].stock_value,1_600_000); assert_eq!(total_warehouse(&db,Some(a),None,20).unwrap()[0].quantity_milli,10_000); assert_eq!(total_warehouse(&db,Some(b),Some(g),20).unwrap()[0].stock_value,600_000); assert_eq!(total_warehouse(&db,None,None,10).unwrap().len(),0); assert_eq!(p,all[0].product_id); }
    #[test] fn revenue_product_and_industry_subtract_traceable_returns_and_honor_boundaries() { let (mut db,a,b,_g,p,u)=setup(); let s1=sales::create_sale(&mut db,1,"retail",20,0,0,vec![line(p,a,u,1_000,200_000)]).unwrap(); let _s2=sales::create_sale(&mut db,1,"retail",21,0,0,vec![line(p,b,u,1_000,300_000)]).unwrap(); let sl:i64=db.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[s1],|r|r.get(0)).unwrap(); transfers::create_return(&mut db,"r",22,Some(1),"customer",vec![transfers::ReturnLine{product_id:p,warehouse_id:a,quantity_milli:500,original_sale_line_id:Some(sl),damaged:false}]).unwrap(); let rows=revenue_by_product(&db,20,22).unwrap(); assert_eq!((rows[0].revenue,rows[0].returns,rows[0].net_revenue),(500_000,0,500_000)); let rows=revenue_by_product(&db,20,23).unwrap(); assert_eq!((rows[0].revenue,rows[0].returns,rows[0].net_revenue),(500_000,100_000,400_000)); assert_eq!(revenue_by_industry(&db,20,23).unwrap().iter().map(|x|x.net_revenue).sum::<i64>(),400_000); let a=profit(&db,20,23).unwrap(); let b=crate::ledgers::profit_for_period(&db,20,23).unwrap(); assert_eq!((a.revenue,a.returns,a.cost_of_goods,a.expenses,a.profit),(b.revenue,b.returns,b.cost_of_goods,b.expenses,b.profit)); assert_eq!(profit(&db,20,20).unwrap().revenue,0); }
    #[test] fn movement_reconciles_opening_plus_in_minus_out_with_transfer_and_return() { let (mut db,a,b,_g,p,u)=setup(); let sale=sales::create_sale(&mut db,1,"retail",15,0,0,vec![line(p,a,u,2_000,200_000)]).unwrap(); let transfer=transfers::create_transfer(&mut db,"move-1",16,0,vec![transfers::TransferLine{product_id:p,source_warehouse_id:a,receiving_warehouse_id:b,quantity_milli:2_000}]).unwrap(); transfers::confirm_receipt(&mut db,transfer,17).unwrap(); let sl:i64=db.query_row("SELECT id FROM sale_lines WHERE sale_id=?1",[sale],|r|r.get(0)).unwrap(); transfers::create_return(&mut db,"return-1",18,Some(1),"customer",vec![transfers::ReturnLine{product_id:p,warehouse_id:b,quantity_milli:500,original_sale_line_id:Some(sl),damaged:false}]).unwrap(); let out=stock_movement(&db,15,20,Some(a),None).unwrap()[0].clone(); assert_eq!((out.opening_quantity_milli,out.inbound_quantity_milli,out.outbound_quantity_milli,out.closing_quantity_milli),(10_000,0,4_000,6_000)); let received=stock_movement(&db,15,20,Some(b),None).unwrap()[0].clone(); assert_eq!((received.inbound_quantity_milli,received.closing_quantity_milli),(2_500,7_500)); assert_eq!(stock_movement(&db,20,20,None,None).unwrap().iter().map(|x|x.inbound_quantity_milli+x.outbound_quantity_milli).sum::<i64>(),0); }
    #[test] fn ageing_summary_reuses_per_party_buckets_and_empty_profit_is_zero() { let (db,_a,_b,_g,_p,_u)=setup(); let customer=customer_ageing(&db,100).unwrap(); assert_eq!(customer[0].total,0); let supplier=supplier_ageing(&db,100).unwrap(); assert_eq!(supplier[0].total,1_600_000); let p=profit(&db,50,50).unwrap(); assert_eq!((p.revenue,p.returns,p.cost_of_goods,p.expenses,p.profit),(0,0,0,0,0)); }
}

/// Each fact is a separate paging row; large payment histories cannot exceed
/// the per-row transport bound. None represents even a party with zero debt.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AgeingSnapshotRow {
    pub customer: bool,
    pub code: String,
    pub name: String,
    pub fact: Option<ledgers::AgeingFact>,
}

pub(crate) fn ageing_snapshot(db:&Connection) -> rusqlite::Result<Vec<AgeingSnapshotRow>> {
    let mut rows=Vec::new();
    for (customer,table) in [(true,"customers"),(false,"suppliers")] {
        let mut stmt=db.prepare(&format!("SELECT id,code,name FROM {table} ORDER BY code"))?;
        let parties=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for (id,code,name) in parties {
            rows.push(AgeingSnapshotRow {customer,code:code.clone(),name:name.clone(),fact:None});
            for fact in ledgers::ageing_facts(db,customer,id,None)? {
                rows.push(AgeingSnapshotRow {customer,code:code.clone(),name:name.clone(),fact:Some(fact)});
            }
        }
    }
    Ok(rows)
}

fn cached_ageing(db:&Connection,customer:bool,as_of:i64) -> rusqlite::Result<Vec<AgeingSummary>> {
    use rusqlite::OptionalExtension;
    if crate::sync::state_value(db,"ageing_snapshot_id")?.is_none() {
        return Err(rusqlite::Error::InvalidParameterName("Chưa đủ dữ liệu tuổi nợ: chưa kéo đủ ảnh chụp công nợ từ máy chủ; hãy đồng bộ với máy chủ đã cập nhật.".into()));
    }
    let mut stmt=db.prepare("SELECT payload FROM sync_ageing_rows ORDER BY row_index")?;
    let rows=stmt.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut parties=std::collections::BTreeMap::<String,(String,Vec<ledgers::AgeingFact>)>::new();
    for raw in rows {
        let row:AgeingSnapshotRow=serde_json::from_str(&raw).map_err(|_|rusqlite::Error::InvalidQuery)?;
        if row.customer!=customer {continue;}
        let party=parties.entry(row.code).or_insert((row.name,Vec::new()));
        if let Some(fact)=row.fact {party.1.push(fact);}
    }
    parties.into_iter().map(|(code,(name,facts))| {
        let table=if customer {"customers"}else{"suppliers"};
        // Unknown remote parties still appear, identified by business code.
        let party_id=db.query_row(&format!("SELECT id FROM {table} WHERE code=?1"),[&code],|r|r.get(0)).optional()?.unwrap_or(0);
        let buckets=ledgers::ageing_from_facts(&facts,as_of);
        let total=buckets.iter().map(|b|b.amount).sum();
        Ok(AgeingSummary {party_id,code,name,buckets,total})
    }).collect()
}

pub(crate) fn cached_party_ageing(db:&Connection,customer:bool,id:i64,as_of:i64)->rusqlite::Result<Vec<ledgers::AgeingBucket>> {
    let table=if customer {"customers"}else{"suppliers"};
    let code:String=db.query_row(&format!("SELECT code FROM {table} WHERE id=?1"),[id],|r|r.get(0))?;
    Ok(cached_ageing(db,customer,as_of)?.into_iter().find(|r|r.code==code)
        .map(|r|r.buckets).unwrap_or_else(||ledgers::ageing_from_facts(&[],as_of)))
}

#[derive(Debug, Serialize)]
pub struct AgeingReport {
    pub status: String,
    pub reasons: Vec<String>,
    pub snapshot_at: Option<i64>,
    pub snapshot_id: Option<String>,
    pub pending_openings: i64,
    pub rows: Vec<AgeingSummary>,
    pub total: Option<i64>,
}

pub fn ageing_report(db:&Connection,customer:bool,as_of:i64)->rusqlite::Result<AgeingReport> {
    let paired=crate::sync::is_paired_client(db)?;
    let mut report=AgeingReport {status:"complete".into(),reasons:Vec::new(),snapshot_at:None,
        snapshot_id:None,pending_openings:0,rows:Vec::new(),total:None};
    if paired {
        report.snapshot_id=crate::sync::state_value(db,"ageing_snapshot_id")?;
        report.snapshot_at=crate::sync::state_value(db,"ageing_snapshot_at")?.and_then(|v|v.parse().ok());
        let party=if customer {"customer"}else{"supplier"};
        report.pending_openings=db.query_row(&format!("SELECT COUNT(*) FROM {party}_opening_entries"),[],|r|r.get(0))?;
        if report.pending_openings>0 {
            report.reasons.push(format!("Có {} nợ đầu kỳ tại máy này chờ đối soát; chưa tính vào báo cáo toàn hệ thống. Không tự động đồng bộ hoặc xác nhận các khoản này.",report.pending_openings));
        }
        let pending:i64=db.query_row("SELECT COUNT(*) FROM sync_outbox WHERE status<>'acked'",[],|r|r.get(0))?;
        if pending>0 {report.reasons.push(format!("Còn {pending} phiếu chưa được máy chủ xác nhận hoặc đang xung đột; chưa tính vào ảnh chụp toàn hệ thống."));}
        if crate::sync::state_value(db,"ageing_pull_state")?.as_deref()!=Some("complete") {
            report.reasons.push("Lần kéo gần nhất chưa hoàn tất hoặc máy chủ chưa cung cấp dữ liệu tuổi nợ; hãy đồng bộ lại.".into());
        }
        report.status=if report.snapshot_id.is_none() || pending>0 || report.pending_openings>0 {"incomplete"}else{"stale"}.into();
        report.reasons.insert(0,"Chưa đủ dữ liệu để xác nhận số dư thời gian thực. Chỉ hiển thị bản sao máy chủ tại ảnh chụp đã kéo đủ; khi offline hoặc có chứng từ đến sau, số liệu có thể thay đổi.".into());
        if report.snapshot_id.is_none() {return Ok(report);}
    }
    report.rows=summaries(db,as_of,customer)?;
    let total=report.rows.iter().map(|r|r.total).sum();
    // A cached empty snapshot cannot establish that the whole system has no
    // debt now. Withhold zero instead of presenting false reassurance offline.
    report.total=if paired && total==0 {None}else{Some(total)};
    Ok(report)
}
