# Items 11/12 PASS evidence (filtered)

Invented fixtures only. Real data and release remain HOLD. Checklist unchanged.

| Check | Result |
| --- | --- |
| `cargo test --workspace` | PASS: 192 unit + 37 integration = 229; 0 failed |
| `cargo test --workspace item11_12_tests` | PASS: 6 tests |
| `node --test ui/*.test.cjs` | PASS: 29 tests |
| `cargo build --release --package wise` on macOS | PASS |
| `git diff --check` | PASS |
| `node scripts/check-public-evidence.cjs --self-test` | PASS |

Item 11: the exact startup helper called by desktop setup opens a real TCP
listener after saved server settings survive closing/reopening a SQLite file.
Manual open saves `machine_role=server` and `server_bind_addr` transactionally
in local `sync_state` only after bind succeeds. Repeating open at the active
address is idempotent; a different active address is reported explicitly.
Unconfigured/client machines never auto-listen. Busy ports, malformed addresses
and unspecified interfaces produce Vietnamese status without failing setup;
a sale still posts offline and manual retry succeeds after the port is freed.
A persistence failure rolls back configuration and drops the new listener.
UI tests show saved address/status without browser storage and manual recovery.

Item 12: one fixture opens separately migrated `server.sqlite3` and
`client.sqlite3`. An offline sale remains pending across file close/reopen
with the same BH number and payload. It sells two invented units for 300,000
dong, receives 50,000 and owes 250,000. A server-only receipt makes reconnect
pull observable: client stock changes from 8 units/800,000 dong to the server's
13 units/1,300,000 dong. The server posts one sale, three stock rows and two
customer rows (receivable and payment), with 200,000 dong sale cost. Two HTTP
replays return accepted/already-present without changing those counts/balances.
A subsequent pull keeps client pending at zero and preserves the printed number.

Both machines then create distinct pending invented expenses. Each live
connection uses the existing SQLite online-backup API into its own directory.
Each snapshot has a matching independently calculated SHA-256/sidecar,
successful integrity/foreign-key checks, its own device namespace/token and
outbox, and no foreign plaintext token in its bytes or foreign-device outbox
rows. A server's authorized client token hash legitimately remains on server.
Restoring each machine's own snapshot rejects an altered checksum without
changing business state, then succeeds with a verified pre-restore backup,
pending work/identity/token retained and the session closed until PIN login.
No restore, arithmetic, authorization, invoice or public-evidence guard is relaxed.

Staged-content evidence guard is run before commit/push. Exact-head Linux and
Windows CI run ID/conclusions are reported in the final handoff after completion.
Native interactive restart, real Tailscale/LAN connectivity, installation and
acceptance item 10 on two physical machines are not tested here. Item 10 still
requires owner testing/photos. No main merge or release is performed.
