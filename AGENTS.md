# AGENTS.md — WISE

Instructions for any coding agent (Codex or other) working in this repository.

## Read first

1. `docs/SPEC.md` — the product specification. It is the source of truth.
2. `docs/TASKS.md` — the ordered implementation plan (12 tasks).

Before writing code for a task, list anything in the spec that is unclear or
contradictory for that task, then implement only that one task, run its
checks, commit, and report. Do not start the next task in the same run.

## Hard rules

- **No real business data in this repo, ever.** No customer/supplier lists,
  no stock exports, no spreadsheets, no databases, no passwords, tokens,
  keys, or server addresses. `.gitignore` blocks the obvious file types;
  do not work around it. Test fixtures must be invented data.
- Money is integer Vietnamese đồng. Never use floating point for money or
  stock value. Quantities may be fractional only where a unit conversion
  requires it; use exact rational/decimal arithmetic there.
- Stock value is stored as a total value per product per warehouse, never
  only as a rounded unit cost (see SPEC §4).
- Every stock movement is an append-only ledger entry. Corrections are new
  entries, never edits to history.
- Offline-first is a core requirement, not a feature: selling, issuing stock
  and printing must work with no network on a client machine.
- Sync must be idempotent: re-sending the same document never duplicates it,
  and the final cost figures must not depend on the order in which offline
  documents arrive at the server.
- UI language is Vietnamese; code, comments and commit messages are English.
- Keep the architecture flat: reuse before writing new code, no wrapper
  layers without a concrete need, fix in scope.

## Stack

- Rust core + Tauri shell; builds for Windows, macOS, Linux.
- SQLite locally on every machine (server and clients). No external
  database server.
- Server and clients find each other over Tailscale; never require opening
  router ports.

## Checks before reporting a task done

- `cargo test` green, including the arithmetic tests for cost calculation.
- The app builds on the developer's OS; CI builds all three OSes.
- State plainly what was verified and what was not.
