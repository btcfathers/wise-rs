# Backend authorization: FAIL before guard

Invented fixtures only. Real data and release remain HOLD. Checklist unchanged.

The baseline is the items 11/12 branch before this backend authorization fix.
The regression harness uses the same generated Tauri handler registry as the
desktop, with Tauri's mock runtime and real migrated SQLite files. Authorization
was absent while these failures were reproduced; no UI hiding is involved.

| Reviewed command | Outcome |
| --- | --- |
| `cargo test --workspace command_auth_` with the initial five regressions | Expected FAIL: 0 passed, 5 failed; existing 192 unit tests filtered |
| `cargo test --workspace command_auth_manual_server_and_backup_matrix` with guards absent | Expected FAIL: 0 passed, 1 failed; all nine combinations below bypassed authorization |

| Session | Manual server open | Manual backup | Configure backup |
| --- | --- | --- | --- |
| Signed out, stale director actor retained | Unauthorized success | Unauthorized success | Unauthorized success |
| Accountant | Unauthorized success | Unauthorized success | Unauthorized success |
| Durably locked by successful restore | Unauthorized success | Unauthorized success | Unauthorized success |

The other initial failures established that first-run and signed-out sessions
could read warehouses, a locked session could export another backup, and an
already listening server accepted an idempotent manual reopen after the local
authenticated principal was cleared. Director setup, verified backup and actual
restore were used to create the locked fixture. Raw compiler and process output
remain ignored and are not public evidence.
