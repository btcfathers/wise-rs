# Cross-machine debt ageing: FAIL before fix

All fixture facts are invented. Baseline: main commit `9112b3d`.
Raw output is excluded from Git; this is a manually reviewed summary.

## Topology and reproduction

Three independent on-disk SQLite databases: client A reads reports, client B
creates documents, and a dedicated server holds accepted documents. Both clients
are paired independently. The existing HTTP push and paged pull transport runs
on ephemeral loopback listeners. Business codes agree; A deliberately has
additional parties so local numeric IDs differ. No physical-machine or Tailscale
connectivity claim is made.

A synthetic fully paid stock seed permits the customer sale; it introduces no
debt. B then creates a customer sale for 1,000,000 dong, or a supplier purchase
for 1,000,000 dong, and pushes it. A pulls and requests the same inclusive ICT
report day. Separate cases import a 300,000-dong opening with an invented
source ID on A, replay that import, and pull.

## Reviewed commands and outcomes

- `CARGO_TARGET_DIR=target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --test debt_ageing_cross_machine`: **FAIL**, 6 tests failed, 0 passed.
- `node --test ui/ageing-cross-machine.test.cjs`: **FAIL**, 6 tests failed, 0 passed.

The six original Rust regressions fail on the intended assertions:

| Case | Customer | Supplier |
| --- | --- | --- |
| A after pull versus server | A 0; server 1,000,000 | A 0; server 1,000,000 |
| Paired A before any pull | Returns a report instead of incomplete | Returns a report instead of incomplete |
| Unreconciled opening in system total | A 300,000; server 0 | A 300,000; server 0 |

Opening-import replay already preserves one source entry; the defect is its
admission to system reporting without server reconciliation, not duplicate
import insertion.

The six UI regressions cover both party types: explicit snapshot and aggregate
display, incomplete data with an opening awaiting reconciliation, and clearing
a previous zero result after a report error. The baseline cannot render the
required coverage metadata and retains an old result after a command failure.

## Cause

Pull carried current balances but no effective-time debt inputs. Ageing read
only each client's local sale, purchase, payment and opening history. Current
balance adjustments cannot reconstruct historical ageing. Opening imports and
their payments have no outbox, yet local openings entered aggregate ageing.
The report command and UI exposed no completeness contract.
