# Checkpoint (current)

**Slice:** Batch 14: core #16 Leiden shipped on develop + sensei #25 audit. Next: release ride-along or Batch 15.
**Counts:** sensei 16 open, core 9 open (#16 auto-closes at release merge to main; builds-volume moved sensei#61 -> core#30, 2026-12-14).

**Done (pushed):**
- Core #16 Leiden (user decision 2026-12-13): spec 9692fd70, red tests 216c7d4c, impl 60ea00e2 (Closes #16), archive 7e463830, spec Purpose a7f2a08f — all on core develop, pushed. Deterministic in-house Leiden (local moving/refinement/aggregation, modularity) over weighted deduplicated adjacency; D4 invariants unchanged. graph_scan_end_to_end now asserts community membership stability instead of exact rank id (verified: membership {compute,helper,lib} intact, rank 3->4 after section split).
- Sensei #25 audit comment posted (issuecomment-7698763697): tap 0.29.13 current, marketplace 0.29.13 both sides, docs_match_code gate nonexistent in all three repos (premise dissolved post-split), website PR #42 OPEN/MERGEABLE/checks green — merge stays user's tap.
- Core doc tick 409cebe2 (resume cleanup). Gateway tick NOT committed: stale (predates #160 PR #191 merge), gateway lands via PRs, lane owns refresh — left unstaged as found.

**Remaining / next candidates:**
- Release ride-along: core patch (+ sensei companion) lands #16 on main; or Batch 15: core #18 Linux keychain decision, sensei #11 Linux window bug.
- Website PR #42 merge + deploy (user tap), then close sensei #25.
- Builds-volume feature moved to core#30 (was sensei#61); spec still in sensei openspec/changes/builds-volume.

**Next command:** user picks next core slice (release ride-along / #18 / #30); sensei parked core-first.

**Open (user taps):** website PR #42 merge; core hosted CI; fixed-name asset aliases (offered).

**Known broken:** nothing in code. Flakes under load: watcher timing test (documented), dojo_sync offer test (passes standalone, verified 2026-12-14). Builds volume 91% full (13Gi avail; gateway target 42G, live lane — reclaim-space, never plain cargo clean in repo). Corpus tests need SENSEI_FRONT_ENDS as an absolute path locally.
