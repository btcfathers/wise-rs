# P0 idempotency: PASS after harness correction

All fixture values are invented. Public evidence is manually curated; raw
process captures are excluded.

## Reviewed commands and outcomes

- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace`: **PASS**, 310 tests, 0 failed (235 unit, 23 debt-ageing, 15 cross-machine debt-ageing, 8 item 13, 18 item 6, and 11 item 9; binary and doc-test targets have no tests).
- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace p0_tests::p0`: **PASS**, 26 tests, 0 failed.
- `node --test ui/*.test.cjs`: **PASS**, 161 tests, 0 failed.
- `node --test ui/p0-idempotency.test.cjs`: **PASS**, 24 tests, 0 failed.
- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --package wise`: **PASS**, macOS debug desktop executable.

The browser harness now dispatches delegated click listeners synchronously,
matching browser event delivery. The unchanged concurrency test passes for
loan submission and reverse/refund/cancel actions. Existing P0 coverage also
passes for duplicate intent receipts, altered-payload rejection, restart and
lost-ACK retry with the original ID, transactional write rollback, and
offline replay with the original global IDs.

## Limits

These results verify local Rust/SQLite tests, the UI harness, and a macOS debug
build. They do not verify physical multi-machine network behavior, production
data, signed release packaging, or Windows/Linux builds. No merge, push,
deployment, or production operation was performed.
