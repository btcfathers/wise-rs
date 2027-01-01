# WISE-B-002 follow-up acceptance — 2027-01-02

Base: `a01c8db`. Work was performed in the existing worktree, in the approved
order, using invented fixtures only. No merge, push, deployment, release,
production data, real spreadsheets or additional P1/P2 work was performed.

## Ordered FAIL → PASS record and local commits

| Item | FAIL before correction | PASS after correction | Implementation commit |
| --- | --- | --- | --- |
| 1. P0 interrupted writes | Initial 3 Rust and 5 UI recovery regressions failed; additional before-commit and delayed-read regressions also reproduced missing behavior. | P0 checkpoint: 325 Rust, 185 UI, 10 native WebKit assertions; macOS debug build. Accepted and committed before item 2. | `a9efdcb` |
| 2. Form alignment | Native WebKit: 6,431 assertions, 188 failures. | 8,631 assertions, 0 failures at all 10 size/zoom combinations. | `0cd8cc6` |
| 3. Sidebar account | Native WebKit: 170 assertions, 61 failures. | 190 assertions, 0 failures at all 10 size/zoom combinations. | `759a61d` |
| 4. CSV validation/guidance | 15 new UI regressions failed. | All 15 passed; native byte-validation and downloadable-template suite: 32 assertions, 0 failures. | `82ab4f6` |
| 5. CSV event ownership | Real bubbling WebKit events: 32 assertions, 26 failures. | 32 assertions, 0 failures; actual Tauri/SQLite preview and source-retry regression passed. | `614a823` |

The final UI audit found generic labels for the new recovery events. A seventh
recovery UI regression failed before explicit Vietnamese isolation/review labels
were added; it passed afterward. The commit containing this final report also
contains that small P0 display completion. Original audit records remain intact.

Details are in `01-recovery.md` through `05-csv-events.md` in this directory.
All process captures and invented-data screenshots remain ignored locally.

## Final verification

| Reviewed command/check | Result |
| --- | --- |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace` | PASS: **326 tests**, 0 failures: 251 unit, 23 historical ageing, 15 cross-machine ageing, 8 item 13, 18 item 6, 11 item 9. Binary/doc-test targets have 0 tests. Includes arithmetic, all earlier P0 tests, 5 new recovery Rust tests and 1 new actual-import regression. |
| `node --test ui/*.test.cjs` | PASS: **201 tests**, 0 failures, 0 skipped. |
| `swift ui/b002-webkit-check.swift ui/b002-recovery.dom.js` | PASS: **10 assertions**, 0 failures. |
| `swift ui/b002-webkit-check.swift ui/b002-forms.dom.js --layouts` | PASS: **8,631 assertions**, 0 failures. Shared label/control top edges differ by at most 1 CSS pixel; standard controls are 44 CSS pixels high. |
| `swift ui/b002-webkit-check.swift ui/b002-account.dom.js --layouts` | PASS: **190 assertions**, 0 failures. |
| `swift ui/b002-webkit-check.swift ui/b002-csv-validation.dom.js` | PASS: **32 assertions**, 0 failures. |
| `swift ui/b002-webkit-check.swift ui/b002-csv-events.dom.js` | PASS: **32 assertions**, 0 failures. |
| `swift ui/v12-controls-check.swift` | PASS: **1,442 assertions**, 16 money and 12 date/time editors, 0 failures. Local invented-data screenshot visually inspected. |
| `swift ui/layout-check.swift` | PASS: **231 layout cases**, 7 sizes, 0 failures. |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --package wise` | PASS: **macOS debug desktop build**. |
| `git diff --check` and `git diff --cached --check` | PASS. |
| `node scripts/check-public-evidence.cjs --self-test` | PASS. |
| `node scripts/check-public-evidence.cjs` after final staging | PASS. |
| Author/committer and final worktree inspection | `btcfathers`; clean after local commit. Final HEAD is supplied in the handoff message. |

The new form/account suites use native macOS WebKit at 1366x768, 1280x720,
1024x768, 960x680 and 720x520, each with page zoom 100% and 150%. They traverse
all modules/panes, preserve drafts, and cover long labels/helpers, control/action
alignment, responsive spans and horizontal clipping. The original layout suite
also covers smaller viewports.

The CSV WebKit suites use actual File/DataTransfer objects, bubbling input/change
and submit events, native byte decoding and downloadable Blobs. Only latency and
IPC responses are controlled. The separate actual registered Tauri/SQLite test
verifies zero persisted preview changes and zero connection change count, stable
leading-zero/source identities and one opening after a deliberate same-source
retry. These complementary checks do not claim packaged-app end-to-end import.

## Reviewed changed files

Production behavior and specification:

- `docs/SPEC.md`
- `src-tauri/src/write_intent.rs`
- `src-tauri/src/governance.rs`
- `src-tauri/src/lib.rs`
- `ui/app.js`
- `ui/index.html`
- `ui/styles.css`

Regression coverage and harnesses:

- `src-tauri/src/b002_recovery_tests.rs`
- `src-tauri/src/command_auth_tests.rs`
- `src-tauri/src/p0_tests.rs`
- `src-tauri/src/v12_holds_tests.rs`
- `ui/b002-recovery.test.cjs`
- `ui/b002-csv-validation.test.cjs`
- `ui/b002-webkit-check.swift`
- `ui/b002-recovery.dom.js`
- `ui/b002-forms.dom.js`
- `ui/b002-account.dom.js`
- `ui/b002-csv-validation.dom.js`
- `ui/b002-csv-events.dom.js`
- `ui/controls.test.cjs`
- `ui/modules.test.cjs`
- `ui/p0-idempotency.test.cjs`
- `ui/test-harness.cjs`

Public evidence consists of this report and the five numbered Markdown reports
in this directory. The diff is confined to the five approved follow-ups and their
verification. Logo assets, palette, importer business rules and account
mechanisms are retained; the new recovery read authority is separately checked.

## Remaining HOLDs and limits

- Physical two-machine operation, real business data and real spreadsheets
  remain HOLD. No business data was used or admitted.
- Windows/Linux builds and installer interaction were not run locally. CI,
  independent review, merge and packaging belong to the next authorized owner.
- No release build, signing, packaging, publication or deployment was performed.
- Recovery never binds an old write to a different identity or automatically
  reposts it. Legacy/unknown scopes without a receipt remain uncertain and hold
  the same command conservatively; unrelated commands can proceed. Definite
  same-device absence is established only after permanent ID isolation. A new
  equivalent transaction requires explicit director review and deliberate action.
- Unsupported copying of an entire live database between physical machines is
  not established by these tests. Supported restore preserves existing receipts,
  holds, reviews, outbox and immutable business evidence.
