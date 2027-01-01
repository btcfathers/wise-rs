# UI controls regression — FAIL before changes

Baseline: `ac11c42`. Scope: UI controls, navigation errors, CSV selection,
and compact machine status. No business data or desktop database was used.

Command: `node --test ui/controls.test.cjs`

Result: **FAIL — 12 tests, 1 passed, 11 failed, 0 skipped.**
This was the initial regression suite, executed before implementation changes;
additional selection and file-read race checks were added during the repair.

- Shared native-select reset, SVG chevron and text clearance already passed.
- Number inputs lacked global WebKit/Firefox spinner suppression and left-aligned placeholders.
- Module/grid shrink constraints, narrow single-column forms and full-row long selectors were missing.
- Navigation retained the previous error banner and its error styling.
- Error objects produced duplicate technical prefixes; later errors needed normalization.
- A delayed invented IPC rejection reappeared after navigation away and back.
- CSV file selection and an unwrapped full-row preview action were missing.
- Editing during an in-flight preview could authorize obsolete CSV for writing.
- File-read safety checks could not run because the chooser handler did not exist.
- Machine status remained inside Overview rather than in a compact workspace footer.

These are static CSS/HTML contracts and execution of real UI handlers through
the existing invented-data bridge harness. They do not measure rendered pixels
or establish native WebView/device readiness. Raw test output is kept only in
ignored local logs.

## Supplemental user-facing wording regression

Baseline: `956203b`. Command: `node --test ui/controls.test.cjs`.

Result before wording changes: **FAIL — 23 tests, 16 passed, 7 failed,
0 skipped.** The literal-reader self-check and the existing 15 controls
regressions passed.

Reviewed failures:

- HTML help, labels and placeholders exposed internal import, date-format,
  implementation and identifier terms.
- Application display literals exposed implementation and cached-data jargon.
- CSV help lacked plain Vietnamese field meanings, a concrete date example,
  stable-source retry guidance and an understandable Excel limitation.
- Invented import diagnostics leaked internal field names instead of Vietnamese
  explanations; diagnostic content must remain escaped and source data unchanged.
- Invented application errors leaked implementation and cached-data terms.
- Audit presentation exposed action, role, object-type and detail-key codes.
- Serial lookup displayed the internal availability status.

This is a manually reviewed summary. Raw output remains in ignored local logs;
no process output, machine identity, address or business data is included here.
