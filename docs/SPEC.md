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

### 1.2 Acceptance items 11/12 startup decisions (2027-01-01)

- Only a successful explicit "Mở máy chủ đồng bộ" action stores
  `machine_role=server` and `server_bind_addr` in the local `sync_state` table.
  The desktop setup reads these settings and opens that same listener without
  requiring browser storage or another click. Unconfigured and client roles
  never auto-listen. Unspecified-interface addresses are rejected; an explicit
  ephemeral port is saved as the actual bound port.
- A startup bind/configuration failure is a Vietnamese runtime status, not a
  fatal setup error. Offline work remains available and manual open can retry.
  Each process owns one listener; repeating open for its bound address succeeds
  without another listener. A different address while listening is refused with
  the active address shown. Failed open/persistence does not replace settings.
- Listener status is process-local, so a stale database cannot claim that a
  listener is running. Existing restore rules keep local `sync_state`
  authoritative and do not import another machine's listener configuration.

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
- Dry-run validates every row and performs no write. A real import inserts
  valid rows independently and reports invalid rows. Repeating the exact typed
  CSV with all rows already posted is a no-op (`already_imported=true`,
  `imported_rows=0`); incomplete debt files retry their failed sources. For `products`,
  `customers` and `suppliers`, idempotency remains the exact typed file hash;
  existing business-code collisions are row errors, except the intentional
  customer-code-0 mapping to `WALK-IN`.
- Both debt kinds require exactly these headers in this order:
  `source_id,code,amount,debt_date`. `source_id` is required, trimmed only at
  the outside, case-sensitive and opaque (including leading zeros). `code`
  must identify an existing party, checked in both dry-run and real import;
  customer debt code `0` maps to `WALK-IN`. `amount` must be strictly positive
  integer đồng. Multiple opening debts for one party are allowed.
- `debt_date` is the required debt origination date (`ngày phát sinh nợ`),
  strictly a real Gregorian date in `YYYY-MM-DD` format (years 0001-9999,
  including leap-year validation). It is stored as `debt_time`, Unix seconds
  at 00:00 UTC: `days_from_civil(debt_date) * 86400`, independent of local
  time zone. Missing date/source headers and invalid or empty fields are
  explicit errors; the old `code,amount` format is no longer accepted.
- Debt idempotency also applies per row by `source_id`, independently scoped
  to `customer_debts` and `supplier_debts` and enforced by a partial unique
  index on each opening table's non-NULL `source_id`. An identical source
  (same party, amount and origination date) in another file is skipped; a
  different party, amount or date is a conflict (`xung đột`) naming the source.
  Nothing overwrites the original entry. Within a file, the first valid
  occurrence wins, later identical occurrences are skipped and conflicting
  occurrences are row errors. Other valid rows still import. Debt files are
  always classified by source, including when their exact typed hash already
  exists. `import_key` and the batch hash are retained for traceability.
  Retrying a partial file after adding a missing party or fixing a transient
  insert failure inserts only previously unsuccessful sources. Batch
  `imported_rows` accumulates successful inserts without changing prior
  opening entries. Unresolved rows remain explicit errors on every retry;
  such a batch never reports `already_imported=true`.
- `ImportReport` fields stay unchanged. For debts, `accepted_rows` counts
  newly importable rows, `skipped_rows` counts identical duplicates, and
  `errors` contains invalid/conflicting rows. A dry-run classifies against
  both the current database and preceding valid file rows, writes nothing,
  and always has `imported_rows=0`. In a real import, `imported_rows` counts
  successful inserts; insert-time failures additionally increment
  `skipped_rows` and appear in `errors`, without reducing `accepted_rows`.
  A completed repeated debt file returns zero accepted/imported rows, counts
  identical sources as skipped and reports `already_imported=true` only if
  it has no errors. The exact-file shortcut for catalogue/party files remains.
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
  payables are positive integer đồng balances. Both ledger and stocktake
  migrations add nullable `source_id` and `debt_time` in place, preserving
  pre-existing rows/balances and allowing repeated migration. Opening imports
  and opening-debt payments/cancellations are local only: they have no outbox
  or offline replication in this item. There is no payment/import UI yet.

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
- Opening debts have separate receipt/payment documents and append-only
  payment entries, each linked to one opening entry. A strictly positive
  integer-dong payment may collect/pay part or all of its remaining net;
  multiple payments are allowed, but overpayment is rejected atomically.
  Cancellation appends the exact positive reversal, changes only the payment
  status to cancelled and preserves the original document and history.
  Double cancellation is an error; restored debt can be paid again. Payment
  content cannot be changed and neither documents nor entries can be deleted.
  Per-party balances and the customer/supplier lists include these payment
  entries. Listing opening debts returns ID, party ID, nullable source/date,
  original amount and remaining net. Creation respects closed periods;
  cancellation requires a director and an open original payment period, and
  is audited.
