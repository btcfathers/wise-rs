# Gate 5 decisions before implementation

Scope: acceptance checklist item 8 only, starting at 2f17b2c. Invented data only.
Real data and release remain HOLD; this is not owner acceptance.

SPEC sections 1, 6 and 8 do not define restore reconciliation with later
revocations, unacknowledged documents or issued printed numbers. A destructive
SQLite replacement contradicts those requirements and append-only history.

- Restore is non-destructive recovery: retain current documents, append-only
  history, mutable document status, caches and sync acknowledgements; supplement
  missing rows from the verified snapshot. Reject conflicting immutable history
  or relational identities before changing the live database. Never use restore
  as a document rollback or cancellation mechanism.
- Current users, PINs, device bindings/revocations and local pairing credentials
  remain authoritative. Backup-only users/devices are inactive/revoked. Invalidate
  all existing pairing codes and require explicit local reauthentication after
  restore; old credentials cannot grant permission. No automatic re-pairing.
- Keep all outbox payloads, printed/global IDs, local document mappings, ledger
  entries, rejection evidence and ACK states. Sent/failed unacknowledged work
  becomes retryable, conflicts stay held, and ACKed work stays ACKed. Server
  processed identities/content checks survive too, including lost-ACK retries.
- Keep the current device namespace. Raise the sequence to the maximum from
  current state, same-device backup state and retained printed identities.
  A fresh installation keeps its new namespace; it cannot infer unseen issued
  numbers from an old backup. Cross-device pending work requires explicit
  recovery on its original device rather than silent identity reassignment.
- Prepare and check recovery in a separate SQLite database, including foreign
  keys, before installing it with SQLite backup API. Keep the verified
  pre-restore snapshot for recovery. No history triggers are removed.
