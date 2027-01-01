# P0 filtered regression evidence

All facts are invented. These are reviewed summaries of targeted test runs;
raw output is excluded.

- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace p0_tests::p0`: **PASS**, 26 tests, 0 failed. This covers idempotent receipts, content mismatch, replay, and the P0 command families.
- `node --test ui/p0-idempotency.test.cjs`: **PASS**, 24 tests, 0 failed. This includes browser dispatch, double click and repeated Enter, slow IPC, lost acknowledgement across renderer restart, retry identity, draft preservation, loan submission, and cancel/refund actions.

The UI concurrency assertion was not weakened. The harness now invokes
delegated listeners synchronously as browser dispatch does, then awaits their
promises together.
