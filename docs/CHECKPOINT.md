# Checkpoint (current)

**Slice:** Batch 13 shipped + post-batch cleanup. Next: Batch 14 toward 0 open issues.
**Counts:** sensei 17 open (incl. deferred #61 builds-volume), core 8 open. dbd#124 filed (external fix pending upstream).

**Done (pushed, both repos):**
- Batch 13: core-v0.29.15 (#27 closed → dbd#124: reconcile diff = tables+enums only, body drift invisible in plan/report); sensei v0.29.13, PR #63 merged, bundle verified 0.29.13 (#47 closed: WebKit not-applicable; B4 copies premise dissolved).
- Post-batch (user-directed): duplicated local agent set deleted in both repos (8 files each: adversarial, done-gate, kavach×2, rokkit×2, spec-doc, wrong-gate-hunter). Generic sensei plugin agents retained. Sensei a8e3285c1, core d0640c55.
- dbd pin verified latest: tag v0.27.10 pinned in sensei-core Cargo.toml:26 and sensei Cargo.toml:21; dbd HEAD 3 untagged commits (docs/security).
- Builds volume: all 13 workspaces linked to /Volumes/Builds (link-build-dir --check clean); reclaim via reclaim-space (never plain cargo clean in repo — NULLs symlink); relink after each sensei release (Makefile cargo clean unlinks). Convention saved to personal memory.

**Remaining / next batch candidates:**
- Core #16 Leiden/Louvain decision — needs structured user ask first, then implementation batch.
- Core #18 Linux keychain tests + headless decision (product call).
- Sensei #25 sync audit (gate green checkable; website PR #42 merge is user's tap).
- Residue (optional): core docs still name deleted local agents (agent-execution.md etc.) — cleanup pass if wanted.
- Deferred by decision: builds-volume feature (sensei #61, spec in openspec/changes/builds-volume) — after backlog clears.

**Next command:** pick Batch 14 pair; for core #16 ask the Leiden question before spec.

**Open (user taps):** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing. Flakes under load: watcher timing test (documented), dojo_sync offer test (passes standalone). test-crates-fast excludes big suites — run full suites at gates.