- Tauri exposes list/create/cancel commands for customer and supplier opening
  payments. Creation generates a global ID in the command transaction using
  the existing local document identity helper. These commands do not enqueue
  sync documents: opening imports, their payments and cancellation reversals
  are not replicated. The sync rules below apply to sale/purchase-linked
  payments and expenses, not these local opening-debt documents.
- Existing sale and purchase documents do not yet carry a separate due date. Until a later task adds one, ageing uses the original document date as the due-date fallback; ageing boundaries are inclusive: 0 or fewer days is `chua_den_han`, then 1-30, 31-60, 61-90, and over 90 days.
- Ageing also includes each opening entry's positive remaining net (original
  amount plus opening-payment/reversal entries effective at or before
  `as_of`), using `debt_time` with the same inclusive boundaries. Legacy rows
  with NULL `debt_time` contribute
  their historical remaining net to `chua_den_han`. Opening-debt list and
  per-party balance APIs continue to return their current remaining nets.
- Period expenses are separate append-only documents with a type, date, integer-dong amount and memo. Rent, fuel and wages are period expenses and never create stock or cost-of-goods entries. Cancelling one appends an expense reversal.
- Profit calculation is exposed as a reusable period query/function, not a report screen in task 8. It uses posted sales revenue minus traceable customer-return value, posted cost of goods, and posted period expenses. A return without an original sale has no sale revenue to reverse.
- Payment and expense documents use the task 6 global ID and outbox. The server accepts the same document only once; a repeated push returns an idempotent acknowledgement without adding another ledger row.
- Cancelling a customer receipt, supplier payment, or expense creates a separate globally unique cancellation document with its own outbox entry. The server applies at most one append-only reversal for the original document; repeated cancellation pushes return an idempotent acknowledgement. A cancellation received before its original is retained safely and applied once when the original arrives, with an explicit accepted/deferred acknowledgement.

### 4.4 Item 5 supplier reconciliation completion (2026-12-31)

- Bounded pull pages carry supplier purchase-linked payable and pending refund
  receivable by business code, including a completeness marker. Clients reject
  an incomplete/older snapshot with an update message and retain the previous
  snapshot and timestamps. Opening imports and opening-debt payments remain
  local as specified in §3.1; they are excluded from the shared payable.
- Local pending/sent/failed purchase and supplier-payment documents keep their
  exact integer-dong deltas over the last shared balance. A supplier payment
  held as a server conflict contributes no second deduction. Its original local
  document, printed number, payload and append-only ledger remain intact.
  Upgrade reconstructs missing derived supplier deltas from immutable local
  document amounts and original mappings, without rewriting history.
- Two offline payments of 60,000 against 100,000 leave 40,000 posted debt after
  the first payment. The second 60,000 is retained as a visible conflict, with
  original printed identity, 40,000 owed and 20,000 excess; receiving this
  evidence does not post the payment. A director on the server may apply at
  most the current remaining debt and designate the rest for refund, or choose
  to refund the entire held payment. Choice and actual receipt are distinct:
  every positive supplier refund remains pending with no receipt time until
  the director explicitly confirms receipt of the money. That confirmation
  records its time and audit once. Both choice and receipt dates must be open.
  Existing customer refund-full behavior is outside this supplier-only item.
