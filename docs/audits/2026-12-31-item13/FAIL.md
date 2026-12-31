# Reviewed FAIL evidence

All fixtures are invented. Raw captures remain ignored and are not public evidence.

| Command | Outcome before the corresponding fix |
| --- | --- |
| `node --test ui/invoice.test.cjs` | FAIL: 0 passed, 5 failed |
| `cargo test --workspace --test item13` | FAIL: 0 passed, 4 failed |
| `node --test ui/workflows.test.cjs` | FAIL: 0 passed, 5 failed |
| `cargo test --workspace --test item13 item13_negative` | FAIL: 0 passed, 1 failed |
| `node --test ui/workflows.test.cjs` with sale-serial regression added | FAIL: sale-serial screen regression |

Invoice failure causes:

1. The renderer printed SQLite ID 1 for both invented tills instead of distinct
   `BH-FAKE-A-00000001` and `BH-FAKE-B-00000001`. Core listing did not expose BH.
2. A 150,000-dong sale with 50,000 paid immediately and 60,000 collected later
   mixed original paid with current 40,000 debt. Original debt and later receipts
   were missing as separate fields/sections.
3. Cancelled preview/reprint lacked the explicit `ĐÃ HỦY` mark.
4. A coil sold at a per-metre price did not print `đ / mét` on A4 or A5.
5. No BH search control existed. The server did not preserve printed identity
   for accepted invoice lookup. Product names were read from the live catalogue.

Other UI failures: missing period, CSV retry, ageing and audit controls; negative
stock omitted its negative carrying value; serial controls were outside sales
and used an unlabelled local numeric invoice ID.

Test-fixture correction during validation: the literal expected timestamp for
Vietnam midnight on the selected date was corrected to 1798650000. The UI
already computed that UTC conversion correctly. No assertion was removed,
weakened or changed to accept the previous broken application behavior.

Review follow-up: a new sale-card regression failed when the BH-list replacement
omitted existing below-cost/negative-stock warnings and line details. The card
was corrected to retain those warnings; the added assertion was kept unchanged.
