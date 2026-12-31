# Item 13 decisions

Scope: invoice UI acceptance item 13 only, based on `fea7a0c`. The ordered
implementation plan has twelve tasks; this work does not add another plan task
or mark any official acceptance checkbox complete. Real data and release remain
on HOLD. No merge is authorized.

Unclear points resolved before implementation:

- An invoice number must come from the original transactional BH identity.
  Reprinting cannot allocate a number. Existing local outbox evidence can be
  read without migration writes; an old server record with no retained number
  explicitly refuses printing. A processed content hash cannot recover a number.
- The original sale and current receivable are different views. Original total,
  immediate payment and original debt are retained; later receipts net of
  reversals and current debt appear in a separate reconciliation section.
  Returns and corrections can also affect debt. Client figures are explicitly
  local/provisional, because the existing pull does not replicate per-invoice
  payment histories from every machine.
- A client searches its own invoices offline. The server searches all invoices
  it has accepted. Replicating every invoice to every client is outside this
  patch and is not implied by the shared stock/customer snapshot.
- Price is per base unit. A new immutable invoice snapshot keeps its base-unit
  label and original party/product/warehouse names with its printed identity.
  Normal creation, replacement and server acceptance save it in the posting
  transaction. Cancellation preserves it and renders a prominent cancelled mark.
- Printing uses the same cream/teal layout for A4 and A5, with an in-app preview,
  amount in words, signatures and locally configurable seller/footer fields.
  The app invokes the embedded browser print function; physical printer and
  native print-dialog acceptance remain separate manual checks.
- Ageing uses the chosen Vietnam-midnight date over current remaining nets,
  exactly as specified; it does not claim historical payment balances.
- Serial assignment remains a local after-sale operation. The existing command
  is exposed inside the sale screen with a BH-labelled selector; this does not
  claim atomic serial assignment at checkout or cross-machine serial sync.
