# Gate 5c PASS evidence (filtered summary)

All fixture data is invented. Real data and release remain HOLD.

| Check | Result |
| --- | --- |
| Newer paid-refund regression, targeted | PASS: 1 passed, 0 failed |
| `cargo test --workspace` | PASS: 185 unit, 18 integration; 0 failed |
| `node --test ui/sync.test.cjs` | PASS: 7 passed, 0 failed |
| `git diff --check` | PASS |
| Public-evidence guard on staged content | PASS (recorded at commit time) |

The fixture saves both the pending and paid snapshots of an invented
20,000-dong refund. Restoring the newer paid snapshot into the pending
database is now rejected atomically with a `sync_refunds` history conflict;
every current table remains unchanged, including audit, session, counters
and outbox. One legitimate confirmation then succeeds and the next fails
with every table unchanged. The reverse direction also holds: restoring the
older pending snapshot into the paid database (twice, with re-login between
restores as the session lock requires) keeps `paid` and its paid-at time,
never resurrects `pending`, and a repeat confirmation is refused.

The fix is directional, matching Gate 5b: `sync_refunds.status`/`paid_at`
are only ignorable when the incoming snapshot is the older pending state and
the retained row is already paid. A newer paid state merging into a pending
row is a history conflict, not a silent overwrite.

Scope note: other mutable status columns were reviewed. `sync_conflicts`
resolution always creates a `sync_refunds` row, so the new guard also blocks
the paid-refund form of that conflict; re-resolving an imported conflict
collides on the refund primary key and rolls back. `cancellation_requests`
decisions accompany a document status change that Gate 5b already rejects.
No further change was made in this branch.

CI results for the pushed exact head are recorded in the final handoff, not
inferred from a prior run. Only reviewed outcomes and invented fixture facts
are included here; raw output stays out of the public tree.
