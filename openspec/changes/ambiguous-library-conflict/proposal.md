# Proposal: ambiguous-library-conflict

## Why

Sensei #44 (baseline 2026-10-27): a bare library name held by two
ecosystems (`uuid` the crate and the npm package) is refused by the
core store resolver — correctly — but sensei's library HTTP handlers
map every store error to a bare `500` with no body
(`crates/senseid/src/api/handlers/libraries.rs`: `get_lib_docs`,
`list_library_skills`, `get_library_skill`, `list_library_agents`
all `.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)`). Ambiguity is
a client error with a remedy ("name one, as cargo:uuid"); a bare 500
reads as a server fault and carries no remedy.

The companion core change (`baseline-fixes` in sensei-core) types
the refusal: `LibraryLookupError::Ambiguous { name, ecosystems }`
(sorted, message text unchanged) from `library_id_for` and the five
read wrappers, released as core-v0.29.9. This change consumes it.

## What Changes

- Pin `sensei-core` to `core-v0.29.9` (nine `tag =` pins + lock).
- The name-resolving library handlers map store errors through the
  house `err()` helper (`handlers/mod.rs:56`):
  `Ambiguous` → **409** with the resolver's message (ecosystems
  named); `Db` → **500** with its message (today's bare 500 gains
  the house error body — behaviour-compatible for clients that only
  read the status). Handler return types change from
  `Result<Json<T>, StatusCode>` to the house
  `Result<Json<T>, (StatusCode, Json<Value>)>` shape via `err()`.
- MCP arm: `POST /api/mcp/call`'s `get_lib_docs`
  (`handlers/mcp.rs:270` calls the store directly) gets the same
  treatment in-band: ambiguity returns `{"error": "<resolver
  message>"}` JSON (the pattern that function already uses at
  mcp.rs:330 and :279) instead of today's bare 500. The other MCP
  library tools go direct to `/api/libs/...` HTTP and already
  surface the `{"error"}` body (crates/mcp main.rs:119) — no change.

## Non-goals

- No resolver semantics change (ambiguity rule, qualification,
  genuine-miss `Ok(None)` all unchanged — core spec
  `baseline-fixes/specs/library-lookup`).
- No new endpoints; no app changes (the app's API layer already
  surfaces daemon error bodies).

## Acceptance

- Handler tests: ambiguous bare name → 409 + message naming the
  ecosystems and the qualified form; unambiguous name → 200 as
  today; genuine miss → today's empty/404 behaviour unchanged.
- Grippable: no bare-`StatusCode` resolver-error mapping remains
  at libraries.rs:217/:232/:244/:259 or mcp.rs:270 (other bare-500
  sites in libraries.rs are out of scope).