- All clients receive supplier payable and remaining refund receivable totals.
  Detailed conflict/refund evidence returns only to the originating device;
  the server retains all evidence. The UI exposes the held/posted amounts,
  refund awaiting receipt versus received, and server reconciliation actions.
- Receiving a document and its durable replay-required marker is one
  transaction. Replay clears that marker only when all derived costs/balances
  commit. Push errors never acknowledge completion; pull also requires pending
  replay to succeed before publishing a complete snapshot. Retry recognizes
  previously received documents and never duplicates a ledger entry. The UI
  never displays unconditional sync completion with pending documents or
  unresolved conflicts. Local provisional documents are preserved on errors.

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
  must have a PIN before it can act as director. Fresh migrations create no
  profile or current actor. The first user explicitly creates a director
  profile and sets a non-empty PIN; the Vietnamese UI blocks application
  entry until setup and confirms the PIN twice. Profile changes remain an
  explicit core command. Accountant behavior after initial setup is unchanged.
  The local session stores its authenticated profile separately from the
  temporary device-token actor used during server sync audit. Migration retains
  valid old sessions but never authenticates a PIN-less default director.
- PINs use the RustCrypto `argon2` crate: Argon2id v19, memory 19,456 KiB,
  two passes, one lane, 32-byte output and a fresh random 16-byte salt. A PHC
  string stored as a BLOB carries algorithm, version, parameters, salt and
  hash; the legacy salt column is cleared. PINs never enter audit or logs.
  Existing SHA-256-plus-salt records are verified only for login, then upgraded
  transactionally to Argon2id before selecting the actor. Failed verification
  leaves the hash and session unchanged and appends failed-auth audit evidence.
- Legacy PIN-less default directors retain their IDs, data and audit history,
  but cannot act. If no director PIN has ever been configured, explicit first
  setup can set a PIN on that active profile or create a new director. Existing
  inactive PIN-bearing profiles also prevent reopening unauthenticated setup.
  Once a PIN exists, creating another director or changing any director PIN
  requires an authenticated director. A restore-locked session cannot perform
  first setup or create a profile, even when an old profile has no PIN; the
  existing restore restrictions remain authoritative. No recovery/reset,
  lockout, or additional PIN length policy is introduced by item 9.
- Authorization is enforced inside the Rust/core transaction before a write.
  The accountant may read cost and reports and create normal documents, but
  cannot edit price lists or close/reopen periods. The director may perform
  those operations. Existing direct document-cancellation calls become a
  cancellation request for an accountant; they do not post a reversal.
- The desktop Tauri boundary also checks the local authenticated session while
  holding the same database mutex as the operation. First-run, signed-out and
  restore-locked sessions cannot read or write business data, including invoice
  reads, catalogue changes, reports, sync and backup. Only `auth_status`,
  `set_current_user` (with its existing setup/login rules) and the stateless
  `check_update_manifest` are available without an active session.
- Manual server open, backup configuration, manual backup export, backup
  status and restore require a director. Pairing-code creation, local device
  pairing, storing pairing credentials and device revocation also require a
  director. Existing accountant business permissions, cancellation requests,
  price/period guards and opening-stock rules are retained. A caller-supplied
  role never grants these permissions.
- Internal startup may open the previously director-approved saved listener
  without a local login, including after restore. It cannot accept a new
  address from IPC. Scheduled backup continues internally using its previously
  approved directory; neither background operation exposes a session-free
  Tauri command for changing settings or exporting data.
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

#### Item 7 / Gate 2 decisions (2026-12-31)

- A closed range `[from, to)` rejects a new document dated in that range,
  a cancellation/replacement whose original document is dated in that range,
  and a reversal/replacement dated in that range. Both original and correction
  dates must be open. This applies in the local core and on server push to
  sales, purchases, customer/supplier payments, expenses, transfers, transfer
  receipts (receipt time), returns and stocktakes. Opening-debt payments and
  their cancellations follow the same local checks and remain local only.
- There is no direct document edit API. Replacing a sale/purchase appends a
  reversal and posts a new document atomically. Failure preserves the posted
  original, stock, debt, history and outbox. Cancellation never deletes or
  rewrites ledger history.
