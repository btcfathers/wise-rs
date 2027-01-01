# UI modules — before implementation

Scope: eight-module UI reconstruction from the supplied mockups and audit. Financial, authorization, sync and PIN semantics remain owned by the existing backend.

Specification clarifications applied for this task:
- The requested eight-module order takes precedence over the mockup's separate catalogue entry; catalogue forms belong to Kho.
- Payment forms may reference one existing local sale/purchase only. Opening-debt payments are outside this UI change.
- Reports display backend results for a selected Vietnam-time interval, with local/provisional scope disclosed. No client profit calculation.
- Expense listing has no existing command; no invented history. Backup buttons use existing commands and backend permission checks; no restore UI.

Reviewed checks against the unchanged application at base `e98277f`:

| Command | Tests | Pass | Fail |
| --- | ---: | ---: | ---: |
| `node --test ui/modules.test.cjs` | 5 | 0 | 5 |
| Existing six UI test files, executed with `node --test` | 46 | 46 | 0 |

The five intended failures establish missing ordered module navigation, exclusive screen switching, overview/topbar entry state, real labels on all catalogue controls, and a shared custom select chevron. Tests use an invented accountant profile and invented bridge responses. No application business data was read.

Raw command output remains ignored in `.local-logs/` and is not public evidence.
