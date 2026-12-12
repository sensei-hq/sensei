# Tasks: ambiguous-library-conflict

Baselines (2026-12-12): sensei pin = core-v0.29.8; bare-500
resolver sites at libraries.rs:217/:232/:244/:259 and mcp.rs:270
(other bare-500 sites in libraries.rs out of scope). Zero-errors:
red commit, green commit; gates before PR. Handler tests are
DB-gated with silent early-return without a test DB — the red run
requires the test DB up (make test-template state), else it is
vacuous.
Requires core-v0.29.9 published first (companion `baseline-fixes`).

## 1. Red: pin + handler tests

- [ ] 1.1 Bump the nine `tag = "core-v0.29.8"` pins to
  `core-v0.29.9`; `cargo update` the lock. (MCP path settled by
  depth review: `get_lib_docs` → mcp.rs:270 direct store arm;
  skills/agents MCP tools → HTTP, no change.)
- [ ] 1.2 Handler tests in senseid (libraries module copies
  `make_state()`; seed via `PgStore::upsert_library` per core
  libraries_tests.rs:654–684 template — uuid-suffixed shared name,
  cargo+npm rows, DELETE cleanup): bare name → expect 409 +
  ecosystems in body; qualified → 200; unknown → today's
  empty/404-status. Plus MCP case: ambiguous name through
  `mcp_call_tool` → in-band error naming both ecosystems.
  Run senseid tests (test DB up) → red.

## 2. Green: typed mapping

- [ ] 2.1 libraries.rs: shared error mapping via house `err()` —
  `Ambiguous` → 409 + message, `Db` → 500 + message; handler return
  types to house shape. All name-resolving handlers covered.
- [ ] 2.2 MCP arm: handlers/mcp.rs `get_lib_docs` error → in-band
  `{"error": …}` (pattern :330/:279), Ambiguous message included,
  instead of bare 500. Run 1.2 (incl. MCP case) green +
  `cargo test -p senseid` green; clippy/fmt clean.

## 3. Gates, PR, release

- [ ] 3.1 `make test-fast` (sensei) green.
- [ ] 3.2 PR sensei develop → merge; `make bump v=patch` → PR →
  main → merge → `make release`; verify shipped bundle version;
  close sensei #44 (core #25 closes with core-v0.29.9).
