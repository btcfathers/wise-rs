# Historical debt ageing: PASS after fix

All fixture data is invented. No schema migration or historical ledger write
was added. The change is confined to ageing reads, the report date submission,
regressions, the specification and enabling CI for the task branch.

## Reviewed commands and outcomes

- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 cargo test --workspace`: **PASS**, 258 tests, 0 failed. This includes 198 unit tests (including cost arithmetic) and 60 integration tests: 23 historical-ageing regressions, 8 invoice tests, 18 opening-debt tests and 11 PIN tests. Binary and documentation suites contain no tests.
- `node --test ui/*.test.cjs`: **PASS**, 30 tests, 0 failed.
- `TZ=UTC node --test ui/*.test.cjs`: **PASS**, 30 tests, 0 failed.
- `TZ=America/Los_Angeles node --test ui/*.test.cjs`: **PASS**, 30 tests, 0 failed.
- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 cargo build --package wise`: **PASS**, macOS debug desktop executable built. Local release packaging and interactive desktop use were not tested.
- `git diff --check`: **PASS**.
- `node scripts/check-public-evidence.cjs --self-test`: **PASS**.
- `node scripts/check-public-evidence.cjs` after staging: **PASS**.

## Verified behavior and timestamp contract

- Both customer and supplier per-party ageing and report rows return
  1,000,000 dong at the end of day 2, 400,000 dong at the end of day 3 and
  600,000 dong at the end of day 4 for the required three-event example.
- Reports across multiple parties sum the same per-party buckets. No report
  query changes the connection's total write count.
- The UI sends the inclusive last second of the chosen Vietnam day. For
  December 31, 2026, `asOf=1798736399`, representing 23:59:59 ICT or
  16:59:59 UTC. Both party types send the same value regardless of host zone.
- The four Tauri ageing commands pass `as_of` unchanged to per-party or report
  functions. The report functions reuse the per-party buckets. The backend
  includes effective times `<= as_of`; it does not add another day.
- Fixtures include 23:59 ICT, exactly 23:59:59 ICT and 00:01 ICT the next day.
  Original documents, immediate payments, separate payments and dated opening
  entries respect this cutoff. Existing inclusive age buckets remain covered.
- A cancelled original remains in a report before its stock reversal and
  disappears at that reversal's exact second. Later payment cancellation does
  not alter earlier debt. Opening-payment reversals use approved effective
  dates, preserving the undated legacy opening fallback.
- Synced customer and supplier payment cancellations work with only applied
  sync cancellation evidence, without a local cancellation request. Repeating
  the push is idempotent and historical figures stay unchanged.
- An approved replacement uses its stored effective date, even when approval
  occurs later. Both the original and replacement are selected correctly.
- A future customer return cannot reduce earlier debt. Positive nets are
  bucketed separately per document, so a refund net cannot offset another
  outstanding document. Existing current-balance and refund APIs are unchanged;
  customer and supplier pending-refund fixtures preserve their separate totals.
- Two older opening-ageing tests were updated: future opening debts and future
  payments are excluded from past reports; their current balances are still
  explicitly asserted independently.

## Limits and handoff

Legacy payment reversals lacking both dated approval and applied sync evidence
return an explicit Vietnamese error. There is no reliable historical effective
date to infer from those rows, so the report does not invent one or rewrite data.
This condition is tested for both party types.

No real business data, Excel import, release publication or main-branch merge
was performed. Real Excel data and release remain on HOLD. Cross-platform CI
results for the pushed exact head are reported separately with the run ID.
Raw build/test output remains outside Git. Public evidence is manually curated.
