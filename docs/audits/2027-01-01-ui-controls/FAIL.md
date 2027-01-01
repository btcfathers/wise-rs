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
