# Tasks: builds-volume (DEFERRED — take up after the open-issues backlog clears)

Baselines (2026-12-13): scripts live (`link-build-dir`,
`reclaim-space`), 13/13 workspaces linked, Builds volume 35G free
after adoption-day reclaim. Red for phase 1 = senseid reports no
build-volume status anywhere.

## 1. Read-only status (first implementation slice)

- [ ] 1.1 Discovery: volume folders by CACHEDIR.TAG + symlink
  targets; per-workspace linked/unlinked/tracked state with sizes.
- [ ] 1.2 Surface in doctor/health output; dry-run reclaim report.

## 2. Linking

- [ ] 2.1 Link-on-register (script semantics: move, set-aside,
  symlink, excludes); consent model per depth-review Q4.
- [ ] 2.2 Unlink detection (stray `cargo clean`) + repair.

## 3. Reclaim

- [ ] 3.1 Scheduled fail-open reclaim (cargo first), keep-days
  policy, reporting parity with the script.

## 4. Ecosystems + parallel work

- [ ] 4.1 Spike-gated opt-in per ecosystem (node_modules, bin/obj,
  JVM target, .venv) with kill-tests.
- [ ] 4.2 Worktree/transient build folders + lifecycle reclaim.

## Gates

- [ ] Per phase: senseid suites + shipped-artifact verification
  (the senseid binary itself reports/repairs correctly).
