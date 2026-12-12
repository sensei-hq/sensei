# Design: ambiguous-library-conflict

## Handler shape

Current (libraries.rs): `Result<Json<T>, StatusCode>` with
`.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)`. House pattern
(`handlers/mod.rs:56`): `err(status, msg) -> (StatusCode,
Json<Value>)` with body `{"error": "..."}`. Touched handlers switch
to `Result<Json<T>, (StatusCode, Json<Value>)>` and map:

```rust
.map_err(|e| match e {
    LibraryLookupError::Ambiguous { .. } => err(StatusCode::CONFLICT, e.to_string()),
    LibraryLookupError::Db(_) => err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
})
```

One shared mapping helper in libraries.rs (four call sites, one
shape) rather than four inline matches — the mod.rs comment records
why nine copies of `err()` were collapsed; don't regrow copies.

Handlers in scope (bare-500 resolver sites libraries.rs:217
`get_lib_docs`, :232 `list_library_skills`, :244 `get_library_skill`,
:259 `list_library_agents`). Genuine-miss paths keep today's
STATUS: empty vec for pages/skills/agents; `get_library_skill`'s
`Ok(None)` 404 keeps status 404 but gains the house error body
(`err(StatusCode::NOT_FOUND, …)` replaces `.ok_or(StatusCode::NOT_FOUND)`
— forced by the return-type switch; body is new, status is not).

## MCP surface (depth-review corrected)

Two paths exist. `crates/mcp` sends `get_lib_docs` to
`POST /api/mcp/call` (lib.rs:208); the senseid handler there calls
`state.pg.get_library_docs(...)` directly (handlers/mcp.rs:270) and
today maps failure to bare 500 (:272, message only in the warn log).
Fix in-band: on `LibraryLookupError` return the existing
`{"error": …}` JSON shape (`format!("{e}")` — Ambiguous names the
ecosystems; Db keeps today's text) following mcp.rs:330/:279, no
signature change to `mcp_call_tool`. The other MCP library tools
(skills/skill/agents) call `/api/libs/...` HTTP directly
(lib.rs:472) and main.rs:119 already surfaces the `{"error"}` body
on non-2xx — they inherit the 409s with no code change.

## Tests

Sensei handler tests: body assertion is NEW work (Batch 5's
observatory tests assert bare `StatusCode` only — observatory.rs:355
shape). `make_state()` is private per test module (duplicated at
sessions.rs:608) — libraries tests copy it. Tests are DB-gated with
silent early-return when no test DB is up (observatory.rs:1551
pattern), so the red run is only meaningful with the test DB up —
tasks say so. Seeding is confirmed writable:
`PgStore::upsert_library` (ON CONFLICT(ecosystem, name)) with the
exact template at core `libraries_tests.rs:654–684` (uuid-suffixed
shared name, cargo+npm rows, DELETE cleanup). Then:

1. `GET /api/libs/{name}/docs…` (actual route shapes per
   routes.rs) → 409, body error contains both ecosystems and the
   qualified suggestion.
2. Qualified `{ecosystem}:{name}` → 200.
3. Unknown name → today's behaviour (empty list / 404 per handler).

Red first against pin 0.29.8 (String errors — handler test won't
compile against the enum mapping; pin bump lands with the test in
the red commit so red = compile failure, recorded honestly).

## Sequencing

Core `baseline-fixes` releases first (core-v0.29.9); this change
pins it in the red commit. Sensei release rides the batch patch.
