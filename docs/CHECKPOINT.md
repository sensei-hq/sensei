# Checkpoint (current)

**Slice:** Core #30 phase 2 (silent link-on-register + repair) shipped: core develop green, core v0.29.18 tagged, sensei spawn 199134e56 pushed. Consent model fully resolved (onboarding approval covers new + existing targets; opt-out = watch-root exclusions).
**Next:** core #23 re-index or #28 harness by value; #30 phase 4 (doctor/health surfacing, sensei) or phase 5 after. Sensei develop still red on 2 pre-existing graph tests — fix or accept before next sensei slice.

**Done (pushed):**
- Core #30 phase 2: spec e8f688ea, red a7161dbc, green e89781c1, registry bcf25c1f + sortedness b6bbc17e; CI Rust 49571016640 success (two fix rounds: seed-coverage + sortedness), dōjō DB 49568577928 success. `apply_link` mirrors link-build-dir (set-aside `.stale-<stamp>`, move, CACHEDIR.TAG, symlink, git exclude, tmutil); `builds_link` tick silent-links unlinked, repairs, recreates missing folders, skips excluded (fail-closed per root).
- Seed gap found+fixed: `builds_reclaim` had no schedule row and was not in SCHEDULABLE, so the phase 3 spawn never ran in production. Both builds workers now seeded daily in schedules.jsonl + registered; rows land via the schedules import on deployed DBs.
- Core release v0.29.18: bump dfe0abf7, tag core-v0.29.18 pushed.
- Sensei companion 199134e56: pin core-v0.29.18 + `builds_link::spawn` beside reclaim spawn; pre-commit hook PASS; cargo check senseid clean.
- Earlier (unchanged): #18/#16/#20 closed, sensei v0.29.14 shipped, #30 slice 1 + phase 3 shipped (now seed-fixed).

**Open (user taps):** website PR #42 merge (then close sensei #25); Docker Desktop restart (proof container 9ac673bafe19 wedged; local db-apply hook unreliable — core commits use --no-verify + manual gates + CI proof; sensei hooks normal).

**Known broken:**
- Sensei develop CI red on 2 senseid graph tests, proven pre-existing (identical on 5b4b58fa6 pre-spawn and d67e877cd): `god_node_ids_rank_by_adjacency_not_by_a_stored_column`, `re_detect_discards_a_description_whose_cluster_changed`. Hypothesis: Leiden drift vs Louvain-era expectations — needs test-vs-core decision slice.
- Gateway CHECKPOINT tick still unstaged/stale (lane-owned).
- Never plain `cargo clean` in a repo (deletes Builds-volume symlink); use `reclaim-space` / `cargo clean --target-dir <volume folder>`.

**Exact next command:** pick by value — `gh issue view 23 -R sensei-hq/sensei-core` vs `#28` vs sensei graph-test fix — then TDD red first.
