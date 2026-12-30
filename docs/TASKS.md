# WISE — Implementation tasks

Work one task at a time, in order. Before coding a task, list unclear or
contradictory points in `docs/SPEC.md` for that task. Run the task's checks,
commit, report, stop.

1. **Project skeleton + CI.** Tauri + Rust workspace, SQLite wired in,
   first-run role choice (server/client) stub, GitHub Actions building on
   Windows, macOS and Linux. `.gitignore` data/secret blocks verified.
2. **Cost engine + arithmetic tests.** Weighted-average cost with total
   stock value, landed-cost allocation, supplier discounts, free-goods
   spreading, negative-stock and returns rules from SPEC §4.1. Exhaustive
   numeric tests; this task is reviewed hard before anything builds on it.
3. **Catalogue and warehouses.** Products, multi-unit conversion,
   user-defined warehouses, default warehouse per product/group,
   accent-insensitive search, barcode/spec lookup.
4. **Purchasing.** Purchase documents with free quantity, freight/handling
   allocation, supplier ledger updates.
5. **Sales.** Sale documents, pricing tiers, issuing from any warehouse,
   below-cost warning, A4/A5 invoice printing.
6. **Offline sync.** Local document queue, idempotent sync to server,
   provisional offline cost with server recomputation independent of arrival
   order, negative-stock reconciliation list, cross-warehouse confirmation.
7. **Transfers and returns.** Transfer issue/receipt confirmation, customer
   returns and surplus-goods intake, warranty serials.
8. **Ledgers and expenses.** Customer/supplier receivables and payables,
   payments, period expenses (rent, fuel, wages).
9. **Reports.** Total-warehouse quantities and value at cost, revenue by
   product/industry line, profit month/quarter/year, in–out–balance,
   ledger ageing.
10. **Roles, audit, period closing.** Director/accountant permissions,
    audit log, cancellation approval, period lock.
11. **Stocktake and legacy import.** Spreadsheet import for opening stock
    from physical count, legacy customer codes preserved, walk-in customer.
12. **Backup, restore, packaging, updates.** Scheduled backup, tested
    restore, installers for the three OSes, safe update flow.
