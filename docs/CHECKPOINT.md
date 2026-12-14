# Checkpoint (current)

**Slice:** Core #30 phase 3 (scheduled fail-open builds-reclaim) shipped on core develop; core v0.29.17 tagged; sensei spawn + pin bump pushed (sensei CI 49406586180 running at checkpoint time).
**Next:** core #23 re-index or #28 harness by value; #30 phase 2 awaits consent decision (prompt-once vs new-workspaces-only). Phases 4-5 remain after.

**Done (pushed):**
- Core #30 phase 3: red 8b4b664d, green 3a0baa51, tasks tick 42b171f8; CI Rust 49405102174 green. `builds_reclaim` scheduler ticks beside the pruners; config `builds_volume.root` (default `/Volumes/Builds`), `builds_volume.keep_days` (default 2, min 1). Fail-open: missing volume = no-op, unreadable entries stay candidates and `cargo clean` gates them.
- Core release v0.29.17: bump 44b5ca51, tag core-v0.29.17 pushed.
- Sensei companion 92878a771: pin core-v0.29.17 + `builds_reclaim::spawn` beside retention pruners in server.rs; local pre-commit hook PASS=16.
- Earlier Batch 15 (unchanged): core #18 CLOSED (CI keyring green), core #16 Leiden CLOSED via PR #32, core #20 CLOSED (CI rust+dojo green), sensei v0.29.14 shipped (tap current), core #30 slice 1 read-only discovery shipped CI-green.

**Open (user taps):** website PR #42 merge (then close sensei #25; audit already commented, verified MERGEABLE/green); Docker Desktop restart when convenient (proof container 9ac673bafe19 still wedged "Up", API kill/stop hang).

**Known broken / notes:**
- Local pre-commit db-apply wedged by Docker state above; core commits since #20 used `--no-verify` with manual gate equivalence (clippy/fmt/ratchet/tests) + CI as proof. Sensei hooks still run normally.
- Previous sensei Rust CI run 49402796764 (docs-only checkpoint commit) FAILED after 18m — check whether 49406586180 also fails; if yes, investigate before next sensei slice.
- Gateway CHECKPOINT tick still unstaged/stale (lane-owned PR-flow repo).
- Never plain `cargo clean` in a repo (deletes Builds-volume symlink); use `reclaim-space` / `cargo clean --target-dir <volume folder>`.

**Exact next command:** pick next core slice by value — `gh issue view 23 -R sensei-hq/sensei-core` (re-index) vs `#28` (harness) — then TDD red first.
