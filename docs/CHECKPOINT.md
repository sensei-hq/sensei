# Checkpoint (current)

**Slice:** sync-workspace-identity phase 2.2 (group-together disk
reorganization) — DONE in code, live check pending daemon rebuild.
**State:** core v0.29.41 (`d0f95767`): store member-folders +
set-folder-path (`8c2f0e80`), manual-vs-scan precedence fix
(`e1830512`, repairs #14 flip broken by 2.1). Sensei `465e913dd`:
`POST /api/workspaces/{id}/group-together` + Settings controls;
2.1 handlers moved to shared resolver (meta-test was red).
Both repos pushed; core `make ci` green, senseid 573 green,
app check 0 errors.

**Done:** 2.1 backend+UI; 2.2 backend+UI (move/clone under
`<root>/<workspace>/<repo>`, per-repo outcomes, junction untouched).

**Remaining:**
- Rebuild daemon binary (predates 2.1+2.2 endpoints), restart,
  live-check both endpoint sets on a scratch workspace.
- 2.3 dojo-side suggestions (surface TBD — dojo web repo unknown).
- Deferred: live clone path unit-tested only (12/12 local).

**Next command:**
`cargo build --release -p senseid` (sensei/), swap into the brew
Cellar path (codesign; backup `/tmp/senseid-0.21.1.bak`), restart
daemon, curl the new endpoints.

**Open questions:** dojo-side tracked-branch storage (dojo repo);
SSH keys present for private clones (live check will tell).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
