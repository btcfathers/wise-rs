# WISE-B-002 v12 HOLDs: PASS after correction

All fixture data is invented. The surviving checkpoint was retained and
completed on `codex/v12-holds`, based on `2322a12`. Public evidence is manually
curated; raw captures and screenshots remain ignored.

## Verified HOLD behavior

1. CSV preview bypasses durable write intents and runs with SQLite query-only
   enabled. Valid previews, row errors and invalid headers leave every table
   and the connection's total-change counter unchanged. Query-only state is
   restored after success and error. Neither the fixture database nor its
   backup contains the invented preview marker. No preview receipt or outbox
   entry is created. New real-import receipts retain a canonical payload
   digest rather than raw CSV; partial debt retries still insert only missing
   source IDs.
2. New write intents and receipt lookups require the original scope digest.
   Scope includes actor ID, role, machine identity, login session, local
   device identity and database generation. Stale packets fail even when no
   receipt exists. Profile/login changes invalidate the previous scope;
   reopening the same database preserves same-session retry identity. Restore
   preserves destination device context and receipts while rotating database
   generation and session. Conflicting receipts reject restore atomically.
   Unscoped legacy receipts are held for review rather than rebound.
3. Pending corrections carry `pending_approval` and a stable request ID.
   Immediate errors and recovered receipts display waiting-for-director
   wording, explicitly saying the voucher and ledgers have not changed.
   Pending requests do not change stock, debt, original documents or outbox.
   Repeated requests, restart, director approval and director rejection are
   covered for sale/purchase cancellation and replacement. Rejection and
   uncertain transport outcomes remain distinct; pending/rejected outcomes
   stop success cleanup and automatic resubmission.

## Verified macOS UI behavior

- All 16 VND editors group thousands with dots and submit exact integer
  digits. Typing, grouped paste, middle edits/caret, reset, invalid decimals
  and unsafe integers are checked in native WebKit.
- All 12 date/time editors accept manual day/month/year input. Leap days,
  invalid dates/hours, optional seconds, calendar-to-editor synchronization,
  reset and Vietnam-time conversion are checked. Every editor is made visible
  and focused for its focused-state check. Empty placeholders use one muted
  color, including their slash and colon separators, with the native date
  segments transparent. Focused and unfocused colors match. The local
  screenshot was also visually inspected.
- Tabs preserve form nodes, entered values and sale/purchase carts. The loan
  report refresh now preserves typed rate, surcharge and interest drafts;
  explicit loan-kind/contract changes still configure their defaults.
- Multi-column forms, a four-column desktop product form, 60-percent normal
  sidebar/status text and visible status warnings are checked. The current
  standard logo and logo assets are retained.

## Reviewed commands and results

| Command | Result |
| --- | --- |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace v12_holds_tests` | **PASS**, 10 tests, 0 failed. |
| `node --test ui/v12-holds.test.cjs` | **PASS**, 11 tests, 0 failed. |
| `node --test ui/mac-forms.test.cjs` | **PASS**, 7 tests, 0 failed, including all 3 loan draft regressions. |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace` | **PASS**, 320 tests, 0 failed: 245 unit, 23 debt-ageing, 15 cross-machine debt-ageing, 8 item 13, 18 item 6 and 11 item 9. Binary/doc-test targets contain no tests. |
| `node --test ui/*.test.cjs` | **PASS**, 179 tests, 0 failed. |
| `swift ui/v12-controls-check.swift` | **PASS**, 1,434 native macOS WebKit assertions, 16 money editors, 12 date/time editors, 0 failures; local screenshot inspected. |
| `swift ui/layout-check.swift` | **PASS**, 231 layout cases at 7 window sizes, 0 failures. |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --package wise` | **PASS**, local macOS debug desktop build. |
| `git diff --check` | **PASS**. |
| `node scripts/check-public-evidence.cjs --self-test` | **PASS**. |
| `node scripts/check-public-evidence.cjs` after staging | **PASS**. |

The full suites include all 26 existing P0 Rust regressions and all 24 P0 UI
regressions. Duplicate intent replay, altered-payload rejection, rollback,
concurrent writes, lost-ACK recovery, restart and original offline global IDs
remain covered. Existing assertions were retained; harnesses now supply the
required scope and status-layout expectations follow the requested v12 UI.

## Not verified

- Packaged Tauri app interaction, native calendar-picker mouse interaction,
  physical multi-machine operation, production data and real Excel imports.
- Windows/Linux builds, signed release packaging and deployment.
- Copying an entire database outside the supported restore path to another
  physical machine; the verified identity tests exercise local device/context
  changes and the supported restore command.

Real-data and release HOLDs remain. No merge, push, deployment, data/worktree
deletion, production operation or P1/P2 work was performed.
