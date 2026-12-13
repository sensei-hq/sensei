# Checkpoint (current)

**Slice:** Batch 12 shipped — sensei v0.29.12 + core-v0.29.14. Closed: core #29, sensei #48.
Also filed: builds-volume feature, sensei #61 (deferred until backlog clears; spec in openspec/changes/builds-volume).

**Done (both repos, pushed):**
- Core: post-scan resolver for inferred-schema refs (#29) — unplaced refs recorded in `schema_pending_refs`, settled at the terminal barrier same-folder-only, never guessed. core-v0.29.14 pushed.
- Sensei: #583 Playwright kernel closed undescribable with audit inventory (#48). Pin core-v0.29.14. PR #62 merged; v0.29.12 published; bundle verified 0.29.12.
- Gates: store 622 green; clippy/fmt/test-fast clean; full make test green except two load flakes (watcher timing documented; dojo_sync passes standalone).
- Builds volume: all workspaces relinked after release cargo cleans (`link-build-dir`); use `reclaim-space`, never plain `cargo clean` in a repo.

**Remaining:** burndown continues toward 0 open issues (sensei #61 now queued deferred behind it). Next candidates: core #27 (dbd external), #16 (Leiden/Louvain decision), #18 (product decision), sensei #25/#47 audits.

**Next command:** pick Batch 13 pair from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Watch-out: `test-crates-fast` excludes the big suites in both repos — run full package suites at gates; the release Makefile's `cargo clean` unlinks sensei targets (relink after release).
