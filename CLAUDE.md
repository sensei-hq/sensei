# sensei — the public shell

## Structure

| Directory      | Language          | Purpose                                              |
|----------------|-------------------|------------------------------------------------------|
| `app/`         | SvelteKit + Tauri | Desktop app (UI + native shell; its own Cargo workspace in `app/src-tauri`) |
| `crates/`      | Rust              | One workspace of the shell's crates                  |
| ├ `senseid`    |                   | The daemon: HTTP API + entry point                   |
| ├ `cli`        |                   | The `sensei` CLI                                     |
| ├ `mcp`        |                   | The MCP server (a stdio proxy to the daemon)         |
| └ `bootstrap`  |                   | Installer / prerequisite checks                      |
| `packages/`    | TypeScript/Svelte | Shared with the dōjō: `state`, `ui`, `codemap`, `glyphs`, `sdlc-figures`, `testing` |
| `marketplace/` | JSON/Markdown     | The Claude Code plugin (mirrored to sensei-hq/marketplace) |
| `homebrew/`    | Ruby              | Formula + cask TEMPLATES (rendered by release.yml's `update-tap`) |

**The core** (`sensei-hq/sensei-core`, public, FSL-1.1-ALv2) — model, indexer, transcript, store,
engine, foundation, logger, dojo-protocol and the schema — is a git dependency pinned
at one tag in `Cargo.toml` (`tag = "core-v…"`). Dependencies run one way: the shell
names the core, never the reverse. A change the core needs is made there, released
as a new tag (`make release-core` in the core), then pinned here.

- `make fetch-core` puts the pinned core at `.core` (gitignored; `CORE_DIR=<checkout>`
  links a local one instead): its schema for
  `make test-template`, its scripts for `db-backup-essential`, its files for the
  frontends' specs (`packages/testing/core-dir.js`).
- Working on both at once: a `[patch]` in a parent directory's `.cargo/config.toml`
  points the core crates at a local checkout (README, "Working on the core").

## Common commands

```bash
make crates              # release build of senseid + sensei + sensei-mcp
make crates-debug        # debug build
make crates-all          # every crate, the Tauri sidecar's workspace included
make install             # service binaries into the brew prefix + the desktop .app
make install-service     # the service binaries only
make app-dev             # tauri dev with hot reload
make test-fast           # no database (the pre-commit hook)
make test-template       # the lane's test database, from the core's schema
make test                # everything
make bump v=patch        # on develop; then PR → main; then `make release` on main
```

## Version

`VERSION` is the single source. A release ships from `main` by version tag:
`make bump` on a clean develop, PR to `main`, then `make release` on `main` (tags and
pushes the tag; `release.yml` builds, publishes the release and renders the tap).
`scripts/release-guard.sh` refuses either step anywhere else. The marketplace mirror
is pushed by `make release`, so a plugin version never points at binaries that do
not exist yet.

## Rules

- Code navigation: prefer the sensei MCP tools (`search`, `get_callers`/`get_callees`,
  `get_patterns`, `get_rules`) over grep; fall back to ripgrep when one errors or is
  empty, and say so.
- TDD: a failing test first, then the change, in separate commits.
- Work on `develop`; release from `main`.
- This repository is public. No customer, employer or personal names, paths or data
  in code, fixtures, docs or commit messages; the pre-commit leak guard enforces the
  private denylist.

## Hard rules — never break without explicit user approval

**Don't repeat yourself (DRY). Reuse over duplication.**
Before writing any function, type, constant, or list: search the codebase for an existing implementation. If one exists in a shared crate or module, use it. Never duplicate logic that is already owned by a shared location. Three near-identical lines are a sign to refactor — not a reason to add a fourth.

**No intentional avoidance of shared code.**
If you think a shared crate, function, or pattern should not be used in a given place, stop and ask the user before writing code that works around it. Never document avoidance inline in source code comments (e.g. `// does not depend on X to avoid Y`, `// keep in sync with Z`). If the user approves an avoidance, record the decision in an issue or an ADR, not in a code comment.

**No silent workarounds for architectural decisions.**
Every deliberate deviation from the established architecture (e.g. not using `sensei-bootstrap` from a crate that depends on it, duplicating a type that already exists in a shared crate, maintaining a separate hardcoded list that the daemon should own) must be raised with the user and documented before implementation.

**Write modular, reusable, fully testable code.**
Extract shared logic into functions or crates. Prefer pure functions with clear inputs/outputs over side-effecting code. Design for testability: avoid hard-coding paths, environment globals, or network calls that cannot be injected or mocked. If a function cannot be unit-tested, ask whether it should be refactored before writing it.

**Never fabricate data on a failure path. Return an error, not a plausible default.**
When a fallible read/lookup/parse/RPC fails, the service MUST surface the failure — propagate the error (a 4xx/5xx, an `Err`, or an explicit error state the UI renders) — and MUST NOT substitute a fabricated, dummy, placeholder, or fixture value that a caller can't distinguish from a real result. Forbidden on a failure/miss path:
- Minting a synthetic identity (a fake workspace/folder/session id like `format!("p-{name}")`, a made-up uuid, a placeholder record) when a lookup misses. A miss is `None`/404, never an invented row.
- `.unwrap_or_default()` / `.unwrap_or(<value>)` / `.ok()` / `catch { return fixture }` on a fallible DB/network call in a **read handler or loader**, which turns a failure into an empty-or-zero "success" (200 with `[]`/`0`) — indistinguishable from a genuinely-empty result. The daemon idiom is `.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?`; frontends surface an error state.
- Persisting a plausible-but-wrong value (a defaulted family/model/timestamp) when the real one is absent, instead of skipping or erroring.
- Returning a fixture/mock from a shipped code path on error (esp. money-, identity-, or governance-facing screens).
Honest-empty (`None`, `[]`, `0`) is correct ONLY when the data genuinely is empty — never as a mask for a failure. `#[cfg(test)]`/fixtures used *inside tests* are fine; fixtures reachable in production are not. Fail closed on safety/identity. Any deliberate exception must be raised with the user and documented in an issue, never hidden in a fallback.
