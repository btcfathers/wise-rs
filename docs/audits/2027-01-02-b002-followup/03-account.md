# B002: sidebar account access

The specification has no conflicting account-placement requirement. This change
moves the existing account block only; authentication and action IDs are retained.
All displayed profile names in verification are invented.

## FAIL before correction

Native WebKit: 170 assertions, 61 failures across the 10 required size/zoom
combinations. The account was in the header, the sidebar footer group and its
white user/chevron icons were absent, and the machine note disappeared at the
narrowest size.

## PASS after correction

- The account appears in the sidebar footer, immediately above the small muted
  machine note. It is absent from the header. Long names stay compact and have
  a full-name title.
- Navigation scrolls independently when height is limited; account and note
  remain reachable without covering navigation or status warnings.
- The existing menu is placed to the right or upward within the viewport. Its
  contents may scroll rather than being clipped by the sidebar. The original
  profile/role actions and IDs remain unchanged.
- Focus can enter menu buttons; Escape closes the menu and returns focus to
  its summary. Opening, closing and navigating preserve the sale draft.

| Check | Result |
| --- | --- |
| Native WebKit account suite, 5 sizes at 100% and 150% zoom | PASS: 190 assertions, 0 failures. |
| Native WebKit form measurements | PASS: 8,631 assertions, 0 failures. |
| Existing WebKit layout suite | PASS: 231 cases, 0 failures. |
| Existing WebKit control suite | PASS: 1,442 assertions, 16 money and 12 date/time editors; local screenshot inspected. |
| `node --test ui/*.test.cjs` | PASS: 185 tests, 0 failures. |
| `cargo build --package wise` with dev debug and incremental disabled | PASS: macOS debug application. |
| `git diff --check` and staged public-evidence guard | PASS. |

Rust source is unchanged from the 325-test P0 checkpoint. Physical two-machine
operation, real data and packaging remain unverified and HOLD.
