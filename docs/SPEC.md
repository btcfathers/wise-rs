# WISE — Specification

WISE (Warehouse, Inventory, Sales, Expenses) is business-management software
for electrical, plumbing and sanitary-ware retailers. Rust + Tauri, one
codebase building for Windows, macOS and Linux. Public repository; no real
business data, credentials or server addresses may ever be committed.

## 1. Deployment model: server / client, offline-first

- One installer. On first run the user picks a role:
  - **Server**: holds the shared database, still sells like any till, runs
    24/7. No separate PostgreSQL or other service to install; SQLite inside
    the app. Sleep must be disabled on that machine; a UPS and automatic
    backup to another location are recommended in the setup guide.
  - **Client**: connects to the server, typically over Tailscale (no router
    port forwarding). When the network is down the client must still sell,
    issue stock and print invoices; documents sync automatically when the
    connection returns.
- Every machine keeps a local SQLite database. Online, the server validates
  and deducts stock immediately and other machines see it almost at once.
- A headless server mode (for a homelab) may be added later; not in v1.

### Offline and sync rules

- Protocol: versioned HTTP/JSON over a trusted Tailscale/LAN network, using
  `/api/v1/sync/push` and `/api/v1/sync/pull`. A server listener binds only to
  a user-configured Tailscale/LAN address, never `0.0.0.0` by default; router
  port forwarding is never required. Any listener must limit request body
  size, set read timeouts, and have a localhost loopback test. Transport and
  sync logic are separate so the same logic can be used by a client and an
  eventual HTTP listener.
- Pairing codes are single-use, expire after 10 minutes, and only their hashes
  are stored. A client exchanges one for a random long-lived device token;
  only its hash is stored. Devices can be revoked individually and revoked
  tokens cannot push or pull. SQLite `randomblob` supplies randomness. Token and pairing-code hashes use SHA-256; it is not a password KDF and is
  used only for high-entropy random values.
- Each offline document has a globally unique ID and a stable printed number
  in the form `BH-<short-device-code>-<monotonic-local-sequence>`. The local
  sequence increments transactionally and is never reused, including after
  cancellation. The server preserves this printed number.
- Sync envelopes carry `protocol_version`. A server accepts its current
  version and the immediately previous version, rejects newer versions with
  a Vietnamese update message, and ignores unknown additive fields within
  the same major version.
- Documents identify warehouses, products, customers, and suppliers by
  stable business code and include name snapshots; local auto-increment IDs
  are not cross-device identity. If a referenced business code is missing on
  the server, the document is rejected with a reason in its acknowledgement.
  Each document is applied atomically; one failed document does not prevent
  other documents in the batch from being acknowledged.
- After each push batch the server replays the append-only stock ledger in
  document date/time order (stable tie-break on the global document ID) and
  refreshes balances plus per-line cost adjustments for synced sales, so final
  cost figures are identical regardless of arrival order (see §4.1). The
  ledger itself is never edited.
- A client marks a document acknowledged only after the server ack; rejected
  documents stay queued with a Vietnamese reason. Pull returns the stock
  snapshot, its timestamp, the negative-stock reconciliation list and
  warehouse confirmations; unacknowledged local documents are never
  overwritten. The client shows pending count, last successful sync and the
  stock snapshot time.
- Cross-warehouse issue: each client may configure its home warehouse code.
  A sale issuing from a different warehouse while offline is marked
  "awaiting warehouse confirmation" with the stock snapshot time shown; the
  issuing warehouse confirms on the server and the confirmation returns on
  the next pull.

- Each document created offline carries a globally unique ID; sync is
  idempotent — re-sending never duplicates a document.
- Cost figures computed offline are provisional. The server recomputes cost
  after receiving all documents, and the result must be identical regardless
  of the order in which offline documents arrive.
- Negative stock: selling below zero is allowed with a clear warning (the
  goods may physically be there while the records lag). After sync, the app
  produces a list of negative-stock items for reconciliation.
- Issuing from another site's warehouse while offline: the order can be
  created, shows when that warehouse's stock figure was last updated, and is
  marked "awaiting warehouse confirmation". The issuing warehouse confirms
  actual dispatch.

### 1.1 Sync implementation decisions (2026-12-30)

