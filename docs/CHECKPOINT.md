# Checkpoint (current)

**Slice:** sync-workspace-identity 2.2 (group-together) — COMPLETE,
live-verified on the rebuilt daemon (core v0.29.42 binary swapped
into brew Cellar, codesigned, service restarted).
**State:** core v0.29.42 (`f7947d54`); sensei `12a39ee21` + this
checkpoint. Pushed. Core `make ci` green; senseid 573 green;
app check 0 errors.

**Done:** 2.1 backend+UI; 2.2 backend+UI. Live recheck: move under
`~/Developer/<ws>/<repo>` + folder row follows; already_grouped on
rerun; missing_local and cannot-clone error for a null-key member;
candidates 200 listing 29 null-key repos (the fix for the 500 the
first live check found); issue-refs []; unlink works. Scratch
livecheck workspace/repos/dirs fully cleaned (0 remaining).

**Remaining:**
- 2.3 dojo-side suggestions (surface TBD — dojo web repo unknown).
- Deferred: live clone path unit-tested only (12/12 local; scratch
  clone error path live-verified, real clone not).

**Next command:**
Locate the dojo web repo for 2.3 (`ls ~/Developer ~/Work` for dojo),
then ground its workspace/team surface.

**Open questions:** dojo-side tracked-branch storage (dojo repo);
SSH keys present for private clones (live check will tell).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
