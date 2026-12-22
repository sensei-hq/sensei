# Tasks: builds-volume (DEFERRED — take up after the open-issues backlog clears)

Baselines (2026-12-13): scripts live (`link-build-dir`,
`reclaim-space`), 13/13 workspaces linked, Builds volume 35G free
after adoption-day reclaim. Red for phase 1 = senseid reports no
build-volume status anywhere.

## 1. Read-only status (first implementation slice)

- [x] 1.1 Discovery: volume folders by CACHEDIR.TAG + symlink
  targets; per-workspace linked/unlinked/tracked state with sizes.
- [x] 1.2 Surface in doctor/health output; dry-run reclaim report.
  (`GET /api/builds` + `builds` section in workspace health, over
  `sensei_engine::builds_volume`.)

## 2. Linking

- [x] 2.1 Link-on-register (script semantics: move, set-aside,
  symlink, excludes); consent model per depth-review Q4.
  (Settled in implementation: link silently once the volume exists,
  never create it; per-root exclusions opt out —
  `tasks::builds_link`.)
- [x] 2.2 Unlink detection (stray `cargo clean`) + repair.
  (The link tick re-links unlinked workspaces and repairs dangling
  links; same task.)

## 3. Reclaim

- [x] 3.1 Scheduled fail-open reclaim (cargo first), keep-days
  policy, reporting parity with the script.
  (`tasks::builds_reclaim`, spawned beside the pruners.)

## 4. Ecosystems + parallel work

- [x] 4.1 Spike-gated opt-in per ecosystem (node_modules, bin/obj,
  JVM target, .venv) with kill-tests. (2026-12-16 spikes: bun
  node_modules PASS → opt-in `builds_volume.link_node_modules`,
  gated to bun lockfiles; pnpm FAIL (deletes target, dangling link)
  → never offered; Maven target PASS → opt-in
  `builds_volume.link_jvm_target`, gated to pom.xml; Gradle present
  but unspiked → not offered; dotnet toolchain absent → blocked;
  .venv excluded by design (shim paths bake the location).)
- [ ] 4.2 Worktree/transient build folders + lifecycle reclaim.
  (Per-worktree naming exists by full-path folders; reclaim covers
  tagged transient caches. Open: run-scoped transient folders with
  TTL — depth-review Q7.)

## Gates

- [ ] Per phase: senseid suites + shipped-artifact verification
  (the senseid binary itself reports/repairs correctly).
