# UI controls regression — PASS

Scope: UI and reviewed audit evidence only, based on `ac11c42`.
No Rust source, money calculations, IPC command signatures or database schema changed.
All test data is invented. No application database was opened by the layout check.

## Changes

- All native selects retain the shared SVG chevron, native appearance reset and
  reserved text padding, including setup, reports, system and bank loans.
  Select fields get a full row; long selected labels also appear in wrapping
  text below the control and in its title, including dynamically populated options.
- All number inputs hide WebKit and Firefox spinners. Values align right with
  tabular numerals; placeholders align left. Long redundant placeholders were shortened.
- Module tracks, form children and controls can shrink inside their containing
  cards. Narrow forms become one column; small windows use compact navigation.
  CSV textareas remain within the card and the preview action uses a full row
  with single-line text.
- Module and authentication navigation clear the banner text and error class.
  Error objects and strings share concise Vietnamese formatting. Delayed IPC
  failures from an earlier navigation cannot revive the old banner.
- CSV selection reads a local file into the existing editable textarea.
  Selecting a file never invokes import. Writing still requires an explicit
  preview followed by the separate write/retry action. Edits and newer file
  reads invalidate prior review; obsolete preview results cannot unlock writing.
- Machine status is a compact 11px details block in the final workspace row,
  aligned right. Opening it uses reserved space and bounded scrolling.

## Verified locally

| Command | Outcome |
| --- | --- |
| `node --test ui/*.test.cjs` | PASS: 120 tests, 0 failures, 0 skipped; includes 15 controls regressions and existing first-run, invoice, finance, loan and sync checks. |
| `cargo test --workspace` | PASS: 284 tests, 0 failures; includes cost arithmetic. Reused an existing debug cache. |
| `swift ui/layout-check.swift` | PASS: 77 WebKit DOM layout checks, 0 failures. The run used an ignored local Swift module cache. |
| `git diff --check` | PASS. |

The WebKit harness loads the real HTML, stylesheet and application script in a
native macOS WebView. It checks all eight modules, the open status footer,
setup and authentication at each of these window sizes:

- 1366×768, 1280×720, 1024×768.
- 800×600, 640×720, 390×844, 320×640.

It measures document width, viewport bounds and internal scroll width of visible
forms and controls. It verifies that the footer stays below the content without
overlap and that the CSV preview text occupies one line. Long invented option
labels and invented dashboard charts/balances exercise intrinsic content sizing.
Static tests additionally require spinner resets, chevron clearance, shrinking
tracks, narrow-form rules and footer size/placement. Handler tests cover preview
invalidation, no automatic writes, failed reads, out-of-order reads and old IPC errors.

## Limits and delivery

- No local release build or installer was produced. Packaged Tauri interaction,
  native chooser interaction and the reported screenshots were not manually retested.
- WebKit checks establish DOM geometry with invented content; they do not
  substitute for owner acceptance on the packaged application or Windows WebView.
- CI build/test/installer results must be checked against the pushed branch head
  and reported with the run link. This document records the local results available
  before that push; it does not claim a future CI result.
- Public-evidence guard is run after staging and before push. Raw process output
  stays in ignored local logs. The branch is submitted for review without merging main.

## Supplemental user-facing wording review

Baseline: `956203b`. This follow-up changes UI wording and presentation plus
one push-branch entry in the CI workflow. No specification ambiguity was found
for this scope. No Rust source or business rules were changed.

- Labels, placeholders, accessible names, help and application display strings
  use Vietnamese explanations in place of internal implementation vocabulary.
  Return-line references, unit conversion, serial numbers, payment limits,
  report provenance, expense-screen limits and backup permissions are explained
  in terms of user actions.
- CSV help explains source code, customer/supplier code, integer-dong amount,
  origination date, a concrete year-month-day example, stable-source retries
  and the lack of direct Excel import. File header names must still match the
  CSV template; diagnostic explanations do not rename file columns.
- Diagnostic vocabulary is translated only when displayed. Import errors remain
  escaped; reviewed CSV contents and command arguments stay unchanged. Invented
  debt preview/retry checks retain the exact English headers, leading-zero
  party code, source code, date and integer amount.
- Cached server data is labelled with its saved time and limited freshness.
  Missing complete data and provisional client figures remain explicit.
  Age buckets, serial status and audit actions, roles, object types and known
  detail keys have Vietnamese labels. Audit reference values remain intact.
- The server-address field asks for the address and port supplied by the manager
  on the secure internal network. Existing connection commands remain unchanged.
- Pushes to `codex/ui-controls-fix` now trigger the existing Linux and Windows
  CI matrix, including desktop and installer builds.

### Supplemental verification

| Command or reviewed check | Outcome |
| --- | --- |
| `node --test ui/controls.test.cjs` before changes | FAIL: 23 tests, 16 passed, 7 failed, 0 skipped; see the supplemental FAIL summary. |
| `node --test ui/*.test.cjs` after changes | PASS: 131 tests, 0 failures, 0 skipped; includes 26 controls regressions. |
| `cargo test --workspace` | PASS: 284 tests, 0 failures, 0 ignored; includes cost arithmetic. |
| `cargo build --package wise` | PASS: native macOS debug desktop build. |
| `swift ui/layout-check.swift` | PASS: 77 WebKit layout checks across the same seven window sizes above, 0 failures. |
| Binding comparison with baseline | PASS: 336 HTML binding records, 239 selector calls, 66 event registrations and 64 static command calls unchanged. |
| `git diff -- src-tauri` | No changes. |
| `git diff --check` | PASS. |
| `node scripts/check-public-evidence.cjs --self-test` | PASS. |

The literal-copy regression excludes comments, internal identifiers, selectors
and form lookup keys while checking text literals, nested template alternatives,
HTML text, placeholders and accessible names. Handler checks exercise translated
errors and imported diagnostics with invented data. This does not guarantee the
wording of every possible future external error or user-entered value.

The local build is a debug build; packaged interaction and Windows installer
acceptance were not manually tested. CI results must be verified against the
pushed commit and reported with its run link. Raw logs remain ignored. No merge
into main is part of this follow-up.
