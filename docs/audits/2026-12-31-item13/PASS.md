# Reviewed PASS evidence

All fixtures are invented. No real database, printer or production service used.

| Command | Result |
| --- | --- |
| `cargo test --workspace` | PASS: 184 unit tests, 8 item-13 integration tests, 18 existing integration tests; 0 failures |
| `cargo build --package wise` | PASS: macOS developer-OS desktop executable |
| `node --test ui/sync.test.cjs ui/invoice.test.cjs ui/workflows.test.cjs` | PASS: 21 tests, 0 failures |
| `node scripts/check-public-evidence.cjs --self-test` | PASS |
| `git diff --check` | PASS |

Four mandatory invoice cases: FAIL to PASS without loosening assertions.

1. Two offline tills both have SQLite sale ID 1 but print different original BH
   codes. Core and renderer assertions verify the number is retained after
   server acceptance and duplicate delivery.
2. Invented original total 150,000, paid immediately 50,000 and original debt
   100,000 remain separate from later net collection 60,000 and current debt
   40,000. Both A4 and A5 assert the labels and amounts.
3. Cancelled invoices retain the original snapshot and render `ĐÃ HỦY` on both
   papers, including repeated previews/reprints.
4. Selling one coil at 1,500 dong per metre prints both `cuộn` and `đ / mét`,
   independently of paper size.

The total fixture creates two offline sales, pushes both to a server, repeats
pushes for idempotency, posts the later collection and cancels the other sale.
Its actual Rust result is fed to the real UI handlers through an invented bridge.
Both BH codes are searched, each paper is previewed/reprinted twice, and the
print handler is invoked. Only read commands occur in that UI flow; server total
changes and sync state remain unchanged across lookup/printing. No new document,
outbox row or invoice number is allocated by preview/reprint.

Additional assertions cover immutable snapshot history, failed replacement
rollback, new replacement identity, old-local-outbox read compatibility, explicit
missing-identity refusal, integer amount-in-words conversion, signed negative
stock value, read-only period authority, CSV review/retry, date-based ageing,
escaped audit fields and BH-labelled serial selection. Existing cost arithmetic
and sync tests remain included in the workspace run.

NOT RUN: physical printer output, native Windows/macOS print-dialog acceptance,
installer packaging on the developer machine, release or production deployment.
CI installer/build results are reported separately after exact-head verification.

Review follow-up PASS: the sale-card regression confirms line product/warehouse
details and both below-cost and negative-stock warnings remain visible in BH
lookup results. Embedded-browser rendering of the cancelled A5 fixture confirmed
BH, cancelled status and price unit with no horizontal overflow. This is a
preview check, not physical print acceptance.
