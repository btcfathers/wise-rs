# B002: CSV selection validation and guidance

The specification requires CSV, preserves opaque codes/source identities and
excludes direct Excel import. No importer business rules were changed.
Fixtures are invented; downloadable templates contain headers only.

## FAIL before correction

`node --test ui/b002-csv-validation.test.cjs`: 15 tests failed. Strict byte
validation and typed blank templates were absent; an invalid choice did not
establish the required preview/write lock.

## PASS after correction

- Require the CSV suffix and decode bytes with fatal UTF-8 handling. Reject
  XLSX/ZIP, ZIP renamed to CSV, binary controls, UTF-16 and malformed UTF-8.
  UTF-8 BOM is removed; textual leading zeroes and source identities remain.
  Empty files are rejected explicitly. No binary is reported as read CSV.
- Invalid selection clears the browser file choice, marks its name invalid,
  invalidates the previous revision/review, and locks preview/write until
  current valid text is supplied. The exact Vietnamese Excel-to-CSV guidance
  is visible. No previous preview can authorize writing old content.
- Three visible steps explain selection, preview and writing after checking.
  The download follows the currently selected type. All five templates contain
  exactly one header row and no data. Both debt templates use
  `source_id,code,amount,debt_date`; party codes and source IDs remain strings.
- Byte-read fixtures now model the browser byte API. Downloaded exchange
  headers are distinguished from visible interface copy; native WebKit
  confirms those internal column names are absent from visible UI text.
- The event-bubbling ownership defect remains for the next ordered item;
  the validation tests do not claim that valid bubbling file loads are fixed.

| Check | Result |
| --- | --- |
| New CSV validation suite | PASS: 15 tests. |
| `node --test ui/*.test.cjs` | PASS: 200 tests, 0 failures. |
| Native WebKit validation and downloadable Blob checks | PASS: 32 assertions, 0 failures, real File/DataTransfer and bubbling change events. |
| Native WebKit form suite | PASS: 8,631 assertions, 0 failures. |
| `cargo build --package wise` with dev debug and incremental disabled | PASS: macOS debug application. |
| `git diff --check` and staged public-evidence guard | PASS. |

The Rust importer is unchanged. Its actual read-only preview and source-ID retry
checks passed in the 325-test P0 checkpoint and are rerun in final verification.
Real Excel files, real business data and release packaging remain HOLD.
