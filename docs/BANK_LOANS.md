# Bank loans

Back up the database before upgrading. Opening WISE creates the loan ledger. Existing general expenses stay unchanged. Reconcile any interest already entered there before recording accruals to prevent duplicates.

## Workflow

1. On the standalone machine or server, sign in and open **Công nợ → Vay ngân hàng**. Record each disbursement under its own code with the bank, principal and maturity date.
2. Use a unique voucher reference per entry within that code. Enter transactions chronologically in Vietnam time, in whole VND. A plan records the original instalment amounts by date. Payments consume the earliest instalments separately for principal and interest. Unscheduled principal falls due at maturity.
3. Record the actual non-capitalized interest for each period using **Ghi nhận lãi**. Use the bank statement. Forecasts and rates written in notes do not generate accruals. The expense is included in profit once. Do not enter it again in general expenses.
4. Record the principal and interest portions of each payment separately on the same voucher. Neither may exceed its outstanding balance. A director can reverse the latest active entry with a reason. This corrects the original open period and retains the audit trail.
5. Select a period in **Tổng quan**. Commercial debt covers customers and suppliers. Financial debt shows balances at the cutoff and interest expense for the selected period. Open it to see contracts, remaining estimates and period entries. Warnings use the selected cutoff and Vietnam calendar dates.

## Limits and checks

Paired clients do not synchronize bank loans. Use the server for consolidated profit. This ledger does not initiate transfers. It does not handle capitalized interest. Reminders reflect the entered schedule, which may differ from the lender's actual balance.

On a disposable database, record a draw of 1,000,000,000, accrue 7,000,000 and pay 10,000,000 principal plus 3,000,000 interest. Verify principal 990,000,000, unpaid interest 4,000,000 and period expense 7,000,000. Select a period starting after the accrual and including the payment. Verify the closing balances are unchanged and that period's interest expense is zero.

## Automatic monthly schedule

For a new draw choose the automatic option, enter an initial annual percentage (up to two decimal places), 1–600 instalments and a first due date after disbursement. Maturity follows from the last instalment. Existing loans retain manual schedules. Never enter a second draw to convert an existing balance.

- The first due day anchors each month, clamped to the last calendar day. Holidays do not move dates. Principal is split equally in whole VND with the remainder in the final period.
- For each period, sum principal times calendar days across balance changes, multiply by the annual rate in basis points, divide by 3,650,000 and round half up once to whole VND. Count from and including the start date up to but excluding the due date. A payment reduces the balance from its Vietnam calendar date.
- Actual payments replace projections. Unpaid past instalments keep accruing at the regular rate through maturity. Future projections assume scheduled payments. The displayed residual principal assumes all earlier amounts have been settled. See the rate notices section for overdue balances.
- The suggested accrual is cumulative interest through instalments due today less interest already booked. Check it against the bank, especially for backdated entries. Only confirmed accruals affect profit. Scheduled payments never move money.

## Rate notices and overdue principal

Use **Điều chỉnh lãi suất** for an automatic loan with outstanding principal. Enter the voucher time in chronological order and the effective date separately. Each notice specifies both the annual base percentage and the additional annual percentage on overdue principal. Enter 5 for a total overdue rate of 15% when the base is 10%. An extra rate of zero disables the surcharge. These are explicit contract inputs. There is no index feed, automatic multiplier or holiday adjustment.

- A notice is effective at midnight Vietnam time until the next effective date. Multiple changes per period are supported. A change on the due day leaves the completed period unchanged. Duplicate dates are rejected. A director can reverse the latest entry with a reason. Notices cannot reprice a locked historical period.
- The ledger stores non-cash rate plans with an immutable rate record. A late notice revises estimates from the effective date. The journal keeps the recording date. Posted expenses and payments never change automatically.
- Base interest accrues once on the actual outstanding balance. Extra interest starts the day after principal falls due, stops before the payment date and applies to overdue principal only. Older arrears continue on subsequent due dates. Whole elapsed days are used, with no projection of future penalties. Base and surcharge each round once per period. The schedule groups surcharges by the interval in which they accrue. Interest payments offset the earliest interval first, surcharge before regular interest within each interval.
- After maturity the final row collects interest through the elapsed days. Existing v10 automatic loans keep their original terms until the first applicable notice. Manual schedules do not infer rates. No compound interest, interest-on-interest, grace periods or automatic postings are assumed.
