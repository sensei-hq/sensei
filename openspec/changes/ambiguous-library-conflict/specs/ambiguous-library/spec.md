# ambiguous-library-conflict

Library HTTP reads by bare name, and what an ambiguous name answers.

## Ambiguous name → 409

**WHEN** a library read handler (`GET /api/libs/{name}/…docs/skills/
agents` family) resolves a bare name held by libraries in two or
more ecosystems, **THEN** the response is `409` with the house error
body naming the ecosystems and the qualified form
(`'{name}' is a library in … — name one, as {ecosystem}:{name}`) —
never a bare 500. **WHEN** the name is ecosystem-qualified or held
by one ecosystem, **THEN** the response is exactly as today.
**WHEN** the store lookup itself fails, **THEN** `500` with the
house error body. Genuine misses keep today's STATUS (empty result
or 404 per handler; the 404 gains the house error body).

## Resolver contract (core)

Resolution, qualification, and genuine-miss semantics are unchanged
(core openspec `baseline-fixes`, capability `library-lookup`):
`LibraryLookupError::Ambiguous` carries sorted ecosystems and the
unchanged message; `Db` carries today's failure text. The MCP
`get_lib_docs` tool (via `POST /api/mcp/call`) returns ambiguity
in-band as `{"error": …}` naming the ecosystems; the other MCP
library tools surface the HTTP 409 body unchanged.