- A client stores its home warehouse business code in local sync settings.
  Any offline sale line issued from a different warehouse is marked awaiting
  confirmation and records the last pulled stock snapshot time. A server
  confirmation updates this state by global document ID.
- A pull returns the server's current stock quantities, negative-stock list,
  and a server snapshot timestamp. Clients store the timestamp and snapshot;
  they do not overwrite local unacknowledged documents.
- Server stock ledger rows for synced documents use the document global ID
  as `document_id`, so replay ordering is stable by (document_time,
  global_id). Recomputed sale line costs are stored in a separate adjustment
  table keyed by global document ID and line index; append-only ledger rows
  and triggers remain unchanged.
- The listener is configured with an explicit bind address and serves the
  versioned push, pull, and pairing endpoints using bounded HTTP requests.

## 2. Warehouses

- The number of warehouses is defined by each user; nothing is hard-coded
  (the first deployment has 26 product-line warehouses, that is data, not
  code). Users can add, rename and retire warehouses; a warehouse with
  history is never deleted, only retired, so old figures stay intact.
- "Industry line" reporting follows the warehouse list: each warehouse is a
  product line (e.g. stainless tanks, solar water heaters).
- The **total warehouse** is a report, not a physical warehouse: total
  quantity per product and total stock value at cost, filterable by
  warehouse, product group and date.
- Each product (or product group) has a default warehouse; a sale line
  auto-selects it and can be overridden. Stock can be issued from any
  warehouse; each line picks its issuing warehouse.
- Transfers between warehouses use an issue document plus a receiving
  confirmation, so goods in transit are never lost on paper. Transferred
  goods carry their cost; any transfer freight is added to cost.

## 3. Catalogue, customers, suppliers

- Multi-unit products with conversion: cable by coil or metre, pipe by
  length or metre, fittings by box or piece; stock deducts in the base unit.
- Fast lookup: accent-insensitive Vietnamese search, by code, by
  specification (e.g. phi 21, phi 27) and by barcode.
- Warranty serial numbers for water heaters, pumps and similar; returns of
  surplus goods from construction sites.
- Pricing tiers: retail, trade (installer), project. Customer types:
  dealer and retail walk-in. Ledgers (receivables/payables) per customer
  and per supplier.
- Legacy data: product/customer/stock/ledger exports from the old software
  are reference only. Opening stock comes from a physical stocktake plus
  most-recent purchase price as opening cost. Legacy customer codes are
  preserved (including leading zeros); legacy code 0 becomes the walk-in
  customer. A stocktake import screen (from spreadsheet) is required.

### 3.1 Stocktake and legacy import decisions (Task 11, 2026-12-31)

- CSV is the default exchange format for v1. The core import API receives CSV
  text and never reads an arbitrary path; an eventual UI may choose the file.
  Excel parsing is not part of Task 11 until a library and its compatibility
  policy are explicitly selected.
- A legacy import is one of five typed CSVs: `products`, `customers`,
  `suppliers`, `customer_debts`, or `supplier_debts`. Headers are required;
  codes are trimmed only at the outside and are otherwise opaque strings, so
  leading zeroes are preserved. Customer code `0` maps to the reserved
  `WALK-IN` customer. Unknown columns are rejected in v1 rather than silently
  discarded. Amounts are integer đồng and quantities are thousandths of the
  base unit.
- Dry-run validates every row and performs no write. A real import uses the
  same validation, inserts valid rows independently, reports invalid rows,
  and uses a hash of the exact typed CSV as its idempotency key. Repeating the
  same import is a no-op. Existing business-code collisions are row errors,
  except the intentional customer-code-0 mapping to `WALK-IN`.
- Legacy stock and stock-value columns are not accepted by the import API.
  Opening stock is created only by a physical stocktake line containing
  warehouse, product, counted quantity and most-recent purchase unit cost.
  The resulting total value must be an exact integer đồng; no hidden rounding
  is allowed. It appends an `opening` stock-ledger entry.
- A later stocktake compares each counted line with the current append-only
  stock ledger and appends a `stocktake_adjustment` containing quantity and
  total-value deltas. The original ledger rows are immutable. Each stocktake
  records a reason and the current Task 10 actor; the normal period and
  authorization guards apply.
