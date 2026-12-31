# Gate 5b FAIL evidence (filtered summary)

Base: `308970c94848754a23ab456ccc139a075bb40d4f`, with only the new
regression test added; production code unchanged when this check ran.

Command: `cargo test --workspace gate5b_restore_newer_sale_cancellation_is_atomic_and_cannot_cancel_twice`

Exit: 101. Result: 0 passed, 1 failed, 183 filtered out.

Invented fixture: sale total 150,000 dong; stock before sale 10,000 milli-units
valued at 1,000,000 dong. Save before cancellation, cancel once, save the newer
snapshot, then restore it into the pre-cancellation database.

Observed assertion: second cancellation was accepted; restored status was
`posted`; debt after second cancellation was -150,000 dong. This proves the
backup-only reversal was imported without matching document status. The
regression requires atomic rejection OR consistent recovery, and zero writes
on a repeated cancellation (all tables compared, including outbox).

This is a manually curated test summary, not raw process output. It includes
no local paths, personal machine identity, credentials or machine addresses.
