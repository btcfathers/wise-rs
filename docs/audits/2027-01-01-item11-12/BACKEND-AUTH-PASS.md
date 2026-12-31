# Backend authorization: command review and PASS evidence

Invented fixtures only. Real data and release remain HOLD. Checklist unchanged.

## Policy resolved for this fix

The previous spec did not explicitly assign manual listener administration,
backup export/configuration or pairing administration to a role. The owner's
instruction assigns them to the director. Existing accountant business access
is retained, including catalogue work and normal documents. Price changes,
period closing, cancellation approval, opening stock and server conflict
resolution keep their existing core restrictions.

All 90 registered Tauri commands were reviewed. Exactly three are available
without an authenticated session; the other 87 reject first-run, signed-out
and restore-locked sessions. Shared connection helpers check the local session
under the database mutex before executing business reads/writes. Manual server
open checks director authority under that same mutex before path lookup, runtime
access, bind or persistence. Request role strings cannot grant authority.

## Complete command classification

Public authentication/stateless commands (3): `auth_status`, `set_current_user`,
`check_update_manifest`. Existing first-setup, current-profile, PIN and restore
rules still apply inside `set_current_user`; the manifest check has no database
or network access.

Director commands (16): `configure_backup`, `backup_now`, `backup_status`,
`restore_backup`, `start_sync_server`, `create_pairing_code`, `pair_device`,
`store_sync_pairing`, `revoke_sync_device`, `set_director_pin`,
`set_product_prices`, `close_period`, `reopen_period`, `approve_cancellation`,
`resolve_sync_conflict`, `mark_sync_refund_paid`. Restore, price, period,
cancellation and conflict checks also remain in their existing core boundaries.

Authenticated business reads (34): `list_warehouses`, `list_groups`,
`list_products`, `list_units`, `search_products`, `resolve_product_warehouse`,
`list_suppliers`, `list_purchases`, `list_sync_conflicts`,
`supplier_refund_receivable`, `list_customers`, `list_prices`, `current_user`,
`period_status`, `list_audit_log`, `list_cancellation_requests`, `list_sales`,
`sync_status`, `negative_stock_list`, `list_transfers`, `lookup_warranty_serial`,
`list_customer_opening_debts`, `list_supplier_opening_debts`,
`profit_for_period`, `customer_ageing`, `customer_refund_payable`,
`supplier_ageing`, `total_warehouse_report`, `revenue_by_product_report`,
`revenue_by_industry_report`, `profit_report`, `stock_movement_report`,
`customer_ageing_report`, `supplier_ageing_report`.

Authenticated business operations (37), retaining existing core rules:
`save_warehouse`, `retire_warehouse`, `delete_warehouse`, `save_group`,
`delete_group`, `save_product`, `retire_product`, `delete_product`, `add_unit`,
`save_supplier`, `create_purchase`, `cancel_purchase`, `replace_purchase`,
`save_customer`, `create_sale`, `cancel_sale`, `replace_sale`,
`confirm_cross_warehouse`, `sync_now_command`, `confirm_transfer_receipt`,
`cancel_transfer`, `create_transfer`, `create_return`, `register_warranty_serial`,
`sell_warranty_serial`, `create_customer_payment`, `create_supplier_payment`,
`create_customer_opening_payment`, `create_supplier_opening_payment`,
`cancel_customer_opening_payment`, `cancel_supplier_opening_payment`,
`create_expense`, `cancel_customer_payment`, `cancel_supplier_payment`,
`cancel_expense`, `create_stocktake`, `import_legacy_csv`. Accountant corrections
still request approval; an opening stocktake still requires a director.

Internal autostart reads only the saved server configuration and is not an IPC
command. Previously approved scheduled backup also stays internal. These paths
do not let an unauthenticated caller change settings or request an export.

## Verified behavior

| Reviewed command | Outcome |
| --- | --- |
| `cargo test --workspace` | PASS: 198 unit + 37 integration = 235 tests; 0 failed. The original 229 tests remain unchanged; six regressions were added. |
| `node --test ui/*.test.cjs` | PASS: 29 tests, 0 failed |
| `cargo build --release --package wise` on macOS | PASS |
| `node scripts/check-public-evidence.cjs --self-test` | PASS |
| `git diff --check` | PASS |

The staged-content public-evidence guard is run after staging and before push.

Six added regressions exercise the actual Tauri IPC handlers. The exhaustive
denial cases derive command names from the production registry, supply typed
arguments, and require the Vietnamese authorization reason; an IPC argument
decoding error does not qualify as a successful denial. Each of the 87 protected
commands is checked for first-run, signed-out and restored/locked sessions.

The focused matrix checks all nine combinations of signed-out/accountant/locked
sessions with manual open, manual backup and backup configuration. Rejection
does not create the requested directory, a backup-history row or server role.
The accountant still reads invoices, products, prices, reports and audit, saves
a warehouse and posts an invented expense, while administration is denied.

An authenticated director configures and creates a real backup artifact and
opens a real loopback listener. An idempotent manual reopen is denied after
sign-out and after actual restore. A wrong PIN keeps the lock. The current PIN
restores business access, manual backup and server open. The internal desktop
startup helper still opens the director-approved saved listener with the durable
restore lock present; no login or UI click is required for that startup.

Native interactive use, physical-machine networking, installation, real data
and release are not tested or authorized by this evidence. CI run IDs and final
merge status are reported only after the corresponding exact commit completes.
