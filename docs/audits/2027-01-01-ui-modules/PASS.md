# UI modules — local verification

Base: `e98277f`. Branch: `codex/ui-8-modules`. One UI task; no Rust/backend, money-engine, ledger, authentication, PIN or sync-protocol changes.

## Reviewed checks

| Check | Outcome |
| --- | --- |
| Before: `node --test ui/modules.test.cjs` | 5 tests, 5 intended failures, 0 passes |
| Before: existing six UI test files | 46 tests, 46 passes, 0 failures |
| After: `node --test ui/*.test.cjs` | 71 tests, 71 passes, 0 failures |
| After: `cargo test --workspace` | 273 tests passed, 0 failures; empty binary/doc-test suites also passed |
| After: `cargo build --package wise` | macOS debug app build passed |
| `node --check ui/app.js` and `git diff --check` | Passed |
| Original HTML IDs and form control names compared with base | All retained; no duplicate IDs |
| Chromium fixture layout checks | 24 cases passed: eight modules at 1366×768, 1280×720 and 1024×768 |

The original 46 UI tests remain unchanged. New tests cover ordered navigation, exclusive screen visibility, overview after authentication, draft retention, real labels, topbar identity/sync, global select styling, section placement and search-to-sale navigation. IPC contract tests cover payment and expense integer amounts, explicit Vietnam timestamps, backend rejection, report intervals/backend values, backup permission errors and relocated refund confirmation.

The browser exercised machine-role choice, first-director/PIN setup and authenticated overview using only an invented bridge profile. Layout checks verified no document/content horizontal overflow, no overflowing form labels, visible topbar, independent content scrolling and shared select chevrons. Three local screenshots were visually reviewed. A report interaction displayed the invented backend profit response. Browser simulation does not establish native packaged-app readiness or real-device acceptance.

## Module mapping

| Module | Existing features and added UI |
| --- | --- |
| Tổng quan | Backend sync summary, conflicts, negative-stock summary; shortcuts to Bán hàng, Kho and Công nợ |
| Bán hàng | Customer, three price tiers, sale lines/draft/posting, invoice search/list/A4/A5 preview, warranty serial lookup/linking, returns |
| Kho | Product lookup, warehouses, groups, products, rational unit conversions, transfers/receipt confirmation, serial intake, negative-stock detail |
| Mua hàng | Suppliers, purchase/free-quantity lines, allocation basis, freight/discount/immediate payment, purchase list |
| Công nợ | Cutoff-date ageing, supplier payable/refund lists, actual-refund confirmation; new sale-linked customer receipts and purchase-linked supplier payments |
| Chi phí | Existing `create_expense` command, supported expense types, explicit Vietnam time, integer dong, memo and Vietnamese result |
| Báo cáo | Existing profit, product revenue, industry revenue and stock-movement commands; inclusive date selection converted to backend half-open intervals; backend money displayed with dong formatting and right alignment |
| Hệ thống | Sync configuration/actions/status, period status, CSV preview/retry, audit, invoice print settings; existing backup status/manual-backup commands |

Sidebar narrows at smaller widths. Topbar stays visible with the actual authenticated actor, role, machine code and backend queue/conflict counts. Every catalogue control has a real label; placeholders do not supply labels. Selects share a native-appearance reset, thin SVG chevron, right padding, focus and disabled states.

## Limits and handoff

- Reports use data available on the current machine and disclose provisional scope. They do not claim complete system reporting or calculate profit/money totals in JavaScript.
- Payment forms select an existing local posted sale/purchase, one original per payment. Opening-debt payments and payment-history/cancellation UI are outside this task. The backend retains balance, authorization and sync guards.
- No expense-list command exists; no expense history is invented. Backup uses an already configured directory; no configuration or restore flow was added.
- Period status remains read-only. Existing CSV, serial and cross-machine limitations remain explicit. No new financial workflow was inferred from illustrative mockup numbers.
- Only invented fixtures were used. No business database, real spreadsheet, deployed application or real pairing/network was exercised.
- No release build, installer execution, native WebKit/Windows interaction, physical printing or OS display-scale acceptance was performed locally. Installer builds are checked separately by exact-head CI.
- Raw output and browser artifacts remain local and untracked. Public evidence is this manually reviewed summary and `FAIL.md`.
- Excel with real data, release publication, signing and merge to main remain HOLD. The reviewer owns merge, main CI, rebuilding the packaged app and real Mac acceptance.
