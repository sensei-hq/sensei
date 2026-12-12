# Checkpoint (current)

**Slice:** Batch 8 shipped — sensei v0.29.8 + core-v0.29.10. Closed: sensei #45, #46; core #26.

**Done (sensei develop, pushed):**
- `84d6c0136` red pins + core-v0.29.10 pin; `20e043457` daemon prune-progress broadcasts (#45); `502d4be4b` app Removing indicator + held libraries summary (#45/#46); `501d61559` clippy fix in tests.
- PR #57 merged to main; `make release` shipped v0.29.8 (8 assets on sensei-releases, tap updated). Bundle verified: installed app + `sensei --version` = 0.29.8.
- Gates: senseid 555 passed, `make test-fast`, app-check 0 errors, clippy `-D warnings`, fmt clean.
- Core companion shipped earlier same batch: core-v0.29.10 (Svelte component symbol #26 + walker builtin-owner fix).

**Remaining:** next burndown batch toward 0 open issues. Sensei #11 still needs a Linux production build (blocks umbrella #15). Epics sensei #19–#23, core #4 remain open.

**Next command:** pick the next batch from `docs/backlog.md`; baseline first, then red tests.

**Open:** website PR #42 merge + deploy; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing known. Note: `test-crates-fast` excludes sensei-indexer/sensei-store in core and senseid in sensei — run the full package suites at gates; that gap hid one walker regression through Batch 7.
