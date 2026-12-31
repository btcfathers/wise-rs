# Gate 5b handoff

Scope: restore/cancellation consistency and public audit hygiene, based on
`308970c94848754a23ab456ccc139a075bb40d4f`. Real data and release remain HOLD.

The original restore merged a backup-only cancellation reversal but retained
`posted` on the same sale. A second cancellation then posted another reversal,
leaving -150,000 dong receivable in the regression. See `FAIL.md`.

The minimal production fix rejects a backup that would advance a shared
business document status. Older statuses may still lag retained cancellations
or transfer receipts, preserving non-rollback recovery. This covers the
existing status-bearing document tables through the same merge boundary.
The candidate is rejected before any installation or live-database write.

`PASS.md` records the completed local tests and macOS release build. The
regression compares every table on rejection and on repeated cancellation.
`DECISIONS.md` records the specification ambiguity and chosen resolution.

`LOG-CLEANUP.md` lists all 32 former raw captures and their filtered replacements:
27 contained personal identity/home-path content (10 Gate 5, 17 earlier), and
5 more were converted to eliminate tracked raw logs completely. Historical
reports link to the curated summaries. Existing Git history is unchanged.

The ignore rules keep process captures local. The staged-index guard rejects
raw capture files, legacy identity, personal home paths and common credential
patterns; audit summaries also reject absolute paths and numeric machine
addresses. It prints only relative filenames and violation categories. This
is a backstop to the manual review rule added to `AGENTS.md`, not a guarantee
that every possible sensitive string can be recognized automatically.

CI now runs on this recovery branch as well as the existing main/PR triggers.
Linux and Windows execute Rust tests, guard self-tests, the staged-content
guard, sync UI tests, desktop release builds and installer bundles. No release
publication step was added. The final handoff must identify the pushed commit,
CI run URL, exact matching head and both OS conclusions. Main is not merged.

Remote publication is currently BLOCKED by repository write permission; Linux
and Windows exact-head CI are NOT RUN. See `REMOTE.md` for filtered evidence.
