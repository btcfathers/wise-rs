# Items 11/12 FAIL evidence (filtered)

Invented fixtures only. Real data and release remain HOLD. Checklist unchanged.

Before implementation: SPEC section 1 does not specify durable listener
settings or startup-error handling. These are acceptance items 11/12, distinct
from implementation Tasks 11/12. The requested scope covers both items.

Item 12 GAP: existing loopback and Gate 5 tests do not contain one complete
two-file SQLite fixture covering disconnected sale, durable outbox after
reopen, HTTP reconnect, replay, and isolated verified backups for both files.
This is a coverage gap, not an observed product failure. Recorded before
writing the fixture.

| Before-fix check | Observed result |
| --- | --- |
| `cargo test --workspace item11_saved_server_restarts_via_desktop_setup` | FAIL: 0 passed, 1 failed |
| `node --test ui/sync.test.cjs` | FAIL: 7 passed, 1 failed |

Item 11: save server role and a reserved loopback bind address in SQLite,
close/reopen the file, release the reservation, then call the shared setup
function invoked by desktop startup. TCP connection fails: no listener opens
without the manual UI action. UI regression also fails to load the durable
address/status without browser storage. These are assertion failures, not
compilation failures. Raw output stays ignored locally.
