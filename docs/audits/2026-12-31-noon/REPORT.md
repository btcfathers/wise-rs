# Noon audit, 2026-12-31

Scope: only the two noon audit findings, based on clean main at
`70498a947686ff3a724fc9b0cc35c23bb8e3a382`. All test data is invented.

## Specification decisions recorded before implementation

- The debt-file hash shortcut contradicted independent successful-row import:
  an existing hash could conceal unsuccessful sources. Debt retries must
  classify every source, keep unresolved row errors, and preserve successful
  append-only entries. Catalogue/party-file idempotency stays unchanged.
- Period guards existed on the server, but transport of authoritative period
  state and client treatment of period rejections were unspecified. Paired
  clients now consume server period state, cannot close/reopen locally, and
  retain rejected documents as visible conflicts with provisional local effects.

## Red evidence (before the corresponding production change)

- `red.log`: six new core regressions, 0 passed / 6 failed. Reproduces the
  partial 300,000 / 700,000 import, transient insert failure, missing period
  propagation, local client period changes, missing lock after snapshot
  failure, and offline sale rejection remaining pending instead of conflict.
- `red-ui.log`: two UI failures: conflict count/reason absent and unconditional
  success after a rejected document.
- `red-compatibility.log`: missing server period metadata was accepted as a
  fresh successful snapshot. One failed regression before the compatibility fix.
- `red-ui-disconnect.log`: a failed pull hid the rejection already received
  by push. One failed regression before refreshing local status on error.
- `workspace-initial.log`: the first full run found an extra paging row
  breaking the existing exact 233-row assertion. Production metadata was
  folded into an existing row. The assertion was preserved.

No existing test assertion was weakened or removed. No ledger, document,
period history or audit history is deleted by the fixes. Only derived sync
caches are replaced. Money remains integer dong.

## Verified on the developer Mac

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo test --workspace` | PASS: 163 unit + 18 integration tests | `workspace.log` |
| `node --test ui/sync.test.cjs` | PASS: 3 tests | `green-ui.log` |
| `cargo build --release --package wise` | PASS | `build-macos.log` |
| `node --check ui/app.js` | PASS | Exit status 0 |
| `git diff --check` | PASS | Exit status 0 |

The real loopback sync test verifies that the server adds no sale, stock
entry or processed acknowledgement for the rejected offline sale; the client
keeps its original posted document, printed identity, payload and stock
history. Repeated sync retains one conflict without resubmitting it. Local
stock and receivables remain explicitly provisional for reconciliation.

Debt tests exercise both customer and supplier namespaces, unchanged retry
while a party is missing, a read-only dry run after adding it, successful
700,000 retry, exactly 1,000,000 total, and completed reimport without duplication.
The tests also verify cumulative batch counts and recovery from insert failure.

Native desktop interaction and packaged installer execution were not tested.
`rustfmt` is unavailable in the installed stable toolchain; it was not installed
as part of this audit. The required whitespace check passed.

## Remote verification

Linux and Windows CI run workspace tests, the three UI tests, release build
and installer bundling. The exact commit/run URL and final job results are
reported after pushing this commit; an earlier head's CI is not acceptance
evidence. The separate macOS workflow remains non-blocking as configured by
the existing project; local Mac release build is verified above.

## Operational behavior

Server and clients should run this version together. A server without the
period completeness marker requires an update; it cannot make the new client
claim a fresh snapshot. Offline work continues using the last cached locks.
Reopening propagates on a complete pull but never silently resubmits an
existing period conflict. The original document remains available for
authorized reconciliation. This scope adds no automatic conflict correction.
