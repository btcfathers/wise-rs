# B002 P0: interrupted transaction recovery

Only invented fixtures were used. Raw output stays ignored. No release.

## Scope decision

The specification binds replay to the original login, device and dataset but
previously offered no path after that scope changed. Isolation adds independent
read authority; it does not relax replay or transfer the original identity.

## FAIL before correction

- `node --test ui/b002-recovery.test.cjs`: 5 tests failed. No isolation action
  existed; a stale pending slot could not be separated from current work.
- `cargo test --workspace b002_recovery_tests`: the initial 3 tests failed.
  The recovery commands were absent from the actual Tauri registry.
- An additional before-commit review regression failed: conclusive local
  absence was still reported as uncertain after isolation.

## Verified behavior after correction

- The original browser record is archived unchanged before the pending slot
  can be freed. Isolation failure keeps that slot. No business command is
  resent. Scope mismatch still rejects normal lookup, edit and replay.
- Immutable database holds and reviews retain the original scope, ID and
  receipt digest. Existing receipts, outbox and ledger entries are unchanged.
  Isolation/review and their audits commit together or roll back together.
- The original profile or a director may read only receipt outcome and request
  identity. Other profiles cannot inspect or list those receipts. Legacy
  scopes without an established owner require a director. Read inspection
  changes no rows. Switching profiles clears the previous recovery view.
- A hold permanently blocks its original ID, including delayed delivery and
  after review. Equivalent content stays blocked until explicit director
  review. A known receipt permits other content of the same command; unrelated
  work uses the current scope normally.
- If there is no receipt, isolation first creates the permanent ID tombstone.
  A recorded original scope on this device then proves no posting survived
  here. A director may explicitly review that absence before a deliberate new
  transaction. No automatic retry is introduced. Unknown/pre-v12 scope with
  no receipt remains uncertain and conservatively holds the same command;
  other commands remain usable. It cannot be declared recovered without
  evidence. A legacy receipt can be inspected without rebinding it.
- Restart, same-person re-login, another profile, supported restore with a new
  dataset generation, pre-commit rollback, post-commit lost acknowledgement,
  immutable history and audit failure are covered.

## Checks

| Check | Result |
| --- | --- |
| `cargo test --workspace` with dev/test debug and incremental disabled | PASS: 325 tests (250 unit, 23 historical ageing, 15 cross-machine ageing, 8 item 13, 18 item 6, 11 item 9), 0 failures. Includes all 5 new recovery Rust tests. |
| `node --test ui/*.test.cjs` | PASS: 185 tests, 0 failures. Includes 6 new recovery UI regressions. |
| `swift ui/b002-webkit-check.swift ui/b002-recovery.dom.js` | PASS: 10 native WebKit assertions, 0 failures. |
| `cargo build --package wise` with dev debug and incremental disabled | PASS: macOS debug application. |
| `git diff --check` | PASS. |
| Public evidence guard after staging | PASS. |
Native WebKit exercises actual bubbling submit/click events, visible recovery,
no draft-payload disclosure, explicit review and profile-switch cleanup.

Physical two-machine operation and real data remain HOLD.

Final audit-copy check: the new isolation/review events initially displayed a
fallback action label. A rendering regression failed before explicit Vietnamese
labels were added and passed afterward. Final complete counts are in README.md.
