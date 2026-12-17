# Checkpoint (current)

**Slice:** sync-workspace-identity phase 1 (team-first workspaces,
clone-on-sync, daemon-owned tracked branches).
**State:** spec `f9117ef24`. 1.1 (core v0.29.33), 1.5 (core
v0.29.34, sensei `eb7a95c6b`) shipped. 1.6 detach shipped in code:
core v0.29.35 (`0869c4ed` store + `97565c80` bump) pinned in
sensei with handler + routes test green. Live DB column
`tracked_branches` lands on next daemon boot deploy.

**Done:**
- Roots cleaned; 1.1 org tagging; 1.5 tracked branches end-to-end;
  1.6 `?repositories=detach` (folders → covering parent, row only).

**Remaining (phase 1):**
- 1.2 teams discovery (`read:org` scope check live first).
- 1.3 connect (team → workspace, match locals by remote URL).
- 1.4 clone-on-sync (git clone under selected watch root).
- Live verification: rebuild daemon, restart, apply DDL, seed
  tracked sets, tag org slugs, connect StorySmith team.

**Next command:**
`gh api user/orgs --jq length` with the persona token path —
verify `read:org` before writing teams reads (design Q1).

**Open questions:** private-repo clone auth spike; dojo-side
tracked-branch storage (dojo repo); dojo web repo (phase 2).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs on live data; SDLC
signals worker panic at `signals.rs:513`.
