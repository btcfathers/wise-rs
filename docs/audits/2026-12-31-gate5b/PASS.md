# Gate 5b PASS evidence (filtered summary)

All fixture data is invented. Real data and release remain HOLD.

| Check | Result |
| --- | --- |
| Newer-cancellation regression, targeted | PASS: 1 passed, 0 failed |
| `cargo test --workspace` after final test assertions | PASS: 184 unit, 18 integration; 0 failed |
| `node --test ui/sync.test.cjs` | PASS: 7 passed, 0 failed |
| `cargo build --release --package wise` on macOS | PASS |
| `node --check ui/app.js` | PASS |
| `node scripts/check-public-evidence.cjs --self-test` | PASS |
| `node scripts/check-public-evidence.cjs` on staged content | PASS |
| `git diff --cached --check` | PASS |
| Case-insensitive tracked-index grep for legacy identity and personal home prefix | PASS: 0 matching files |

The new fixture saves both the pre-cancellation and cancelled snapshots of an
actual 150,000-dong sale. Restoring the newer snapshot into the pre-cancellation
database is rejected with a sale-history conflict. Every current table remains
unchanged, including stock, debt, audit, identity counter, session, mappings and
outbox. One legitimate cancellation then restores stock to 10,000 milli-units /
1,000,000 dong and debt to zero. The next cancellation fails with every table
unchanged: exactly 3 stock entries, 2 customer entries and 2 outbox documents.

Existing stale-backup restore tests remain green, including already-cancelled
expense history, retained outbox work and invoice-number preservation. No
history trigger is removed and no ledger history is edited by recovery.

No native UI clicking, physical printer, two-machine acceptance, installer
execution or real-data exercise was performed. CI results for the pushed exact
head are recorded in the final handoff, not inferred from a prior run.

Only reviewed outcomes and invented fixture facts are included here. Raw test,
compiler and command output stays in the ignored local capture directory.
