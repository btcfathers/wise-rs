# First-run bridge regression: FAIL

Baseline: main commit `082ece5`. Scope: first-run UI and Tauri bridge only.
No specification ambiguity blocks this change. Keep the existing Máy chủ and
Máy trạm labels. Rust authentication and PIN rules remain authoritative.

Reviewed command: `node --test ui/*.test.cjs`.
Outcome before the production fix: **46 tests, 37 passed, 9 failed**.
The ten new first-run tests had one pass and nine expected failures; the
other 36 UI tests passed. This is a manually curated summary, not process output.

Reproduced failures:

- Packaged configuration did not enable the public Tauri global API.
- With only `window.__TAURI_INTERNALS__.invoke` and a saved server choice,
  startup made zero IPC calls instead of reading `auth_status` once.
- Both machine choices hid the role confirmation and its retry button.
- Missing or rejected IPC left uncertain login enabled without visible retry.
- Setup and ordinary login lacked distinct headings and profile-name labels.
- A late auth response reopened authentication after choosing again.
- Auth-specific vertical layout, machine guidance and clear labels were absent.

The passing new test confirms an installation without a saved machine choice
initially shows both role choices and hides authentication and business content.
The harness now derives initial hidden attributes from HTML, dispatches actual
role-button handlers and can supply only the internal bridge or no bridge.
All auth responses and profile inputs are invented fixtures; no database,
real business data or installed application was accessed.
