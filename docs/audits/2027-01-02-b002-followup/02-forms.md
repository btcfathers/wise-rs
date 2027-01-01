# B002: align forms across modules

Only invented labels and helper text were used. No logo or palette changes.

The specification does not define label/help alignment tracks. The approved
follow-up requires shared top edges, standard controls and wrapping help.

## FAIL before correction

`swift ui/b002-webkit-check.swift ui/b002-forms.dom.js --layouts`
failed before the change: 6,431 assertions, 188 failures. Measurements found different label/control tops in
sales, inventory, purchasing, debt, reports and settings, including the loan
form. The Vietnamese custom file chooser was absent. The original forms used
bottom alignment, so helper height and wrapped labels displaced neighboring
fields and submit buttons.

## PASS after correction

- Labels, controls/actions and help use three shared grid tracks. Labels and
  control top edges in each visual row differ by at most 1 CSS pixel.
- Standard text, number, date and select controls are 44 CSS pixels tall.
  Checkboxes retain their checkbox size within an aligned control row;
  textarea height remains flexible. Existing responsive spans remain.
- Native WebKit checks every module and pane, with and without helper text,
  long wrapping helper content, standard heights, submit alignment and absence
  of horizontal clipping. Sizes: 1366x768, 1280x720, 1024x768, 960x680 and
  720x520, each at page zoom 100% and 150%.
- File selection uses an accessible Vietnamese button and a wrapping filename
  below it. The existing file-input ID and read-only preview flow are retained.
  File validation and the bubbling-read defect are handled in later ordered
  follow-up items.

| Check | Result |
| --- | --- |
| New native WebKit form measurements | PASS: 8,631 assertions, 0 failures, 10 size/zoom combinations. |
| `node --test ui/*.test.cjs` | PASS: 185 tests, 0 failures. |
| `swift ui/v12-controls-check.swift` | PASS: 1,442 assertions, 16 money editors, 12 date/time editors. Local invented-data screenshot visually inspected. |
| `swift ui/layout-check.swift` | PASS: 231 layout cases, 7 sizes, 0 failures. |
| `cargo build --package wise` with dev debug and incremental disabled | PASS: macOS debug application. |
| `git diff --check` and staged public-evidence guard | PASS. |

Rust source is unchanged since the P0 checkpoint, where all 325 workspace tests
passed. Physical devices and real data remain HOLD.
