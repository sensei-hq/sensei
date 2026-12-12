# Tasks: root-removal-progress

Baselines (2026-12-12): `root-removal.spec.svelte.ts` green today;
prune is one store transaction (`pruner.rs`); Libraries payload
already carries `pageCount/skillCount/agentCount`. Zero-errors:
red tests first (senseid handler test + app controller spec), then
green; gates before PR.

## 1. Red

- [ ] 1.1 senseid handler tests: workspace.rs has no make_state —
  use shared `api/test_support.rs:43 make_state()`; subscribe
  `state.event_tx.subscribe()` BEFORE calling (broadcast, no
  replay); seed via `pg.add_watch_root` + store
  `test_support::seed_repo_folder` (senseid dev-deps enable store
  test-support), unique `/_test/prune/{uuid}` paths, cleanup by
  deleting the root row. Assert started→finished(done, counts)
  frames for BOTH `prune_path` and `delete_watch_root(remove)`.
  Run → red (no frames).
- [ ] 1.2 App controller spec (`root-removal.spec.svelte.ts`):
  fake api + fake subscribe; emit pruning → `removing` true; emit
  pruned → false. Run app unit tests → red (no such state).
- [ ] 1.3 Libraries: NEW component spec (none exists) — stub
  `fetch` for the onMount refresh incl. `tryListWorkspaces`
  returning folders matching the seeded lib's `repos` (else
  wizard-state:991 filter purges the rows); assert held-totals text
  + no "will wrap". RootsSection.spec pattern. → red.

## 2. Green

- [ ] 2.1 handlers/workspace.rs: restructure prune sites to
  captured `Result<PruneReport, String>`; emit in
  `prune_and_exclude` (once, around whole prune; no frames on
  pre-prune refusals) and in `delete_watch_root` (done after row
  removal; failed covers either step), `.failed("prune-failed", &e)`.
  Not inside `set_root_exclusions`.
- [ ] 2.1b stream.rs: add `"watch_root"` to
  `allows_entity(StreamKind::Scan, …)` + assertion in allowlist
  test (stream.rs:595).
- [ ] 2.2 App: `RootRemoval` optional subscribe seam (returns
  unsubscribe; register in constructor + `dispose()`); `removing`
  state cleared on terminal event AND on response landing.
  RootsSection.svelte owns manager lifecycle (create on open,
  destroy on cancel/completion/unmount), mirroring
  `watchAssistantEvents` (new manager, StreamFrame typing,
  register-or-ready before POST). Existing spec green unchanged.
- [ ] 2.3 LibrariesSection: heading + held-totals chip;
  `DaemonLibEntry` gains skillCount/agentCount + both mappers copy
  them (loaders.ts mapLibraries, wizard-state refreshLibraries).
  Run 1.2/1.3 green.
- [ ] 2.4 Pin core-v0.29.10 (lock update; no API dependency).

## 3. Gates, PR, release

- [ ] 3.1 `make test-fast` (sensei) green incl. app unit tests.
- [ ] 3.2 PR sensei develop → merge; `make bump v=patch` → PR →
  main → merge → `make release`; verify bundle; close #45 + #46
  (core #26 closes with core-v0.29.10).