- An accountant cancellation for any supported document, or sale/purchase
  replacement, records a pending request only and returns the Vietnamese
  waiting-for-director message. Replacement inputs, including the proposed
  replacement date, are stored with the request. Requests look up the actual
  original date and reject a locked original before recording anything.
  Only one pending request per document is permitted, across both actions;
  rejection permits a fresh request. Migration preserves every existing
  request ID, status and historical field while removing the former blanket
  uniqueness constraint.
- Only a director may approve/reject. Approval rechecks the original date,
  the decision date and, for replacement, the stored replacement date.
  Cancellation reversals use the decision date; replacement reversals and
  replacements use the stored proposed date. Approval executes the correction,
  changes the request status, writes audit and enqueues its sync correction
  in one transaction. A failed approval leaves the request pending. Rejection
  changes only the request decision and audit, preserving documents, stock,
  debt and outbox. Director direct corrections use the same posting checks
  and record an immediately approved request and audit atomically.
- When an original has a `sync_local_documents` mapping, approval/direct
  correction enqueues the existing correction envelope. With a device token
  but no original mapping, approval/direct correction fails atomically and
  directs the user to the server, matching the existing correction rule.
  A local/server-only database without sync tables or a mapped original
  needs no outbox. Opening-debt corrections never enqueue. Cancellation and
  replacement requests themselves are not synced in Item 7.
- Server push checks the document envelope date as well as the original and
  effective business dates, even for deferred corrections. Authorization
  comes from `sync_devices.user_role`, subject to the existing bound-actor
  match; client role/approval claims do not grant authority. Every
  `*_cancel`/`*_replace` envelope requires a director-bound token, including
  customer/supplier payment and expense cancellations. An accountant push
  gets an unaccepted acknowledgement without posting or saving a correction.
- A sale with a dependent posted return cannot be cancelled/replaced, even
  by direct director action or an accountant request. Approval checks again
  in case the return was posted after the request; a blocked approval stays
  pending. The same check applies on server push. Stock and customer debt
  remain unchanged on failure.
- Closing/reopening requires a director. A closed key cannot change range
  until reopened. The period write and audit are one transaction; both audit
  actions include `from_ts`/`to_ts`. Request, approval, rejection and direct
  correction audit rows retain the acting user's name, role and machine.

#### Noon audit: server-owned period state (2026-12-31)

- Once paired (a device token is stored), a client cannot close or reopen
  periods, including under a local director profile. The server remains the
  authority. Unpaired standalone installations retain local director control.
  Existing local period rows and audit history are preserved after pairing;
  client document guards use the last complete server period snapshot.
- Authenticated pull includes all server period keys, ranges and open/closed
  states in the same materialized, paged snapshot as stock. A completeness
  marker also represents an empty set of periods. The client replaces only
  its period cache, atomically with the stock/customer snapshot, after all
  pages arrive. A missing marker requires a server update; a missing marker,
  malformed period or failed pull never clears cached locks or claims a new
  successful snapshot. Reopening becomes effective on the next complete pull.
- Offline clients enforce their cached locks. Documents created before a
  server lock is known remain provisional. On reconnect, the server rechecks
  its current locks before posting. A locked-period rejection is an
  unaccepted conflict acknowledgement: the original local document, printed
  number, payload, append-only entries and outbox evidence are preserved.
  The outbox moves to `conflict`, retaining the Vietnamese rejection reason;
  automatic retries, including after reopening, do not post that document.
