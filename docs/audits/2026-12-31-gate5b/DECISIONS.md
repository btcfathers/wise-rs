# Gate 5b restore/cancellation decisions

Scope: supplement Gate 5 only, based on `308970c`. Invented fixtures only.
Real data and release remain HOLD. No merge or main-worktree operations.

Before implementation, SPEC section 8.2 is ambiguous when current document
status is older than a backup-only reversal: keeping current status while
importing the reversal violates the document/ledger invariant.

Chosen resolution: reject the entire recovery if a shared business document
would advance its current status (cancellation or transfer receipt). Older
snapshot statuses may lag a retained cancellation/receipt as before; this
preserves the existing non-rollback behavior. Equal-state recovery still
supplements missing rows. Authority and outbox delivery state retain their existing rules.
No history triggers or business ledger entries are changed by this fix.

Regression: sell 150,000 dong from ten invented units costing 1,000,000 dong;
back up before cancellation; cancel and back up again; recover the newer
snapshot into the pre-cancellation database. Rejection must preserve every
table. A legitimate cancellation may then occur once; a second cancellation
must fail without changing any table, including audit, counters and outbox.
