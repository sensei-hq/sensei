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
connect BLOCKED on OAuth re-sign-in: no stored provider tokens,
memberships `authenticating`, seeding 0/221 until a pass completes.

**Done:** roots cleaned; 1.1 org tagging; 1.5 tracked branches;
1.6 detach; 1.2 teams reads; 1.3 connect; 1.4 clone-on-sync.

**Remaining:**
- Live verification: build senseid, restart daemon (DDL boot
  deploy adds tracked_branches), re-sign-in OAuth, call teams +
  connect-team for StorySmith (expect 12 matched under
  sensei-hq), confirm suggest_binding + tracked seeding.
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
