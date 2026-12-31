# Item 5: supplier payable and refund reconciliation

Scope: only supplier payable/refund completion and truthful replay completion,
from clean `c887d8b211993a2eacec669f3d0a15b2d0a09033`. All test data is invented.
Real data and release remain HOLD; this is not owner acceptance.

## Decisions and behavior

SPEC §4.4 records the missing decisions: supplier purchase-linked debt/refunds
travel by business code; conflict receipt, reconciliation choice and cash
receipt are distinct states. Opening debts remain local. Existing customer
refund-full semantics are outside this supplier-only correction.

The 100,000 / 60,000 + 60,000 scenario runs over real loopback HTTP with both
arrival orders and differing local supplier IDs. After the first payment,
40,000 remains owed. The second 60,000 is stored as a conflict with its printed
number, global ID, immutable payload and 20,000 excess, without posting it.
Partial reconciliation posts only the remaining 40,000: exactly 100,000 total
posted and 20,000 pending receipt. Both clients see 0 payable / 20,000 to
receive, then 0 / 0 only after explicit receipt. Full-refund selection leaves
40,000 payable / 60,000 to receive until receipt is separately confirmed.
Original local payment documents still contain 60,000 and their original
append-only ledger rows. Duplicate delivery/resolution/receipt cannot duplicate
postings. Conflict/refund evidence cannot be deleted or have amounts changed.

A replay-required marker commits with document receipt and clears only with
successful replay. A replay failure returns an error, leaves the client's
payment pending and timestamps unchanged, and blocks another client's pull
from publishing stale cost as a complete snapshot. Retrying after recovery
produces exactly one payment, ledger entry and processed identity.

Supplier snapshots retain pending local deltas, exclude held conflicts from a
second debt deduction, and replace derived caches only. An idempotent upgrade
reconstructs missing deltas for existing purchase/payment/cancel/replacement
outboxes from local immutable document amounts and original mappings. Local
opening debt and its payment net remain local; server opening debt is excluded
from the shared snapshot. A missing supplier completeness marker requires a
server update and rolls back the entire snapshot transaction.

UI sync shows supplier payable/refund totals, printable conflict evidence,
held/posted/excess amounts, and pending/received refund state. Server choice
and actual receipt use separate buttons and commands. The existing core
director/server guard remains authoritative, and both new transaction paths
check the effective date against locked periods. Pending documents and
conflicts never yield the unconditional completed-sync message.

## Red evidence saved before the corresponding fix

- `red-core.log`: 4 failed regressions (no supplier pull, full refund marked
  received immediately, missing conflict detail, pull succeeding after replay
  failure).
- `red-ui.log`: 3 new failures, 3 existing passes (missing supplier/conflict
  display and unconditional success with an unacknowledged document).
- `red-upgrade.log`: 2 failed regressions for pre-upgrade outboxes without
  supplier delta caches. Includes purchase and supplier payment cases; final
  tests also exercise purchase cancellation/replacement and payment cancellation.
- `red-period.log`: failed refund choice in a locked period. Final test also
  verifies that receipt in a locked period preserves the refund and audit.
- `red-opening.log`: failed local-only opening debt preservation (150,000 shown
  where 170,000 was required); no opening entry was deleted or changed.

`workspace-initial.log` preserves the first full run: it found the sync-only
schema assumption and the legitimate extra supplier snapshot row. The sync
status path now supports a standalone queue-only schema. The paging test keeps
an exact row-count assertion: 234 = stock + own confirmation + 231 customers
+ 1 supplier, with an additional exact supplier-row count. No assertion was
relaxed, no test removed, and byte limits, paging consistency and device-scope
assertions remain in place.

Log whitespace is normalized for the required diff check; diagnostic text,
assertions and test outcomes are preserved.

## Verified on the developer Mac

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo test --workspace` | PASS: 171 unit + 18 integration tests, no failures | `workspace.log` |
| Eight new supplier core regressions | PASS within the full workspace run | `workspace.log` |
| `node --test ui/sync.test.cjs` | PASS: 7 tests, including real UI handlers for separate refund choice/receipt | `green-ui.log` |
| `cargo build --release --package wise` | PASS | `build-macos.log` |
| `node --check ui/app.js` | PASS | `checks.log` |
| `git diff --check` | PASS | `checks.log` |

`green-targeted.log` records the intermediate seven supplier regressions before
the final local-opening regression; the complete final result is workspace.log.

Tests exercise the actual Rust database/HTTP paths with in-memory invented
fixtures. UI tests execute the actual app script and handlers against the
actual HTML IDs with an invented Tauri bridge. Native desktop clicking,
installer execution and a physical two-machine session were NOT RUN. No real
business database was opened, imported, changed or deployed. No release was
published. Money stays integer dong and original ledgers remain append-only.

## Exact-head remote verification

After committing and pushing origin/main, the final response records the exact
commit and CI run URL with Linux and Windows conclusions. An earlier commit's
CI is not evidence. The existing separate non-blocking macOS workflow remains
configured; local Mac release build is verified above.

Server and clients must use this updated snapshot protocol together before a
future controlled acceptance session. Real data/release remain HOLD.