- The sync panel shows conflict count, rejected printed numbers and reasons,
  including when a subsequent pull fails. It explicitly labels retained
  offline stock/debt effects provisional and awaiting reconciliation. A sync
  with conflicts never displays unconditional success. This audit does not
  add an automatic correction or a locked-period conflict-resolution command;
  reconciliation must preserve the original and use authorized open-period
  corrections. Existing payment-conflict resolution remains unchanged.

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
  fallback, including opening debts net of payments/reversals and the legacy
  NULL-date `chua_den_han` fallback in §4.3. The report summary is the sum of
  those same buckets. As corrected on 2027-01-01, ageing `as_of` is an
  inclusive Unix-second effective-time cutoff (`time <= as_of`). The date UI
  sends 23:59:59 Vietnam time (UTC+7) of the chosen day; the backend uses that
  timestamp unchanged. Future documents, payments, returns and reversals do
  not affect historical nets. Cancelled/replaced documents remain until their
  stock reversal date; payment reversals use approved local cancellation or
  applied sync cancellation dates. Undated legacy openings remain in
  `chua_den_han`, with their payments/reversals cut off by effective time.
  Legacy payment reversals with no dated evidence return an explicit error
  rather than inventing a historical date. Positive nets are bucketed per
  document/opening; refund nets do not offset other debt. Current balance and
  refund APIs remain unchanged. Reports never write or rebuild any ledger.
  The total-warehouse report retains its separate exclusive cutoff above.

### 7.2 Cross-machine debt-ageing snapshot decisions (2027-01-01)

- A paired client reads system ageing from a replaceable, read-only server
  projection, not its partial local business history or current balance
  adjustments. Pull requests opt into `ageing_version=1`; legacy requests keep
  their existing row schema. Older servers may still sync stock, but without
  the ageing marker a new client cannot claim debt coverage.
- The existing materialized paged snapshot includes party business codes and
  names and individual effective-time debt facts. It uses the same integer-dong
  per-source calculation as local/server ageing, including payments, returns,
  cancellations, replacements and openings. Facts never post business documents
  or ledger entries on the client. Parties absent from the local catalogue
  still appear by business code. SQLite numeric IDs are never cross-machine
  identity. Both per-party and aggregate reads use this projection when paired.
- Coverage means complete **at the materialized server snapshot**, not proof
  that every offline client has submitted its work. The versioned marker holds
  snapshot ID and expected ageing row count. A client verifies page identity,
  timestamp, contiguous offsets, marker identity and total ageing row count,
  then replaces the projection atomically after the final page. Failed or
  interrupted pulls preserve the previous snapshot and cannot mark a new pull
  complete. Pairing changes and restore invalidate ageing coverage.
- Report IPC includes status, Vietnamese reasons, server snapshot timestamp and
  ID, pending-opening count, rows and an optional total. A paired report always
  carries `stale` or `incomplete`: cached data cannot establish current network
  availability or exclude later/backdated server arrivals. Pending/conflicted
  outbox entries and local-only openings are disclosed. The UI labels positive
  cached figures as belonging to that snapshot, withholds cached zero totals
  and zero rows, and clears previous results on report failure. No completed
  ageing snapshot means no numerical system report. Unpaired standalone/server
  reports retain complete local reporting, including legitimate zero totals.
- Opening imports and opening-debt payments remain local-only. Every opening
  present on a paired client is **awaiting reconciliation** and excluded from
  system ageing; pulling does not approve it. Source-ID replay semantics remain
  unchanged. Only server-owned opening facts enter the system projection.
  There is no new reconciliation/approval command or automatic opening upload
  in this change. Original documents, opening entries and payment history remain
  immutable; local balance/payment APIs retain their existing local semantics.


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

### 8.2 Gate 5 / acceptance item 8 recovery decisions (2026-12-31)

- Restore is non-destructive recovery, not a rollback of issued documents.
  It stages a copy of current SQLite state, supplements rows missing from the
  verified backup, and retains current documents, statuses, audit and append-only
  ledgers. Shared primary keys must agree on immutable content; conflicting
  history, business identities, schema or foreign keys reject the entire recovery
  before installation. Audit events match by complete event content and count; a missing
  event is appended with a fresh local audit ID, preserving current audit IDs
  even when a separate installation used the same numeric ID. No history trigger
  is removed. Derived stock/cost balances
  are replayed with the existing integer-dong engine and client adjustments.
- A backup that would advance a shared business document's status (cancellation
  or transfer receipt) is rejected atomically before installation. Restore
  cannot import its new ledger entries while retaining an older document
  status. A stale backup may still lag a current cancellation/receipt; current
  status and its history remain authoritative. Restore does not execute a
  business correction or enqueue a new cancellation.
