# Gate 5 / acceptance item 8: safe restore

Scope: only restore safety, from clean main `2f17b2cef69267a32d8b278bff38b9afbd566174`.
All fixture data, documents and credentials are invented. Real data and release
remain HOLD; this report does not grant owner acceptance.

## Decisions and implemented behavior

`DECISIONS.md` was written before production changes; SPEC section 8.2 records
the final recovery contract. Restore stages a private candidate from current
SQLite state and supplements missing rows from the verified snapshot. Existing
business history is never rolled back to an older backup. Conflicting immutable
content or relational identities reject recovery before live data is changed.
The verified pre-restore snapshot and installation rollback remain in place.
Foreign keys and integrity are checked before installation. No history trigger
is removed and no original ledger/document is deleted or rewritten.

Current user roles/activity/PINs, device bindings/revocations and local pairing
credentials win over the snapshot. Backup-only users/devices cannot authorize
operations. Pairing codes are invalidated. The current local session is closed
persistently, including after reopening SQLite; existing active profiles must
reauthenticate with their current role and PIN. An invalid old PIN is audited;
it cannot change the PIN, create a director or continue a financial write.

Current outbox contents, mappings, local stock/debt entries and server processed
IDs/content hashes survive. Pending work remains pending; sent/failed work
becomes retryable without erasing attempts/reasons. Conflicts remain held and
ACKed work stays ACKed through subsequent restores. The lost-ACK regression
restores both client and server, retries over actual loopback HTTP and verifies
exactly one server expense, one expense entry and one processed identity,
totalling exactly 12,345 dong. The sale regression checks unchanged rows,
9,000 quantity / 900,000 dong stock and exactly 150,000 dong customer debt.

Current device identity and the greatest sequence from state, same-device
backup state and printed evidence are retained. ACKed/cancelled numbers are
not reused, through repeated restores and reopening the database. A fresh
installation keeps its new namespace and never imports an old local token.
A different-device backup with unacknowledged work is rejected explicitly;
recover it on the original device, preserving its identities. No automatic
re-pairing or silent identity reassignment is performed.

Current snapshot caches remain authoritative, including a complete empty
snapshot; obsolete backup cache rows cannot reappear. Pre-restore pull cursors
are discarded. Stock/cost replay uses the existing integer-dong engine and
client adjustments. Audit recovery preserves all current IDs and matches full
event content plus multiplicity, appending missing events with new local IDs.
Repeated restore does not duplicate those events.

## FAIL evidence, saved before the corresponding production fix

- `red-core.log`: 0 passed / 5 failed on the starting implementation. Revoked
  token accepted, outbox lost, printed `BH-FAKE-numbers-00000002` reused,
  sent/failed work lost, and divergent history accepted.
- `red-cache.log`: obsolete negative-stock cache resurrected (1 instead of 0).
- `workspace-before-audit-merge.log` and `red-audit-merge.log`: independent
  installation audit-ID collisions rejected a valid recovery. Current audit
  rows now remain unchanged and missing events append safely.
- `red-audit-multiplicity.log`: identical event count fell from 2 to 1;
  event multiplicity now survives recovery and repeated restore.

All existing assertions remain unchanged. New assertions were never weakened.
`green-targeted.log` / `green-extended.log` are intermediate checks;
`workspace.log` is the complete final check including all 12 Gate 5 regressions.
Only derived caches are deleted/rebuilt. Money stays integer dong.

## Verification on the developer Mac

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo test --workspace` | PASS: 183 unit + 18 integration tests | `workspace.log` |
| `node --test ui/sync.test.cjs` | PASS: 7 tests | `green-ui.log` |
| `cargo build --release --package wise` | PASS | `build-macos.log` |
| `node --check ui/app.js` | PASS | `checks.log` |
| `git diff --check` and staged whitespace check | PASS | `checks.log` |

Tests exercise real SQLite files, the actual backup/restore API, actual core
transactions and loopback HTTP. UI tests execute the real script/HTML with an
invented Tauri bridge. Native clicking, installer execution, physical printing,
a physical two-machine test and power-loss fault injection were NOT RUN.
The local restore error test verifies candidate insert failure leaves current
history, documents and session intact, then successfully recovers after the
invented fault is removed. Existing checksum/role/retention tests also pass.

No real business database was opened, imported, changed or deployed. No release
was published. Rustfmt is absent from the installed toolchain and was not
installed; the required whitespace checks were run.

## Remote verification

The final reply records the pushed commit and exact-head Linux + Windows CI
URL/conclusions, including tests, release builds and installer bundling.
An earlier head's CI is not evidence. The separate macOS workflow remains
non-blocking as already configured; the local Mac release build is verified.
Real data/release remain HOLD pending a separate controlled owner acceptance.
