# Checkpoint (current)

**Slice:** Batch 10 shipped — sensei v0.29.10 + core-v0.29.12. Closed: sensei #49, core #22. Open: core #29 filed (#192 remainder).

**Done (sensei develop, pushed):**
- Sensei: Wave 8 epics dispositioned (#49) — all 21 numbers carry evidence-backed verdicts in `docs/backlog.md` (16 shipped, 3 tracked, 2 undescribable, none still-true). PR #59 merged; v0.29.10 published (8 assets; bundle verified 0.29.10).
- Core: Wave 6 cluster dispositioned (#22) in the burndown — #147/#148/#174 shipped, #229 superseded by S8 design, #272 undescribable, #192 still-true and filed precisely as core #29. core-v0.29.12 shipped same batch.
- Gates: `make test-fast` green in both repos (doc-links over edited docs).

**Remaining:** next burndown batch toward 0 open issues. Biggest open items: markdown adapter (core #17, needs routing design), rokkit-first screens sweep (sensei #41, needs scoping audit), epics. Sensei #11 still needs a Linux prod build.

**Next command:** pick the next batch from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Watch-out: `test-crates-fast` excludes the big suites in both repos — run full package suites at gates.
