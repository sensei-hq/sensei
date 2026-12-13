# Checkpoint (current)

**Slice:** Batch 9 shipped — sensei v0.29.9 + core-v0.29.11. Closed: sensei #42; core #19.

**Done (sensei develop, pushed):**
- Sensei: All|Focus rail toggle restored (#42) — rokkit 1.16.1 zen-sumi restates the selected fill for selected+hover/focus, so the deletion workaround is removed. Red `24b720790`, green `c00524afb`, PR #58 merged, v0.29.9 published (8 assets, tap updated; bundle verified 0.29.9).
- Core: Zed threads stream from zstd into typed values; the 16MiB whole-blob reject is gone (256MiB bomb guard remains). core-v0.29.11 shipped same batch.
- Gates: transcript 118 passed, observatory specs 42 passed, `make test-fast` (both repos), app-check 0 errors, clippy/fmt clean.

**Remaining:** next burndown batch toward 0 open issues. Sensei #11 still needs a Linux production build (blocks umbrella #15). Epics sensei #19–#23, core #4 remain open.

**Next command:** pick the next batch from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Watch-out: `test-crates-fast` excludes the big suites in both repos — run full package suites at gates.
