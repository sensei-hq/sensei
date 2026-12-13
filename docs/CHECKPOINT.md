# Checkpoint (current)

**Slice:** Batch 11 shipped — sensei v0.29.11 + core-v0.29.13. Closed: sensei #41, core #17.

**Done (both repos, pushed):**
- Core: markdown adapter flip (#17) — `lang/markdown.rs` is the production doc producer (Doc/Section/Rationale + Mentions, persist-time sole-definition/module settlement); router doc arm narrowed to rst|adoc|txt. core-v0.29.13 pushed; parity tests green through v2 (two assertions moved to v2 semantics: section line_start carries the heading line, removed headings demote to stubs).
- Sensei: dead-code closeout (#41) — sparkline.ts + TabBar.svelte deleted (steps 1–2 already evidenced: Switch/ChartCanvas/MetricSparkline are rokkit wrappers/hosts). Pin core-v0.29.13, zero fallout. PR #60 merged; v0.29.11 published; bundle verified 0.29.11 in /Applications.
- Gates: core clippy/fmt/test-fast clean; make test green except documented timing-flaky watcher test (passes standalone).

**Remaining:** next burndown batch toward 0 open issues. Biggest open items: core #29 (#192 remainder), community decision (core #16), Linux keychain/headless (core #18, product decision), epics. Sensei #11 still needs a Linux prod build.

**Next command:** pick the next batch from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Watch-out: `test-crates-fast` excludes the big suites in both repos — run full package suites at gates.
