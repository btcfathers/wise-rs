# Item 9 FAIL evidence (filtered)

Invented identities and in-memory fixtures only. Real data and release remain HOLD.

Before product changes:

| Command | Observed result |
| --- | --- |
| `cargo test --workspace --test item9` | FAIL: 1 passed, 5 failed |
| `node --test ui/auth.test.cjs` | FAIL: 0 passed, 4 failed |

The regressions show that migration supplies an immediately usable director;
first-run director operations are allowed; PIN storage is not Argon2id PHC;
the legacy PIN-less director remains usable; and successful legacy SHA-256
login does not upgrade storage. The restore-locked bootstrap denial already
passes. UI fixtures expose the missing authentication gate and confirmation form.

SPEC section 6.1 originally prescribed SHA-256 and the first director profile.
The explicit item 9 requirement supersedes that storage choice and automatic
identity. Implementation must require deliberate setup, retain old history,
and preserve restore session restrictions. No additional PIN length, recovery,
or failed-attempt lockout policy is introduced.

This is a manually reviewed summary. Raw process output is ignored locally.