- Opening customer and supplier debt is stored as append-only opening ledger
  entries, separate from sale/purchase-linked entries because those existing
  tables require a source document. Customer receivables and supplier
  payables are positive integer đồng balances; later payment/report queries
  include these entries.

## 4. Cost accounting (weighted average)

- Weighted-average cost per product per warehouse. Example: buy 10 at
  100,000đ, then 20 at 130,000đ → cost 120,000đ each.
- Store **total stock value**, not only a rounded unit cost, so rounding
  never drifts the money.
- Landed cost: freight and handling on a purchase are allocated into cost;
  supplier discounts are deducted. Allocation basis (by value or quantity)
  is chosen per purchase document and recorded.
- Free goods: money actually paid is spread over all units received, never
  costed at 0. Buy 10 get 1 free at 100,000đ → 11 units share 1,000,000đ →
  90,909đ each. The purchase form has a "free quantity" field.
- Gross profit per order, product, customer and warehouse; warn when selling
  below cost.
- Net profit = revenue − returns − cost of goods − period expenses.
  Warehouse rent, fuel and wages are period expenses, **not** cost of goods;
  freight for incoming goods **is** cost of goods.

### 4.1 Cost rules confirmed by the owner (2026-12-30)

- **Selling into negative stock**: the sale is costed at the most recent
  weighted-average unit cost, and quantity and stock value go negative by
  the matching amounts. When the replenishing purchase document syncs in,
  the server replays the stock ledger in document date/time order to
  rebalance. Profit shown while stock is negative is provisional.
- **Customer returns**: if the original sale document can be traced, goods
  are restocked at the exact cost charged on that sale; otherwise at the
  current weighted-average cost. Damaged returns go into a separate
  non-sellable warehouse.
- **Late-arriving costs** (e.g. a freight invoice after part of the goods
  are sold): split in proportion to quantity still in stock vs already
  sold. The in-stock share is added to stock value; the sold share is
  booked as a cost adjustment in the current period. Closed periods are
  never restated.
- **Rounding**: money is integer đồng; total stock value is stored, unit
  cost is rounded only for display. Freight/handling allocation and
  supplier discounts use the largest-remainder method so allocations sum
  exactly to the đồng. Fractional quantities allow at most 3 decimal
  places.

### 4.2 Transfers, returns, and warranty serials (2026-12-31)

- A transfer issue immediately deducts quantity and carrying value from the
  source warehouse and posts the same quantity and value to an explicit
  in-transit location for that transfer. Pending quantity and value remain
  visible in stock balances while awaiting receipt. Receipt confirmation
  moves quantity and value from in-transit to the receiving warehouse; it
  does not create a second stock increase.
- Transfer freight is allocated over transfer lines by quantity using the
  largest-remainder method, with input line order as the deterministic tie
  breaker. It increases receiving-warehouse value only when receipt is
  confirmed. The in-transit value remains the source carrying value until
  then. Across source, receiving, and in-transit balances, the transfer
  preserves total value before receipt; after receipt, total value increases
  by exactly the allocated transfer freight.
- Cancelling an unreceived transfer appends reversals that remove its
  in-transit balance and restore the source balance. Cancelling a received
  transfer appends reversals that remove the received balance, including
  allocated transfer freight, and restore the source carrying value. The
  original issue and receipt entries are immutable.
- A customer return records the original sale and sale line when traceable;
  the return quantity for a sale line cannot exceed its sold quantity less
  earlier non-cancelled returns. Traceable goods use the exact cost charged
  on that sale line. Untraceable goods use the current weighted-average cost
  at the selected receiving warehouse. Good goods return to the selected
  sellable warehouse; damaged or scratched goods go to a separate
  non-sellable warehouse and are excluded from sellable stock. Surplus goods
  returned from a construction site use the same return document and costing
  rules, without requiring an original sale.
- Warranty serials are unique across the installation and are recorded at
  purchase intake or sale. A sale serial must belong to the sold product and
  be available in the issuing warehouse. Serial lookup returns product,
  sale document, customer, and sale date when sold. A serial already recorded
  in document history cannot be reused. Cancellation is represented by
  append-only reversal entries and updates the serial's current availability
  without deleting its history.
- Transfer and return documents use the task 6 globally unique document ID
  and local outbox. A document push is idempotent. Offline transfers remain
  awaiting receipt until an explicit receiving-warehouse confirmation is
  synced; successful document delivery alone never confirms receipt.

