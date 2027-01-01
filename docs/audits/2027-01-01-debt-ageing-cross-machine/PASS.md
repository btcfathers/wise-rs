# Cross-machine debt ageing: PASS after fix

All fixtures are invented. Raw process output remains ignored; this document
contains only reviewed commands, counts, outcomes and synthetic fixture facts.

## Topology and acceptance results

Three separate on-disk SQLite databases represent client A, client B and a
separate server. Each client pairs independently. The existing bounded HTTP
push and materialized, paged pull run over ephemeral loopback listeners.
A's local party IDs deliberately differ. No database is shared between these
roles. The test owns and removes its temporary databases after connections and
listeners close. No physical two-machine or Tailscale test was performed.

| Synthetic case | Customer | Supplier |
| --- | --- | --- |
| B creates and pushes debt; A pulls | A and server: 1,000,000 dong | A and server: 1,000,000 dong |
| Per-party buckets and aggregate | Both 1,000,000 dong | Both 1,000,000 dong |
| No completed pull | Incomplete, no numerical report | Incomplete, no numerical report |
| Cached empty data after B adds debt | Stale, total withheld | Stale, total withheld |
| Disconnected or failed pull | Previous snapshot retained, Vietnamese reason | Previous snapshot retained, Vietnamese reason |
| Client opening, replayed source ID | One 300,000-dong entry, pending reconciliation | One 300,000-dong entry, pending reconciliation |
| Client opening in system ageing | Excluded on creating client, A and server | Excluded on creating client, A and server |
| Server-owned opening after complete pull | Included: 300,000 dong | Included: 300,000 dong |

After B's debt is accepted, importing a local 300,000-dong opening on A leaves
the system total at 1,000,000, with one opening awaiting reconciliation. It
never becomes 1,300,000 through a pull or replay. The B-side opening case is
also covered separately. No opening upload, acknowledgement or reconciliation
approval is invented.

## Completeness and effective-time semantics

- The client opts into the additive ageing projection with `ageing_version=1`.
  Legacy pull requests keep their existing row schema. An older server can
  still supply stock, but cannot supply a completed ageing marker.
- A versioned manifest carries server snapshot ID and expected ageing row
  count. All pages must have the same snapshot ID and timestamp and contiguous
  offsets. The manifest must match that snapshot and the received ageing row
  count. Only the final successful page permits atomic cache replacement.
- Interrupted paging, changed page identity, changed timestamp, a skipped
  offset and a truncated final snapshot all reject the new projection and
  preserve the last complete projection. A server change after materialization
  does not leak into later pages. Restoring or pairing invalidates coverage.
- The snapshot is complete for accepted server data at materialization time;
  it does not establish that all other offline machines have uploaded work.
  Paired reports therefore always expose `stale` or `incomplete`, Vietnamese
  reasons and snapshot metadata. Positive figures are explicitly snapshot
  figures. Cached zero totals and zero rows are withheld by the report UI.
- Pending, failed and conflicted outbox work is disclosed and excluded from
  the authoritative projection. Missing coverage returns no numerical system
  report. A report failure clears any previous result in the UI.
- Local and server projections share the existing effective-time arithmetic:
  inclusive `as_of`, per-source positive nets and inclusive ageing buckets.
  Future payments cannot reduce earlier debt; later payment reversals and
  document cancellations retain earlier historical nets. A lost-ACK replay
  does not duplicate the source document. Reports perform no writes.
- Business codes identify parties across databases. A server-only party still
  appears in A's report without requiring a matching local numeric ID.
- Client opening imports, payments and original entries remain local and
  immutable. Every local opening on a paired client is explicitly awaiting
  reconciliation and excluded from system ageing. Existing Gate 4 source-ID
  idempotency remains unchanged. Server-owned opening facts are authoritative.

## Reviewed commands and outcomes

- `CARGO_TARGET_DIR=target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --workspace`: **PASS**, 273 tests, 0 failed: 198 unit tests, 23 historical-ageing tests, 15 cross-machine tests, 8 invoice tests, 18 opening-debt tests and 11 PIN tests. Binary and documentation suites contain no tests.
- `node --test ui/*.test.cjs`: **PASS**, 36 tests, 0 failed, including 6 new cross-machine report UI tests.
- `TZ=UTC node --test ui/*.test.cjs`: **PASS**, 36 tests, 0 failed.
- `TZ=America/Los_Angeles node --test ui/*.test.cjs`: **PASS**, 36 tests, 0 failed.
- `CARGO_TARGET_DIR=target CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 cargo build --package wise`: **PASS**, macOS debug desktop executable built; no local release build.
- `node --check ui/app.js`: **PASS**.
- `git diff --check`: **PASS**.
- `node scripts/check-public-evidence.cjs --self-test`: **PASS**.
- `node scripts/check-public-evidence.cjs` after staging: **PASS**.

Before the fix, the original six Rust cases and six UI cases all failed; see
`FAIL.md`. Additional regressions were added after that reproduction.

## Limits and delivery boundary

This verifies separate real SQLite files and local HTTP transport, not physical
machines, real network discovery or interactive desktop operation. The client
intentionally cannot certify real-time completeness while reading cached data.
No automatic opening reconciliation workflow is supplied. Legacy reversals
without dated evidence retain their explicit historical-ageing error behavior.

The branch workflow includes Linux and Windows tests, desktop builds and
installer bundles. Exact-head CI run results are checked after push and given
in the final handoff; local success alone does not establish CI success.

No real Excel or business data was used. Excel and release remain on HOLD.
No release was published and main is not merged by this task.
