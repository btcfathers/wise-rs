<p align="center">
  <img src="docs/assets/wise-logo.svg" alt="WISE" width="246">
</p>

# WISE

**Warehouse, Inventory, Sales, Expenses** — offline-first business management
for building-materials and sanitary-ware retailers, written in Rust with Tauri
for Windows, macOS and Linux.

One installer, two roles chosen on first run:

- **Server** — holds the shared data, sells like any other till, runs 24/7,
  no separate database server to install.
- **Client** — connects to the server (typically over Tailscale); keeps
  selling, issuing stock and printing invoices while offline, then syncs
  automatically when the connection returns.

Highlights:

- User-defined warehouses (product-line warehouses); a consolidated
  "total warehouse" report shows quantities and stock value at cost.
- Weighted-average cost with landed-cost allocation (freight, handling,
  supplier discounts, buy-X-get-Y-free promotions).
- Multi-unit products with conversion (coil/metre, length/metre, box/piece),
  accent-insensitive search, barcode and specification lookup.
- Customer and supplier ledgers, retail/trade/project pricing, returns,
  warranty serials, A4/A5 sales invoices (no VAT invoicing).
- Director/accountant roles, audit log, period closing, automatic backup
  and restore.

Status: the desktop app includes sales, inventory, purchasing, debt, reports,
offline sync and backup tools. Setup and pairing are required before shared
work. See [docs/SPEC.md](docs/SPEC.md) for the specification and
[docs/TASKS.md](docs/TASKS.md) for the implementation plan.

License: AGPL-3.0 (see [LICENSE](LICENSE)).
