//! Exact weighted-average inventory costing in integer đồng and milli-units.

use std::collections::HashMap;

pub type Dong = i64;
pub type MilliQty = i64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AllocationBasis {
    Value,
    Quantity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PurchaseLine {
    pub product: String,
    /// Paid quantity in thousandths of a base unit.
    pub paid_quantity: MilliQty,
    /// Free quantity in thousandths of a base unit. Its cost is funded by the paid quantity.
    pub free_quantity: MilliQty,
    /// Extended purchase price before free goods, freight, and discount.
    pub goods_value: Dong,
    /// Allocation weight when the document uses value basis.
    pub value_weight: Dong,
}

impl PurchaseLine {
    /// Total stock received, including free goods.
    pub fn received_quantity(&self) -> Result<MilliQty, CostError> {
        self.paid_quantity.checked_add(self.free_quantity).ok_or(CostError::Overflow)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub product: String,
    /// Total received quantity, including free goods.
    pub quantity: MilliQty,
    pub amount: Dong,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PurchaseAllocation {
    pub basis: AllocationBasis,
    pub lines: Vec<Allocation>,
}

/// Allocate signed integer đồng proportionally. Ties go to earlier input rows,
/// making the result deterministic and ensuring the parts sum to `total`.
pub fn largest_remainder(total: Dong, weights: &[u64]) -> Result<Vec<Dong>, CostError> {
    if weights.is_empty() {
        return if total == 0 { Ok(Vec::new()) } else { Err(CostError::NoAllocationWeights) };
    }
    let sum: u128 = weights.iter().map(|&w| w as u128).sum();
    if sum == 0 {
        return if total == 0 { Ok(vec![0; weights.len()]) } else { Err(CostError::NoAllocationWeights) };
    }
    let magnitude = (total as i128).unsigned_abs();
    let mut rows: Vec<(usize, u128, u128)> = weights.iter().enumerate().map(|(i, &w)| {
        let numerator = magnitude * w as u128;
        (i, numerator / sum, numerator % sum)
    }).collect();
    let floor_sum: u128 = rows.iter().map(|r| r.1).sum();
    let remaining = magnitude - floor_sum;
    let mut ranked: Vec<usize> = (0..rows.len()).collect();
    ranked.sort_by(|&a, &b| rows[b].2.cmp(&rows[a].2).then_with(|| a.cmp(&b)));
    for &i in ranked.iter().take(remaining as usize) { rows[i].1 += 1; }
    let sign = if total < 0 { -1i128 } else { 1i128 };
    Ok(rows.into_iter().map(|r| (r.1 as i128 * sign) as Dong).collect())
}

/// Allocate freight/handling and discount, retaining the chosen basis in the
/// caller's purchase event. Discounts are represented as positive amounts and
/// subtracted from each line's goods plus landed cost.
pub fn allocate_purchase(
    lines: &[PurchaseLine], basis: AllocationBasis, freight: Dong, discount: Dong,
) -> Result<PurchaseAllocation, CostError> {
    if freight < 0 || discount < 0 { return Err(CostError::NegativePurchaseAdjustment); }
    let weights: Vec<u64> = lines.iter().map(|line| match basis {
        AllocationBasis::Value => line.value_weight.max(0) as u64,
        AllocationBasis::Quantity => line.paid_quantity.saturating_add(line.free_quantity).max(0) as u64,
    }).collect();
    let freight_parts = largest_remainder(freight, &weights)?;
    let discount_parts = largest_remainder(discount, &weights)?;
    let allocated = lines.iter().enumerate().map(|(i, line)| {
        let quantity = line.received_quantity()?;
        if line.paid_quantity <= 0 || line.free_quantity < 0 || quantity <= 0 || line.goods_value < 0 { return Err(CostError::InvalidPurchaseLine); }
        let amount = line.goods_value.checked_add(freight_parts[i]).and_then(|v| v.checked_sub(discount_parts[i])).ok_or(CostError::Overflow)?;
        if amount < 0 { return Err(CostError::NegativeLineAmount); }
        Ok(Allocation { product: line.product.clone(), quantity,
            amount })
    }).collect::<Result<Vec<_>, _>>()?;
    Ok(PurchaseAllocation { basis, lines: allocated })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Balance { pub quantity: MilliQty, pub value: Dong }

impl Default for Balance { fn default() -> Self { Self { quantity: 0, value: 0 } } }

impl Balance {
    /// Display-only unit cost, rounded half up to whole đồng.
    pub fn displayed_unit_cost(&self) -> Dong {
        if self.quantity == 0 { return 0; }
        round_ratio(self.value as i128 * 1000, self.quantity as i128) as Dong
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EventKind {
    Purchase { quantity: MilliQty, value: Dong },
    /// Append-only correction to a previously recorded purchase.
    PurchaseAdjustment { quantity: MilliQty, value: Dong },
    Sale { quantity: MilliQty },
    /// `original_sale_total_cost` is the total dong value to restore for this returned quantity.
    Return { quantity: MilliQty, original_sale_total_cost: Option<Dong>, damaged: bool },
    /// Restore a proportional share of the original sale's replayed cost.
    /// The caller has already selected the receiving (possibly damaged) warehouse.
    TraceableReturn { quantity: MilliQty, original_sale_entry_id: String, original_quantity: MilliQty, fallback_value: Dong },
    /// Caller supplies the currently in-stock and already-sold quantities for
    /// this purchase lot; the amount is split proportionally and exactly.
    LateFreight { in_stock_quantity: MilliQty, sold_quantity: MilliQty, amount: Dong },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LedgerEntry {
    pub document_time: i64,
    pub document_id: String,
    pub entry_id: String,
    pub warehouse: String,
    pub product: String,
    pub kind: EventKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppliedEntry {
    pub entry_id: String,
    pub warehouse: String,
    pub product: String,
    pub quantity_delta: MilliQty,
    pub value_delta: Dong,
    pub cost_adjustment: Dong,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayResult {
    pub balances: HashMap<(String, String), Balance>,
    pub applied: Vec<AppliedEntry>,
    /// Most recent meaningful weighted-average cost, retained through zero or
    /// negative stock for the SPEC §4.1 negative-stock rule.
    pub latest_cost: HashMap<(String, String), (Dong, MilliQty)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CostError { NoAllocationWeights, NegativePurchaseAdjustment, NegativeLineAmount, InvalidPurchaseLine, InvalidQuantity, NoCostHistory, Overflow }

pub fn replay_ledger(entries: &[LedgerEntry]) -> Result<ReplayResult, CostError> {
    let mut ordered = entries.to_vec();
    ordered.sort_by(|a,b| a.document_time.cmp(&b.document_time).then(a.document_id.cmp(&b.document_id)).then(a.entry_id.cmp(&b.entry_id)));
    let mut balances: HashMap<(String,String), Balance> = HashMap::new();
    // Ratio from the most recent positive, meaningful balance. Retain it when
    // quantity reaches zero (including a zero balance with value residue).
    let mut latest_cost: HashMap<(String,String), (Dong, MilliQty)> = HashMap::new();
    let mut applied = Vec::new();
    let mut sale_costs: HashMap<String, Dong> = HashMap::new();
    let mut returned: HashMap<String, (MilliQty, Dong)> = HashMap::new();
    for e in ordered {
        let key = (e.warehouse.clone(), e.product.clone());
        let b = balances.entry(key.clone()).or_default();
        let mut qd = 0; let vd: Dong; let mut adjustment = 0;
        match e.kind {
            EventKind::Purchase { quantity, value } => {
                if quantity <= 0 || value < 0 { return Err(CostError::InvalidQuantity); }
                qd = quantity; vd = value;
                b.quantity = b.quantity.checked_add(qd).ok_or(CostError::Overflow)?;
                b.value = b.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if b.quantity > 0 { latest_cost.insert(key.clone(), (b.value, b.quantity)); }
            }
            EventKind::PurchaseAdjustment { quantity, value } => {
                if quantity == 0 || (quantity > 0 && value < 0) || (quantity < 0 && value > 0) { return Err(CostError::InvalidQuantity); }
                qd = quantity; vd = value;
                b.quantity = b.quantity.checked_add(qd).ok_or(CostError::Overflow)?;
                b.value = b.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if b.quantity > 0 { latest_cost.insert(key.clone(), (b.value, b.quantity)); }
            }
            EventKind::Sale { quantity } => {
                if quantity <= 0 { return Err(CostError::InvalidQuantity); }
                let take = quantity.min(b.quantity.max(0));
                let value_take = if take == b.quantity && take > 0 { b.value } else if take > 0 { round_ratio(b.value as i128 * take as i128, b.quantity as i128) as Dong } else { 0 };
                let short = quantity - take;
                let short_cost = if short == 0 { 0 } else { let (v,q)=latest_cost.get(&key).ok_or(CostError::NoCostHistory)?; round_ratio(*v as i128 * short as i128, *q as i128) as Dong };
                qd = -quantity; vd = -value_take - short_cost;
                sale_costs.insert(e.entry_id.clone(), vd.checked_neg().ok_or(CostError::Overflow)?);
                b.quantity = b.quantity.checked_add(qd).ok_or(CostError::Overflow)?;
                b.value = b.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if b.quantity > 0 { latest_cost.insert(key.clone(), (b.value, b.quantity)); }
            }
            EventKind::TraceableReturn { quantity, original_sale_entry_id, original_quantity, fallback_value } => {
                if quantity <= 0 || original_quantity <= 0 || fallback_value < 0 { return Err(CostError::InvalidQuantity); }
                let (returned_quantity, returned_value) = returned.entry(original_sale_entry_id.clone()).or_default();
                let cumulative_quantity = returned_quantity.checked_add(quantity).ok_or(CostError::Overflow)?;
                if cumulative_quantity > original_quantity { return Err(CostError::InvalidQuantity); }
                vd = if let Some(sale_cost) = sale_costs.get(&original_sale_entry_id) {
                    // Allocate the cumulative share, then subtract earlier parts.
                    // At full quantity the target is exactly the sale cost.
                    let cumulative_value = i64::try_from(round_ratio(*sale_cost as i128 * cumulative_quantity as i128, original_quantity as i128)).map_err(|_| CostError::Overflow)?;
                    cumulative_value.checked_sub(*returned_value).ok_or(CostError::Overflow)?
                } else { fallback_value };
                *returned_quantity = cumulative_quantity;
                *returned_value = returned_value.checked_add(vd).ok_or(CostError::Overflow)?;
                qd = quantity;
                b.quantity = b.quantity.checked_add(qd).ok_or(CostError::Overflow)?;
                b.value = b.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if b.quantity > 0 { latest_cost.insert(key.clone(), (b.value, b.quantity)); }
            }
            EventKind::Return { quantity, original_sale_total_cost, damaged } => {
                if quantity <= 0 { return Err(CostError::InvalidQuantity); }
                let target = if damaged { format!("{}::NON_SELLABLE", e.warehouse) } else { e.warehouse.clone() };
                let target_key = (target.clone(), e.product.clone());
                let target_balance = balances.entry(target_key.clone()).or_default();
                let value = if let Some(total_cost) = original_sale_total_cost { total_cost } else { let (v,q)=latest_cost.get(&target_key).copied().unwrap_or((target_balance.value,target_balance.quantity)); if q == 0 { return Err(CostError::NoCostHistory); } round_ratio(v as i128 * quantity as i128, q as i128) as Dong };
                qd = quantity; vd = value;
                target_balance.quantity = target_balance.quantity.checked_add(qd).ok_or(CostError::Overflow)?;
                target_balance.value = target_balance.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if target_balance.quantity > 0 { latest_cost.insert(target_key, (target_balance.value, target_balance.quantity)); }
                applied.push(AppliedEntry { entry_id: e.entry_id, warehouse: target, product: e.product, quantity_delta: qd, value_delta: vd, cost_adjustment: 0 });
                continue;
            }
            EventKind::LateFreight { in_stock_quantity, sold_quantity, amount } => {
                if in_stock_quantity < 0 || sold_quantity < 0 || amount < 0 { return Err(CostError::InvalidQuantity); }
                let parts = largest_remainder(amount, &[in_stock_quantity as u64, sold_quantity as u64])?;
                vd = parts[0]; adjustment = parts[1];
                b.value = b.value.checked_add(vd).ok_or(CostError::Overflow)?;
                if b.quantity > 0 { latest_cost.insert(key.clone(), (b.value, b.quantity)); }
            }
        }
        applied.push(AppliedEntry { entry_id: e.entry_id, warehouse: e.warehouse, product: e.product, quantity_delta: qd, value_delta: vd, cost_adjustment: adjustment });
    }
    Ok(ReplayResult { balances, applied, latest_cost })
}

fn round_ratio(numerator: i128, denominator: i128) -> i128 {
    if denominator == 0 { return 0; }
    let negative = (numerator < 0) != (denominator < 0);
    let n = numerator.abs(); let d = denominator.abs();
    let rounded = (n + d / 2) / d;
    if negative { -rounded } else { rounded }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(time:i64, doc:&str, id:&str, wh:&str, kind:EventKind)->LedgerEntry { LedgerEntry { document_time:time, document_id:doc.into(), entry_id:id.into(), warehouse:wh.into(), product:"P".into(), kind } }

    #[test]
    fn traceable_return_before_original_sale_uses_recorded_fallback_deterministically() {
        let mut entries=vec![
            ev(1,"p","p","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),
            ev(2,"r","r","W",EventKind::TraceableReturn{quantity:1_000,original_sale_entry_id:"s".into(),original_quantity:1_000,fallback_value:75_000}),
            ev(3,"s","s","W",EventKind::Sale{quantity:1_000}),
        ];
        let replay=replay_ledger(&entries).unwrap();
        assert_eq!(replay.applied[1].value_delta,75_000);
        entries.reverse();
        assert_eq!(replay_ledger(&entries).unwrap(),replay);
    }

    #[test]
    fn traceable_return_cumulative_rounding_restores_every_dong() {
        let mut entries=vec![
            ev(1,"p","p","W",EventKind::Purchase{quantity:3_000,value:100}),
            ev(2,"s","s","W",EventKind::Sale{quantity:3_000}),
        ];
        for i in 0..3 {
            entries.push(ev(3+i,"r",&format!("r{i}"),"W",EventKind::TraceableReturn{quantity:1_000,original_sale_entry_id:"s".into(),original_quantity:3_000,fallback_value:1}));
        }
        let replay=replay_ledger(&entries).unwrap();
        assert_eq!(replay.applied[2..].iter().map(|e|e.value_delta).collect::<Vec<_>>(),vec![33,34,33]);
        assert_eq!(replay.balances[&("W".into(),"P".into())],Balance{quantity:3_000,value:100});
    }

    #[test] fn weighted_average_is_total_value_based() {
        let r = replay_ledger(&[ev(1,"a","1","W",EventKind::Purchase{quantity:10_000,value:1_000_000}), ev(2,"b","2","W",EventKind::Purchase{quantity:20_000,value:2_600_000})]).unwrap();
        let b=&r.balances[&(String::from("W"),String::from("P"))]; assert_eq!((b.quantity,b.value,b.displayed_unit_cost()),(30_000,3_600_000,120_000));
    }
    #[test] fn free_goods_spread_paid_value_over_all_received_units() {
        let line=PurchaseLine{product:"P".into(),paid_quantity:10_000,free_quantity:1_000,goods_value:1_000_000,value_weight:1_000_000}; let allocation=allocate_purchase(&[line],AllocationBasis::Value,0,0).unwrap(); assert_eq!((allocation.lines[0].quantity,allocation.lines[0].amount),(11_000,1_000_000)); let r=replay_ledger(&[ev(1,"a","1","W",EventKind::Purchase{quantity:allocation.lines[0].quantity,value:allocation.lines[0].amount})]).unwrap(); let b=&r.balances[&(String::from("W"),String::from("P"))]; assert_eq!((b.quantity,b.value),(11_000,1_000_000)); assert_eq!(b.displayed_unit_cost(),90_909);
    }
    #[test] fn largest_remainder_value_and_quantity_with_discount() {
        let lines=vec![PurchaseLine{product:"A".into(),paid_quantity:1_000,free_quantity:0,goods_value:101,value_weight:101},PurchaseLine{product:"B".into(),paid_quantity:2_000,free_quantity:0,goods_value:203,value_weight:203},PurchaseLine{product:"C".into(),paid_quantity:3_000,free_quantity:0,goods_value:307,value_weight:307}];
        for basis in [AllocationBasis::Value,AllocationBasis::Quantity] { let out=allocate_purchase(&lines,basis,17,5).unwrap(); assert_eq!(out.basis,basis); assert_eq!(out.lines.iter().map(|x|x.amount).sum::<i64>(),611+17-5); }
        assert_eq!(largest_remainder(5,&[1,1,1]).unwrap(),vec![2,2,1]);
    }
    #[test] fn discount_cannot_make_a_purchase_line_negative() {
        let line=PurchaseLine{product:"A".into(),paid_quantity:1_000,free_quantity:0,goods_value:10,value_weight:1};
        assert_eq!(allocate_purchase(&[line],AllocationBasis::Value,0,11),Err(CostError::NegativeLineAmount));
    }
    #[test] fn negative_sale_replays_in_document_order_and_rebalances() {
        let entries=vec![ev(1,"old","b1","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),ev(2,"sale","s","W",EventKind::Sale{quantity:12_000}),ev(3,"buy","b2","W",EventKind::Purchase{quantity:10_000,value:1_000_000})];
        let r=replay_ledger(&entries).unwrap(); let b=&r.balances[&(String::from("W"),String::from("P"))]; assert_eq!((b.quantity,b.value,b.displayed_unit_cost()),(8_000,800_000,100_000));
        let neg=replay_ledger(&entries[..2]).unwrap(); let n=&neg.balances[&(String::from("W"),String::from("P"))]; assert_eq!((n.quantity,n.value),(-2_000,-200_000));
    }
    #[test] fn returns_use_original_or_current_cost_and_damage_uses_separate_warehouse() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),ev(2,"s","s","W",EventKind::Sale{quantity:2_000}),ev(3,"r1","r1","W",EventKind::Return{quantity:1_000,original_sale_total_cost:Some(100_000),damaged:false}),ev(4,"r2","r2","W",EventKind::Return{quantity:1_000,original_sale_total_cost:None,damaged:false}),ev(5,"r3","r3","W",EventKind::Return{quantity:1_000,original_sale_total_cost:Some(100_000),damaged:true})]).unwrap();
        assert_eq!(r.balances[&(String::from("W"),String::from("P"))],Balance{quantity:10_000,value:1_000_000}); assert_eq!(r.balances[&(String::from("W::NON_SELLABLE"),String::from("P"))],Balance{quantity:1_000,value:100_000});
    }
    #[test] fn late_freight_splits_exactly_between_stock_and_period_adjustment() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),ev(2,"f","f","W",EventKind::LateFreight{in_stock_quantity:3_000,sold_quantity:7_000,amount:101})]).unwrap(); assert_eq!(r.applied[1].value_delta,30); assert_eq!(r.applied[1].cost_adjustment,71); assert_eq!(r.balances[&(String::from("W"),String::from("P"))].value,1_000_030);
    }
    #[test] fn late_freight_updates_average_used_for_later_negative_sale() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),ev(2,"f","f","W",EventKind::LateFreight{in_stock_quantity:10_000,sold_quantity:0,amount:500_000}),ev(3,"s","s","W",EventKind::Sale{quantity:11_000})]).unwrap();
        assert_eq!(r.applied[2].value_delta,-1_650_000);
        assert_eq!(r.balances[&(String::from("W"),String::from("P"))],Balance{quantity:-1_000,value:-150_000});
    }
    #[test] fn return_updates_average_used_for_later_negative_sale() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:10_000,value:1_000_000}),ev(2,"s1","s1","W",EventKind::Sale{quantity:10_000}),ev(3,"r","r","W",EventKind::Return{quantity:1_000,original_sale_total_cost:Some(200_000),damaged:false}),ev(4,"s2","s2","W",EventKind::Sale{quantity:2_000})]).unwrap();
        assert_eq!(r.applied[3].value_delta,-400_000);
        assert_eq!(r.balances[&(String::from("W"),String::from("P"))],Balance{quantity:-1_000,value:-200_000});
    }
    #[test] fn zero_quantity_residual_value_keeps_last_meaningful_average() {
        let r=replay_ledger(&[ev(1,"p1","p1","W",EventKind::Purchase{quantity:10_000,value:100_000}),ev(2,"s1","s1","W",EventKind::Sale{quantity:12_000}),ev(3,"p2","p2","W",EventKind::Purchase{quantity:2_000,value:300_000}),ev(4,"s2","s2","W",EventKind::Sale{quantity:1_000})]).unwrap();
        assert_eq!(r.balances[&(String::from("W"),String::from("P"))],Balance{quantity:-1_000,value:270_000});
        assert_eq!(r.applied[3].value_delta,-10_000);
    }
    #[test] fn negative_sale_without_any_cost_history_is_explicit_error() {
        assert_eq!(replay_ledger(&[ev(1,"s","s","W",EventKind::Sale{quantity:1_000})]),Err(CostError::NoCostHistory));
    }
    #[test] fn fractional_milli_units_cost_exactly() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:2_375,value:237_500})]).unwrap(); let b=&r.balances[&(String::from("W"),String::from("P"))]; assert_eq!((b.quantity,b.value,b.displayed_unit_cost()),(2_375,237_500,100_000));
    }
    #[test] fn selling_to_zero_clears_all_value_without_residue() {
        let r=replay_ledger(&[ev(1,"p","p","W",EventKind::Purchase{quantity:3_000,value:100}),ev(2,"s","s","W",EventKind::Sale{quantity:3_000})]).unwrap(); let b=&r.balances[&(String::from("W"),String::from("P"))]; assert_eq!((b.quantity,b.value),(0,0));
    }
}
