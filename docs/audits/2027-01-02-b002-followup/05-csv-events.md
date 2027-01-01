# B002: asynchronous CSV event ownership

No new specification ambiguity: only the current reviewed text may authorize
writing, and source IDs must survive deliberate retries. Fixtures are invented.

## FAIL before correction

`swift ui/b002-webkit-check.swift ui/b002-csv-events.dom.js`:
32 assertions, 26 failures. Real File/DataTransfer objects emitted bubbling
input/change events. The form increased the chooser's captured revision again
while byte reading yielded, silently discarding valid contents. Competing reads
and delayed preview responses also reproduced stale ownership problems.

## PASS after correction

- The file handler owns its native input/change invalidation exactly once;
  form listeners skip those events. Other real textarea/kind events still
  invalidate review and cancel previous file tokens.
- Both the revision and read token must still be current before updating text
  or reporting an error. Only the current owner may change preview availability.
  An earlier preview response cannot unlock a later invalid selection.
- Valid bubbling CSV fills the textarea and enables preview. Reverse A/B
  completion, manual edits, kind changes and delayed binary errors cannot
  overwrite newer text or revive the earlier review.
- Wrong suffix followed by valid CSV recovers. Empty/BOM-only files reject;
  UTF-8 BOM accepts without converting textual leading zeroes or source IDs.
  Re-selecting the same filename is possible and requires a fresh preview.
- Explicit same-source retry keeps identical CSV sources and uses a deliberate
  new write intent. The actual Tauri/SQLite test verifies dry-run changes no
  stored row or connection change count, first posting inserts one opening,
  retry inserts zero, and a conflicting source preview also writes nothing.

| Check | Result |
| --- | --- |
| Native WebKit bubbling/race suite | PASS: 32 assertions, 0 failures. |
| Native WebKit invalid-selection/template suite | PASS: 32 assertions, 0 failures. |
| `cargo test --workspace b002_import_preview` with dev/test debug and incremental disabled | PASS: 1 actual Tauri/SQLite regression, 0 failures. |
| `node --test ui/*.test.cjs` | PASS: 200 tests, 0 failures. |
| `cargo build --package wise` with dev debug and incremental disabled | PASS: macOS debug application. |
| `git diff --check` and staged public-evidence guard | PASS. |

The WebKit bridge records UI requests with invented responses; the separate
actual Tauri test proves database behavior. This is not a packaged-app import
or physical two-machine test. Real data and release HOLDs remain.
