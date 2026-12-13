# Checkpoint (current)

**Slice:** Batch 13 shipped — sensei v0.29.13 + core-v0.29.15. Closed: core #27 (external → dbd#124), sensei #47.
Deferred queue: builds-volume feature, sensei #61 (after backlog clears).

**Done (both repos, pushed):**
- Core: #27 verified still present in dbd (diff = tables+enums only; plan blind; reapply masks), filed precisely as sensei-hq/dbd#124, #27 closed pointing there. core-v0.29.15 pushed (docs-only release).
- Sensei: #47 dispositioned — WebKit project not-applicable (Tauri-socket harness; WKWebView covered via tauri/cold modes); B4 copies premise dissolved (no local copies of the ported five exist anywhere; distinct repo-local agents retained, referenced by core docs). Pin core-v0.29.15. PR #63 merged; v0.29.13 published; bundle verified 0.29.13; targets relinked after release.
- Gates: workspace check clean; CI all green (app/lint/rust/test/windows ×2).

**Remaining:** burndown toward 0 open issues. Next candidates: core #16 (Leiden decision — needs structured ask or implementation batch), #18 (product decision), sensei #25 (sync audit; PR #42 merge is user's).

**Next command:** pick Batch 14 pair from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy (user's tap); core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Watch-outs: release Makefile cargo clean unlinks sensei targets (relink after release); watcher/dojo_sync tests flaky under load.
