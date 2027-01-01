# Historical debt ageing: FAIL before fix

Baseline: `c6dd993`. All parties, products, payments and documents are invented.
The regression fixture was corrected before this run: December 1 ICT starts
at Unix second 1796058000, and sales have fully paid seed stock with a cost.
An earlier interrupted compilation is not counted as a behavioral FAIL.

## Reviewed commands and outcomes

- `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 cargo test --workspace --test debt_ageing_asof`: **FAIL**, 0 passed, 13 failed. Compilation completed; all failures were historical amount assertions.
- `node --test ui/*.test.cjs`: **FAIL**, 28 passed, 2 failed. Both customer and supplier date submissions sent the start of the chosen day instead of its inclusive ICT end.

## Invented fixture observations

- A first-day debt of 1,000,000 dong, third-day payment of 600,000 dong
  and fourth-day debt of 200,000 dong incorrectly returned 600,000 dong
  at the end of day 2. Expected: 1,000,000 dong.
- A document cancelled on day 3 incorrectly vanished at the end of day 2.
  Expected debt before cancellation: 700,000 dong.
- A payment reversed on day 4 incorrectly restored day 3 debt to 1,000,000
  dong. Expected debt before reversal: 400,000 dong.
- Opening debts, future returns and ICT boundary scenarios also used current
  remaining nets rather than effective entries through the selected cutoff.

The 13 regressions cover both customer and supplier per-party queries and
aggregate reports, plus customer returns and separation of refund nets from
other outstanding documents. Raw process captures are excluded from Git.
