# Gate 5c FAIL evidence (filtered summary)

Base: `fea7a0c3e309ed89d1fb9facc30ef760612bbff8`, with only the new
regression test added; production code unchanged when this check ran.

Command: `cargo test --workspace gate5c_restore_newer_paid_refund_is_atomic_and_cannot_confirm_twice`

Exit: 101. Result: 0 passed, 1 failed, 184 filtered out.

Invented fixture: a 20,000-dong refund in `pending` state. Save the pending
snapshot, confirm the refund once (`paid` with a paid-at time), save the newer
snapshot, then restore it into the pre-confirmation database.

Observed assertion: restore of the newer paid refund into the pending
database was accepted; restored status stayed `pending` with no paid-at time,
while the confirmation audit event had already been imported. The refund
could therefore be confirmed a second time. The regression requires atomic
rejection OR consistent recovery, and zero writes on a repeated confirmation
(all tables compared, including audit and outbox).

This is a manually curated test summary, not raw process output. It includes
no local paths, personal machine identity, credentials or machine addresses.
