# Checkpoint (current)

**Slice:** sync-workspace-identity phase 1 (team-first workspaces,
clone-on-sync, daemon-owned tracked branches).
**State:** spec `f9117ef24`. 1.1/1.5/1.6/1.2 shipped. 1.3+1.4 in
code: core v0.29.36 (`0193956c` team_connect + `d70ef0a2` bump)
pinned in sensei; `POST /api/auth/connect-team` links matched
repos, clones missing under a chosen watch root, enqueues first
scans. Daemon rebuilt from develop and restarted live:
`tracked_branches` DDL applied, teams/connect routes serve
(backup binary `/tmp/senseid-0.21.1.bak`). StorySmith live
connect verified live after OAuth re-sign-in: StorySmith
workspace created, 12/12 matched, org_slugs tagged. Seeding
verified on the 13:58 dojo pass ({main}, {develop},
{main,develop} per remote).

**Done:** roots cleaned; 1.1 org tagging; 1.5 tracked branches;
1.6 detach; 1.2 teams reads; 1.3 connect; 1.4 clone-on-sync.

**Remaining:**
- 2.1 DONE (core v0.29.40; sensei endpoints + Settings ·
  Workspaces remove/add/merge controls, state tests green,
  app typecheck clean for touched files).
- 2.2 group-together disk reorganization next; 2.3 dojo-side
  suggestions (surface TBD).
- Deferred: live clone path unit-tested only (12/12 local).
- Phase 2 (separate approval): app workspace UI, group-together,
  dojo-side suggestions.

**Next command:**
`cargo build -p senseid` (sensei/) then restart the daemon
service and re-run the StorySmith connect live.

**Open questions:** dojo-side tracked-branch storage (dojo repo);
SSH keys present for private clones (live check will tell).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