### 4.3 Ledgers and period expenses decisions (2026-12-31)

- Customer receipts and supplier payments are separate immutable payment documents. Each payment references exactly one original posted sale or purchase document, may be partial, and multiple payments may reference the same original. Cancelling a payment appends a reversal entry and leaves the payment and original document unchanged.
- Net owed per sale or purchase is the sum of its customer or supplier ledger entries plus its linked payment entries. Collections and payments above that current net owed are blocked, including after an immediate payment on the sale or purchase.
- Existing sale and purchase documents do not yet carry a separate due date. Until a later task adds one, ageing uses the original document date as the due-date fallback; ageing boundaries are inclusive: 0 or fewer days is `chua_den_han`, then 1-30, 31-60, 61-90, and over 90 days.
- Period expenses are separate append-only documents with a type, date, integer-dong amount and memo. Rent, fuel and wages are period expenses and never create stock or cost-of-goods entries. Cancelling one appends an expense reversal.
- Profit calculation is exposed as a reusable period query/function, not a report screen in task 8. It uses posted sales revenue minus traceable customer-return value, posted cost of goods, and posted period expenses. A return without an original sale has no sale revenue to reverse.
- Payment and expense documents use the task 6 global ID and outbox. The server accepts the same document only once; a repeated push returns an idempotent acknowledgement without adding another ledger row.
- Cancelling a customer receipt, supplier payment, or expense creates a separate globally unique cancellation document with its own outbox entry. The server applies at most one append-only reversal for the original document; repeated cancellation pushes return an idempotent acknowledgement. A cancellation received before its original is retained safely and applied once when the original arrives, with an explicit accepted/deferred acknowledgement.

## 5. Documents and printing

- Purchase, sale, transfer, return, stocktake and expense documents.
- Sales invoices print on A4 and A5. No VAT invoicing.
- One shared invoice design for both sizes (owner approved 2026-12-30):
  cream background, large teal HOÁ ĐƠN title, issue date, two columns
  (Hoá đơn cho / Thanh toán cho), teal-headed table
  (Mô tả / Số lượng / Đơn giá / Thành tiền) with the issuing warehouse
  under each line, discount / paid / outstanding, large teal total,
  amount in words, buyer/seller signature blocks, seller footer from
  configuration. No tax code, form number, serial or tax lookup code.
  Samples with fake data only: docs/samples/hoa-don-mau-a4.pdf and
  docs/samples/hoa-don-mau-a5.pdf (source: docs/samples/hoa-don-mau.py).
- Cancelling a document requires director approval (see §6); cancelled
  documents stay in the audit trail.

## 6. Roles and audit

- Two roles initially: **director** and **accountant**.
- Accountant: can view cost; cannot edit price lists, cannot close periods;
  document cancellation needs director approval.
- Full audit log: who did what, when, on which machine; no passwords or
  secrets in the log.
- Period closing locks documents in the closed period.

### 6.1 Roles, audit and period-closing decisions (2026-12-31)

- v1 uses a deliberately small local identity model: a local user profile has
  a display name, one of `director` or `accountant`, and a machine ID. The
  current profile is stored in the local SQLite database. A director profile
  has a first-run PIN; SQLite stores only a SHA-256 hash and a random salt,
  never the clear PIN. The PIN is never written to the audit log.
  The first local profile is a director so an installation can be configured;
  changing the current profile is an explicit core command, not a UI-only
  choice.
- Authorization is enforced inside the Rust/core transaction before a write.
  The accountant may read cost and reports and create normal documents, but
  cannot edit price lists or close/reopen periods. The director may perform
  those operations. Existing direct document-cancellation calls become a
  cancellation request for an accountant; they do not post a reversal.
- A cancellation request records the document type/ID, requester, request
  time, decision, director and decision time. Approval atomically appends the
  reversal and changes the original document status; rejection leaves the
  original and stock unchanged. A director cancellation is recorded as an
  immediately approved request in the same transaction.
- `audit_log` is append-only. Each important write records the actor name,
  role, machine ID, database timestamp, action, object type/ID and only safe
  metadata. It never stores passwords, tokens, keys or full sensitive
  document payloads. There is no update/delete API for the log.
