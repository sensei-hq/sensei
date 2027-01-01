# Checkpoint (current)

**Slice:** #132 schema latency + toggle-defaults fix, consumed as
sensei v0.31.2 (release in flight).

**Done:**
- Root cause: `workspace_graph_version` probe 6.5s (linked-worktree
  view expansion) on every diagram request. Core#75 two-step rewrite
  → core-v0.29.55; core#76 embedded v1 toggle defaults (shipped
  installs never got the manifest file → all modules on in prod) →
  core-v0.29.56. Sensei pin bump PR #133 merged to develop.
- `make bump v=patch` → v0.31.2 on develop (`1fbf88296`).
- Triage toward v1: #86 status-commented (items 1,2,4,5 done; item 3
  scaffold decision remains), #25 closed (sync verified), #134
  filed (health 0.5-0.7s), #135 filed (ship signed toggle manifest),
  core #64/#35/#37 + sensei #11 labeled 1.0-readiness, core #45
  pgvector recipe commented.

**Remains:**
- PR develop→main, merge, `make release` (tag v0.31.2), install.
- Verify live: schema timing cold/warm (target ≪2s cold), toggles
  effective (4 modules now false), health recheck for #134.
- Close #132 with measurements; inspect sweeps spot-check.

**Next command:**
`gh pr create --base main --head develop` (title: release v0.31.2),
merge when green, then on main `make release`, then `make install`.

**Open questions:**
- #133 windows job was still running at merge (rust/lint/app/test
  green); watch for it before tagging.
- Toggle flip changes prod nav (metrics-impact etc. now off):
  expected per v1 manifest pin; local overrides can re-enable.

**Known broken:**
- sensei-core CI deploy-upgrade red (pgvector missing in service
  Postgres; core #45/#67) — pre-existing, unrelated.
- Main e2e suite has pre-existing stock failures (scratch-daemon
  500s) — not this slice.
