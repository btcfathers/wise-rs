# P0 idempotency: FAIL before harness correction

All fixture values are invented. This summary records the pre-correction
checkpoint. Raw process output stays in ignored local logs and is not part of
the public evidence.

## Scope questions found before implementation

- The spec requires globally unique offline document IDs and idempotent sync
  in §1, plus append-only corrections in §4, but does not define idempotency
  for local UI writes that are not sync documents or how uncertain IPC results
  survive renderer restart.
- The spec does not state whether non-document administrative writes and loan
  entries use the same intent receipt. P0 uses one durable write-intent
  boundary for these commands; the business ledger remains append-only.
- The spec requires offline replay and order-independent cost, but does not
  define a UI concurrency contract for double click, repeated Enter, or slow
  IPC. P0 treats each submission as one in-flight action and preserves its ID
  after an uncertain acknowledgement.

## Reviewed outcomes

- Filtered P0 Rust suite: **PASS**, 26 tests, 0 failed.
- Full UI suite at the checkpoint: **FAIL**, 160 passed and 1 failed out of
  161. The failure was `P0 loan submit and reverse/refund/cancel actions share
  an in-flight gate`.
- The action test used an async harness helper that awaited each delegated DOM
  listener before invoking the next one. That deferred browser event dispatch
  to a microtask, so its synchronous call-count assertion ran before the
  listener began. The app's `onWrite` gate already set its lock synchronously.
  The required correction is to model browser dispatch synchronously in the
  harness while leaving the assertion intact.

No production or real business data was used.