- Periods are monthly by default and stored as half-open Unix-second ranges
  `[from, to)`. Closing or reopening requires the director and is audited.
  A closed period rejects creation, editing or cancellation of documents whose
  document time falls in that range. Corrections must use the current open
  period; closed history is never restated.

## 7. Reports

- Total-warehouse report: quantities and stock value at cost.
- Receivables/payables by customer and supplier, with ageing.
- Revenue by product and by industry line (warehouse).
- Profit by month, quarter, year.
- Stock movement (in–out–balance) by warehouse group.

### 7.1 Reporting decisions (2026-12-31)

- Report time ranges are half-open Unix-second intervals `[from, to)`. A
  boundary document belongs to the period whose `from` equals its timestamp;
  a document at `to` belongs to the next period. `from >= to` is an empty
  period and returns zero rows/totals rather than an error.
- The total-warehouse report is a read-only balance-at-time report. Its date
  filter is an `as_of` timestamp and includes ledger entries with
  `document_time < as_of`; it does not create or maintain a total warehouse.
  Optional warehouse and product-group filters are applied before aggregation.
- Report quantities are stored and returned in thousandths of the base unit
  (`quantity_milli`); clients display at most three decimal places. All money
  fields are integer đồng.
- Industry-line reporting groups sales by the issuing warehouse, because the
  warehouse list is the product-line list. A transfer-in-transit warehouse is
  included only when explicitly selected; it is not silently assigned to the
  receiving warehouse.
- Revenue reports reuse the posted sale-line totals (including allocated sale
  discounts) and subtract traceable posted customer returns at the original
  sale-line selling price. A surplus or otherwise untraceable return has no
  sale revenue to reverse, matching `profit_for_period`.
- Profit reports are a thin report query over the existing
  `profit_for_period(from, to)` function. They must not implement a second
  profit calculation. Month, quarter and year boundaries are calendar
  boundaries in Vietnam time (UTC+7), converted to Unix seconds before the
  query.
- Aggregated customer and supplier ageing calls the existing per-party
  ageing calculation and preserves its inclusive buckets and due-date
  fallback. Reports never write or rebuild any ledger.

## 8. Backup, restore, updates

- Automatic scheduled backup of the server database to a user-chosen
  location; restore is a first-class, tested flow with a pre-restore backup.
- App updates must never lose local data; schema migrations are versioned
  and reversible where practical.
- macOS builds are unsigned initially (Gatekeeper warning); signing needs an
  Apple Developer account and is optional for internal use.

### 8.1 Task 12 decisions (2026-12-31)

- A backup is made with SQLite's online backup API while the application
  connection remains open. The result is a verified `.sqlite3` snapshot, a
  sidecar SHA-256 checksum, and a row in the local backup history containing
  its path, Unix timestamp, kind and verification status. Copying the live
  database file is not a supported backup method.
- Automatic backups are disabled until a user chooses a backup directory.
  After configuration, the default interval is 24 hours and the default
  retention is seven generations. Manual backups use the same verified
  snapshot and retention rules. Retention removes the oldest eligible
  snapshot only and never removes the newest snapshot.
- Restore validates the sidecar checksum and SQLite `integrity_check` before
  changing the current database. It then creates a verified `pre_restore`
  backup, restores through SQLite's online backup API, and runs
  `integrity_check` again. A checksum or integrity failure is rejected before
  touching the current database. Restore is authorized only for `director`
  and is audited; the accountant is denied in the core transaction boundary.
- Update checking accepts an externally supplied JSON manifest and compares
  its application version and sync protocol version with the running build.
  It reports a Vietnamese compatibility result but never downloads, replaces
  files, runs migrations, or auto-installs an update. The project owner must
  decide the update host, release publication policy, and signing key before
  an updater endpoint or signed artifact verification is added. The current
  sync compatibility remains the Task 6 rule: current plus immediately
  previous protocol versions are accepted.
- Tauri bundles remain enabled for all targets. CI builds the desktop bundle
  for Windows, macOS and Linux without publishing a release. macOS artifacts
  are intentionally unsigned; the first-open Gatekeeper warning must be
  documented to internal users. No certificate, updater endpoint, or paid
  service is invented by this task.

## 9. Non-goals for v1

- VAT e-invoicing, payroll, multi-company, public cloud hosting,
  customer-facing storefront.
