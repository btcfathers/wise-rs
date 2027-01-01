# WISE-B-002 v12 HOLDs: FAIL before correction

All fixtures are invented. Base: `2322a12`. Work remains on
`codex/v12-holds`. This is a manually reviewed summary; raw captures and
screenshots remain in ignored local logs.

## Scope decisions

- SPEC section 3.1 explicitly requires CSV dry-run to write nothing. The
  write-intent boundary must honor that rule as well as the import core.
- The spec does not define local retry identity across profile changes or
  restore. The HOLD requires binding both received and unreceived operations
  to their original actor, login session, device and database generation.
- SPEC section 6 distinguishes an accountant request from a posted
  correction. Request receipts must retain this distinction after lost ACK
  and restart, with a stable request ID.
- The requested macOS presentation and draft behavior supplement the spec.
  P0 receipts, concurrency gates and append-only posting rules remain required.

## Recovered pre-correction results

These results were recovered from the surviving checkpoint captures. The base
was not checked out over the preserved worktree during this resume.

- `cargo test --workspace v12_holds_tests`: **FAIL**, 0 passed, 4 failed.
- `node --test ui/v12-holds.test.cjs`: **FAIL**, 0 passed, 5 failed.

| HOLD | Observed failing invariant |
| --- | --- |
| 1: preview privacy | Preview changed stored rows; a real-import receipt retained the invented raw payload instead of only its digest. Two Rust tests failed. |
| 2: retry identity | A switched actor could look up another actor's receipt. Four UI cases dispatched a stale pending write instead of stopping. One Rust test and four UI tests failed. |
| 3: approval state | A pending receipt had no typed approval outcome. Lost-ACK recovery could display it as already recorded. One Rust test and one UI test failed. |

## Additional failure reproduced during resume

`node --test ui/mac-forms.test.cjs`: **FAIL**, 4 passed, 3 failed.
Refreshing the loan report replaced typed rate, surcharge or interest fields
for draw, rate-change and accrual drafts. The regressions compare the original
invented draft values after the actual report-refresh handler completes.

No production or real Excel data was used. No merge, push or deployment was
performed.
