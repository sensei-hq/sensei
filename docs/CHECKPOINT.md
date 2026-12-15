# Checkpoint (current)

**Slice:** PAUSED at user request after #30 setup step (CLI). Next topic: change login to subscription model (user-directed, not yet grounded).
**State:** both trees clean and pushed. Core #30 phases 1, 2, 3 + CLI setup shipped. Open: phases 4, 5, app wizard step, multi-user Q5.

**Done (pushed):**
- Core #30 phase 2: silent link+repair (e89781c1..b6bbc17e, CI 49571016640), seed gap fixed (builds_reclaim was inert in prod — no schedule row; both workers seeded+registered).
- #30 setup step CLI-first: spec f6f202e4, foundation red e6110456, green 01b0c81e (CI 49575566926), core v0.29.19 f2f1ac1d. Sensei 2a79f3821: pin v0.29.19 + doctor builds section (ready/missing live-verified; --fix = confirm + sudo diskutil on boot container + reverify; missing = warning pressure 0).
- Consent model (bfda6378, c8b64b3f): onboarding approves volume creation once; linking silent; opt-out = watch-root exclusions.
- Earlier: #18/#16/#20 closed; sensei v0.29.14 shipped; #30 slice 1 + phase 3 reclaim.

**Open (user taps):** website PR #42 merge (then close sensei #25); Docker Desktop restart (wedged proof container; core commits --no-verify + manual gates + CI proof; sensei hooks normal).

**Known broken:**
- Sensei develop CI red on 2 pre-existing graph tests (god_node_ids…, re_detect_discards…; proven identical pre-spawn) — Leiden drift hypothesis; needs decision slice.
- Gateway CHECKPOINT tick unstaged/stale (lane-owned).
- Never plain `cargo clean` in a repo (deletes Builds symlink).

**Exact next command:** ground subscription login — find current login/auth flow (`crates/cli/src/auth.rs`, foundation credentials/host_login, app auth) and ask what subscription model replaces it.
