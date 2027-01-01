# B002 quarantine authorization follow-up — 2027-01-02

Base: `cebadd0`. One authorization/recovery correction, using invented fixtures
only. Local author and committer: `btcfathers`. No merge, push, deployment,
release, real business records or real spreadsheets.

## Specification decision recorded before implementation

SPEC section 8.3 previously required a command-wide hold when a receipt was
absent. That contradicted the requested authorization boundary and allowed
untrusted metadata to deny unrelated work indefinitely. The revised section
requires backend evidence for ordinary isolation and a separate, explicit
director-controlled recovery for unverified original local archives.

## Observed FAIL before correction

| Reviewed regression command | Observed result |
| --- | --- |
| `cargo test --workspace b002_authz` with dev/test debug and incremental disabled | FAIL: 3 tests, 0 passed. Registered Tauri IPC accepted fabricated missing/unknown originals or another profile's real receipt. Rejected-input snapshots detected persisted hold/audit changes. |
| `cargo test --workspace b002_authz_receipt_binding` with the same settings, during the correction | FAIL: 1 test, 0 passed. The additional context matrix caught missing dataset binding. |
| `node --test ui/b002-recovery.test.cjs`, initial new UI regressions | FAIL: 9 tests, 7 passed, 2 failed. Explicit director recovery and acknowledgement of uncertainty were absent. |
| Same UI command, subsequent sign-out regression | FAIL: 10 tests, 9 passed, 1 failed. The new director recovery form/note needed sign-out cleanup. |
| Same UI command, subsequent audit-copy regression | FAIL: 11 tests, 10 passed, 1 failed. New reconciliation details needed explicit Vietnamese labels. |

These are reviewed summaries. Raw captures remain ignored locally and are not
public evidence.

## Implemented boundary and preserved evidence

- Ordinary quarantine verifies an existing receipt's exact ID, scope and
  allowlisted command, its backend-recorded scope owner, current device and
  dataset, and the original profile's authority or director authority. These
  checks also apply to idempotent repeats. Unknown/nonexistent originals,
  mismatched bindings and other profiles are rejected without hold/audit writes.
- A hold without content no longer matches every future write of a command.
  Verified receipt holds stop only equivalent content. All held original IDs
  remain permanent tombstones across commands, review, login and restore.
- `recover_legacy_write_intent` is a separate registered, director-only IPC.
  The UI requires an explicit note after checking the original local archive;
  failure never clears the active pending record or silently falls back to this
  authority. The unchanged original is archived before any isolation request.
- Without a receipt, recovery validates the supported command/arguments and
  stores a canonical digest of the original arguments, never a fabricated
  receipt or a business posting. Camel-case IPC fields, nullable arguments and
  domain defaults are normalized for equivalent-operation protection. Different
  content and other commands remain available to authorized writers.
- Existing NULL-content rows are preserved unchanged. A separate immutable
  director attestation can narrow them using the original archive or a retained
  receipt. An existing NULL row plus a receipt cannot be reported as successfully
  narrowed by merely repeating ordinary quarantine. Audit failure rolls back the
  complete recovery transaction.
- Unknown origins remain `uncertain`. Director review requires the original
  archive attestation, a note and explicit acknowledgement of uncertainty. It
  releases only the equivalent-content guard; it preserves the unknown outcome,
  all money, receipts, outbox and history. The old ID can never be reused.
- UI actions, audit details and uncertainty explanations are Vietnamese.
  Sign-out clears director recovery notes and the previous recovery view.

## Final verification

| Reviewed command/check | Result |
| --- | --- |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace` | PASS: **334 tests**, 0 failures: 259 unit, 23 historical ageing, 15 cross-machine ageing, 8 item 13, 18 item 6, 11 item 9. Binary/doc-test targets contain 0 tests. Includes arithmetic, previous P0/recovery coverage and 8 new authorization/recovery regressions. |
| `node --test ui/*.test.cjs` | PASS: **205 tests**, 0 failures, 0 skipped. Includes all prior UI tests and 4 new recovery/audit regressions. |
| `swift ui/b002-webkit-check.swift ui/b002-recovery.dom.js` | PASS: **25 assertions**, 0 failures. Includes the previous 10 assertions and explicit legacy recovery, refusal preservation, uncertainty acknowledgement and sign-out cleanup. |
| `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --package wise` | PASS: macOS debug desktop build. |
| `git diff --check` and `git diff --cached --check` | PASS. |
| `node scripts/check-public-evidence.cjs --self-test` | PASS. |
| `node scripts/check-public-evidence.cjs` after staging | PASS. |

The expanded native WebKit test initially exceeded the runner timeout. Reducing
redundant timer turns allowed all 25 assertions to complete within the existing
timeout; no assertion or authorization check was removed.

## Regression facts and verification limits

The new Rust tests invoke the actual desktop command registry through Tauri's
test runtime and use SQLite with invented records. They cover authenticated
accountant submissions for fabricated scopes, nonexistent IDs, unknown commands,
another profile's ID/scope and a previously held foreign ID; device/dataset
changes; and rejected legacy recovery without unauthorized durable/audit rows.
Authorized other profiles can still create an expense and sale. Director tests
cover exact equivalent holds, different-content writes, immutable old NULL rows,
atomic audit failure, restart/restore, uncertain review without a fabricated
receipt, and permanent original-ID denial after review. Prior tests retain
before/after-commit behavior, same-person reauthentication, delayed original
submissions, director review, receipt/outbox preservation and restore.

Native WebKit exercises real DOM events and local storage with controlled IPC
responses. It complements the actual registered Tauri/SQLite regressions; it is
not a packaged-app end-to-end claim. A legacy row with no receipt or original
content cannot establish an operation fingerprint by itself: the preserved
browser archive protects its exact draft locally until the director supplies the
original evidence through the dedicated recovery path. Scope-owner rows from an
older schema without dataset evidence also require that explicit recovery path.

Physical multi-machine operation, Windows/Linux builds, installers, signing,
packaging and release verification were not run. No production data or runtime
was touched. This commit records the local correction and checks only; it does
not claim independent approval of the previous HOLD. The resulting commit hash
is supplied in the handoff.
