# Item 13 UI review

Real-data and release HOLD retained. No official checkbox changed. No main merge.

| Requested surface | Verified scope in this change | Remaining limitation |
| --- | --- | --- |
| BH lookup, preview and reprint | New case-insensitive BH filter, reload, A4/A5 embedded preview, print action; fresh read before opening | Client sees its own invoices; server sees accepted invoices. Native printing still requires manual acceptance |
| Unique printed identity | Original BH retained on local/server posting and replacement; no SQLite ID printed | Old server history without a retained BH cannot be reconstructed; explicit refusal |
| Original vs current debt | Separate original snapshot and current reconciliation with net later collections | Per-invoice remote payment history is not pulled to all clients; local figures labelled provisional |
| Cancelled invoices | Prominent cancelled mark in shared preview/print HTML | No physical print acceptance claimed |
| Price units | Sale unit and price base unit displayed separately on both papers | Historical payload without a base label falls back to the catalogue base unit |
| Accent-free/code/barcode search | Existing core search and UI bridge retained; add-to-sale action retained | No new scanner hardware acceptance |
| Customer and pricing tier | Existing selectors retained; switching customer refreshes the selected tier price | Full checkout usability review remains |
| Warranty serial | Existing assignment and lookup moved to sales; selector labels invoices by BH and picks their customer | Assignment is after sale and local; no atomic checkout/serial replication claim |
| Two-machine sync conflicts | Existing rejected BH/reason, provisional warning, supplier partial/full-refund selection and actual receipt actions retained; sync UI regressions run | Customer conflict resolution UI and general locked-document correction workflow remain incomplete |
| Import/retry failed rows | New typed CSV dry-run then explicit post/retry of reviewed contents; row errors escaped; editing invalidates review | No spreadsheet file picker/parser; product/party collision behavior stays as specified |
| Server-owned period state | New read-only screen reads the same source as the core lock guard, labels cached snapshot and time | No new close/reopen controls; clients cannot override server locks |
| Debt ageing | New customer/supplier view with chosen Vietnam-date cutoff and current-net explanation | No historical payment cutoff, as specified |
| Audit log | New read command view shows actor, role, machine, time, action and escaped metadata | Pagination and human-readable action labels remain future UI work |
| Negative stock | Displays signed quantity and signed stored carrying value from the existing cost engine | Latest client stock may remain provisional; a snapshot without value is labelled unknown, never fabricated as zero |

A4/A5 share the specified cream background, teal heading/table/total, buyer and
seller blocks, warehouse per line, discount, original paid/debt, amount in words,
signatures and configurable local seller/footer. Large/multi-page invoices and
physical A4/A5 output still need manual acceptance. Windows native printing is
not established merely by a successful build.

Local FAIL/PASS evidence is in the companion summaries. Exact-head remote CI is
checked after pushing this branch and reported in the final delivery; these
local summaries do not pre-claim its result. CI includes the new UI suites on
both Linux and Windows. Node is configured before Rust tests because the total
invoice regression feeds real Rust results into the UI handler harness.
