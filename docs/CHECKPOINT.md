# Checkpoint (current)

**Slice:** #132 shipped (v0.31.2) + toggle-gating follow-up merged
to develop (PR #138). Next slice: v1-readiness triage items.

**Done:**
- #132 fixed upstream (core#75 two-step graph version; core#76
  embedded toggle defaults) → core-v0.29.55/56 → sensei v0.31.2
  released, daemon+app installed. Live: schema 0.97s cold / 0.04s
  warm; toggles effective (4 modules false).
- PR #138: wizard skips gated reads (TDD, loaders.spec); inspect
  harness toggle-aware. Sweeps on rebuilt bundle: screen-shell
  46 routes 0 failures; console {} errors. Unit 3647 green.
- Triage filed: #134 health 0.5-1.1s, #135 ship signed toggle
  manifest, #137 daemon ECONNRESET ~1/200 concurrent; #25 closed;
  #86 status-commented (items 1,2,4,5 done); core #45 pgvector
  recipe; 1.0-readiness labels on sensei #11 + core #35/#37/#64.

**Remains (v1 blockers, see issues):**
- sensei #11 Linux workspace-window bug (labelled 1.0-readiness).
- core #64 delete_scan_state FK bug; #35 daemon DB-gone notice;
  #37 gateway unregistered-adapter chains; #45/#67 deploy-upgrade
  CI pgvector; #134 health latency; #137 connection resets.
- #86 item 3 (scaffold move decision) + item 6 naming sweep.
- Bump 0.31.3 when shipping #138's fix to releases (app currently
  on 0.31.2 in /Applications; debug bundle has the fix).

**Next command:**
Pick the smallest v1 blocker (core #45 pgvector CI image is
config-only) or `make bump v=patch` to ship #138 as v0.31.3.

**Open questions:**
- Toggle flip hides delivery/libraries/marketplace/metrics nav in
  prod (by v1 manifest design); local overrides can re-enable.
- impact-traceability observatory total races live drift indexing
  (pre-existing flake, matched 1619=1619 one run).

**Known broken:**
- sensei-core CI deploy-upgrade red (pgvector; core #45/#67).
- trackers busy-board test flakes in CI (passed 3/3 locally +
  rerun green; timing-sensitive).
