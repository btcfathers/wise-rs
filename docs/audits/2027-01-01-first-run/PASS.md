# First-run bridge and authentication UI: PASS

Scope: one small first-run repair based on main `082ece5`. No Rust source,
backend authentication, Argon2 parameters, business calculations or PIN
requirements changed. All fixtures are invented.

## Cause and repair

The static frontend read only `window.__TAURI__.core.invoke`, but packaged
configuration omitted `app.withGlobalTauri`. Tauri 2 defaults that flag to false.
The previous test harness always supplied the global API, masking the mismatch.
The role picker was hidden before `auth_status`, and the failure path never
exposed the existing role confirmation or its retry button.

Enable the supported public global API explicitly and keep a small
`window.__TAURI_INTERNALS__.invoke` fallback. The fallback is defensive; the
public API plus configuration is the primary integration. Both conditions have
regression coverage. Reference: [Tauri 2 core API](https://v2.tauri.app/reference/javascript/api/namespacecore/).

First startup shows Máy chủ and Máy trạm before authentication. After selection,
show the selected machine role and Chọn lại alongside authentication in the
same card. Empty installations explicitly show Tạo Giám đốc lần đầu, guidance,
Tên Giám đốc, Mã máy with an invented example, fixed director permission, PIN,
confirmation and a clear submit action. Ordinary login retains an explicit
permission choice with no default director. Auth-only CSS stacks full-width
fields vertically. Successful authentication hides the setup card.

Bridge failures display Vietnamese guidance and preserve role retry; uncertain
login is disabled. Choosing again clears PIN inputs and hides authentication.
An auth-status response for a cancelled machine choice cannot reopen the form.

## Verified commands and outcomes

- `node --test ui/*.test.cjs`: **46 passed, 0 failed**. Includes ten new
  first-run regressions; baseline was 37 passed and nine failed (see FAIL.md).
- `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace`:
  **273 passed, 0 failed**: 198 library tests and 75 integration tests
  across five suites (23, 15, 8, 18 and 11). Binary and doc-test targets
  contained zero tests. Existing arithmetic and authentication coverage passed.
- `CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --workspace`:
  **PASS**, local macOS debug build. No local release build or installer build.
- `git diff --check`: **PASS**.
- `node scripts/check-public-evidence.cjs --self-test`: **PASS**.
- After staging, `node scripts/check-public-evidence.cjs`: **PASS**.

Chrome rendering checks at a 960 by 680 viewport, using invented auth-state
responses, confirmed both machine choices, the setup heading, selected role,
working retry, vertical setup/login fields of equal full width and no horizontal
overflow. Missing-bridge behavior was checked using actual role-button clicks.
This was browser rendering evidence, not a packaged native application test.

## Delivery and limits

The CI branch filter now includes this branch so a push runs Linux and Windows
workspace/UI checks, release builds and installer bundling. Exact-head workflow
results are reported separately after push; local PASS alone does not establish
installer or native runtime readiness. Git author and committer were checked as
btcfathers with the GitHub noreply address.

No installed application was replaced or launched. Retest of rebuilt WISE.app
on an empty installation remains for the designated reviewer after merge.
No merge to main, real Excel access, publication, signing or real data import
is part of this change. Raw process output stays ignored and is not evidence
published in the repository.