- Current user activity, roles and PIN hashes, current device token hashes and
  revocations, and current local pairing credentials remain authoritative.
  Backup-only users are inactive and backup-only devices revoked. Restore never
  imports a device token into local settings or re-pairs a device. All pairing
  codes are invalidated. The local session is durably closed after restore;
  commands requiring an actor reject it with a Vietnamese login-again message.
  Reauthentication uses an existing active profile with its current role and PIN;
  it cannot create a profile from the closed session. Failed PIN checks remain
  audited without logging the PIN.
- Restore preserves all outbox global IDs, printed numbers, payloads, attempts,
  reasons, document mappings and associated stock/debt history. Pending work
  remains pending; sent/failed work becomes retryable without clearing evidence;
  conflicts remain held and ACKed work remains ACKed. Current server processed
  IDs and content hashes survive, so a lost-ACK retry returns already-present
  without reposting the document. A pre-restore pull cursor cannot resume.
- The current device namespace is retained, never adopted from a backup. The
  next transactional number exceeds the maximum of the current counter,
  same-device backup counter and retained printed numbers, including cancelled
  and ACKed documents. A fresh installation keeps its new namespace because an
  old backup cannot reveal numbers issued after it. A different-device backup
  with unacknowledged work is rejected explicitly and must be recovered on the
  original device; identities are never silently reassigned.
- A verified pre-restore snapshot remains available. The complete reconciled
  candidate, restore audit and closed-session marker are installed together with
  SQLite's backup API; an installation error restores the pre-restore snapshot.
  Only derived caches/cursors are replaceable; corrections still append new
  entries through the normal authorization and period guards.

### 8.3 Interrupted local-write review (B002, 2027-01-02)

- A stale pending browser record can be isolated without changing its original
  ID, scope or payload. The browser archives the original first; the database
  stores an immutable hold and audit before the active slot is released. No
  isolation or inspection operation posts the original business command.
- Replay remains bound to its original scope. A separate read-only recovery
  path returns only outcome and request identity to the original profile or a
  director. Established scope ownership includes device identity. Unowned
  pre-upgrade scopes are director-only; another profile receives no payload.
- Ordinary isolation accepts only an existing backend receipt with its exact
  ID, command and scope, a recorded same-device/same-dataset scope owner, and
  authority as that original profile or a director. The backend validates the
  write-command allowlist and the complete binding even on repeated isolation.
  Unknown scopes, missing IDs and another profile's receipt are denied before
  writing a hold or audit. Normal receipt/replay authority is unchanged.
- Isolation permanently tombstones the original ID. Until director review,
  equivalent receipt content is held. No NULL-content hold can block an entire
  command. Different content and other commands remain available to authorized
  users. Previously stored NULL holds remain immutable ID tombstones; the
  original local archive continues to protect its equivalent draft.
- A separate director-only legacy recovery requires an explicit attestation note
  after checking the preserved original local archive. Where a receipt exists,
  its backend ID/scope/command binding and content remain authoritative. Without
  a receipt, recovery accepts the original command arguments, validates the
  supported command/argument shape, and records only a canonical content digest,
  director identity, note and atomic audit. It never creates a receipt, posts a
  document, discards uncertain money or changes the original binding. A separate
  immutable recovery record can narrow an older NULL hold without editing it.
  Browser storage is archived before either route; failure preserves the active
  pending record. Legacy recovery is explicit and never an automatic fallback.
- Under the serialized write boundary, no receipt plus a recorded same-device
  original scope after tombstoning proves no posting survived here. Unknown
  scopes without a receipt stay uncertain. A director may review definite
  outcomes with a required note. An uncertain legacy outcome additionally needs
  the original-archive attestation and explicit acknowledgement that the outcome
  remains unknown. Review releases only the equivalent-content guard, preserves
  all money/history and evidence, and audits that uncertainty; it never invents
  an acknowledgement. The original ID stays unusable forever across commands,
  including after review, reauthentication or restore. A subsequent new
  transaction must always be deliberate.



## 9. Non-goals for v1

- VAT e-invoicing, payroll, multi-company, public cloud hosting,
  customer-facing storefront.
