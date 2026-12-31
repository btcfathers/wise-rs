# Item 9 PASS evidence (filtered)

Invented fixtures only. Real data and release remain HOLD; checklist unchanged.

| Check | Result |
| --- | --- |
| `cargo test --workspace` | PASS: 186 unit + 37 integration = 223; 0 failed |
| Item 9 integration suite | PASS: 11 tests |
| Gate 5/5b/5c and legacy-PIN restore regression | PASS: 15 tests within the unit suite |
| `node --test ui/*.test.cjs` | PASS: 27 tests, including 6 authentication tests |
| `cargo build --release --package wise` on macOS | PASS |
| `git diff --check` | PASS |
| `node scripts/check-public-evidence.cjs --self-test` | PASS |

Fresh migrations create no user or current actor. The Vietnamese application
entry gate requires deliberate director-profile creation and matching PIN
confirmation. Failed setup rolls back the entire profile/PIN/session change.

PIN storage uses RustCrypto `argon2` with Argon2id v19, 19,456 KiB memory,
two passes, one lane, 32-byte output and a random 16-byte SQLite-generated
salt. A PHC string in the existing hash BLOB stores all parameters and salt;
the old salt column is cleared. Equal PINs produce different hashes.
Library API reference: [RustCrypto Argon2](https://docs.rs/argon2/0.5.3/argon2/).

Legacy SHA-256 plus salt is accepted only for verification, then replaced
transactionally on successful login. Wrong PINs retain hash and session,
append failed-auth audit, and never log the PIN. Existing PHC hashes are
verified without downgrade or unnecessary rewriting. Malformed records fail
closed. Non-empty PIN remains the minimum; no reset or lockout policy is added.

The old PIN-less default profile keeps its ID and history but gains no rights
until explicit setup. If no director PIN exists, setup may retain that active
profile or create a new one. Existing PIN-bearing inactive profiles also block
unauthenticated bootstrap. Accountant behavior after initial setup is retained.

Local sessions now retain their authenticated profile separately from the
temporary device-token actor used by sync audit. Existing test helpers use
the public setup/login API; there is no test bypass in product code.
Restore code and guards are unchanged. A real old-format fixture snapshot
with SHA-256 and no new session column cannot replace the current Argon2 PIN,
revive the old PIN/session, or create a profile after restore.

The public-evidence guard is run against staged content before commit/push.
Exact-head CI run IDs and conclusions are recorded in the final handoff.
Native interactive desktop entry and installation on Windows/Linux are not
manually exercised here; cross-platform tests/builds are delegated to CI.
No main merge or release is performed. Raw output remains ignored locally.
