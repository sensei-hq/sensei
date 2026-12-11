# Tasks: workspace-repo-unlink

Baselines recorded before implementation (2026-12-11): sensei
`cargo fmt --check -p senseid` clean; `cargo clippy -p senseid
--all-targets -- -D warnings` clean.

## 0. Pre-check (halt for a human on failure): the core primitive lands first

- [ ] 0.1 Confirm the core tag carrying `unlink_workspace_repository_for_folder`
  exists: latest core tag + 1 patch (0.29.7 today — `git ls-remote --tags
  origin "core-v0.29.7*"` in sensei-core is the existence gate; the tag is
  minted by `make release-core v=` in the companion change). Replace ALL
  NINE `tag = "core-v0.29.6"` lines in sensei `Cargo.toml` with the new
  tag (never a subset — one core revision per build); `cargo check -p
  senseid` regenerates `Cargo.lock` and is the symbol proof. Halt if the
  symbol does not resolve. Then, locally only: `make fetch-core &&
  make test-template` so the lane template carries the new schema before
  task 1.1 seeds against it (CI provisions from the pinned `.core`
  automatically).

## 1. Red: handler tests against the current props-write handler

- [ ] 1.1 Add `#[cfg(test)] mod tests` to
  `crates/senseid/src/api/handlers/observatory.rs` (sessions.rs
  `make_state()` copied verbatim; design.md seeding recipe + cleanup).
  Six tests, names pinned in design.md (all contain
  `remove_solution_repo`). Run
  `cargo test -p senseid remove_solution_repo` and confirm RED BY NAME:
  tests 1, 2, 3, 5, 6 and unknown-workspace halves of 4 FAILED (unknown-
  repo already 404s). A run matching zero tests or silently skipping on a
  missing DB does not count as red — the test DB must be reachable
  (task 0.1 template rebuild).

## 2. Green: rewrite the handler

- [ ] 2.1 Rewrite `remove_solution_repo` per design.md: resolve workspace
  from `{id}`, folder by name, `unlink_workspace_repository_for_folder`,
  404 when not removed, delete the props write. Run 1.1 green (all six).

## 3. Verify and release

- [ ] 3.1 Gates: `cargo fmt --check`, `cargo clippy -p senseid
  --all-targets -- -D warnings`, `cargo test -p senseid` (lib tests incl.
  observatory), `make check-no-fabrication`. Zero failures.
- [ ] 3.2 Branch `fix/workspace-repo-unlink` → PR to `develop` → human
  approval → merge. Then on `develop`: `make bump v=patch` (bump commits
  + pushes develop per sensei Makefile flow) → PR `develop` → `main` →
  human approval → merge → on `main`: `make release` → verify shipped
  artifact (`sensei --version`, doctor). Human approval before each
  merge and before the tag push.
- [ ] 3.3 After release verification, close sensei #36. Human approval
  before closing.
