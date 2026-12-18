# Checkpoint (current)

**Slice:** sync-workspace-identity 2.2 group-together — shipped in
code and pushed; daemon reinstall + final live recheck IN FLIGHT.
**State:** core v0.29.42 (`f7947d54`): member-folders + set-folder-path
(`8c2f0e80`), manual-vs-scan precedence fix (`e1830512`, repairs #14
flip), nullable repo_key decode (`9b4fc7ff`). Sensei `12a39ee21`:
group-together endpoint + Settings controls, shared resolver,
null repo_key end-to-end. All pushed. Core `make ci` green;
senseid 573 green; app check 0 errors.

**Done:** 2.1 backend+UI; 2.2 backend+UI. Live (v0.29.41 daemon):
group-together moved scratch repo under ~/Developer layout +
missing_local, issue-refs [], unlink works. That check found the
null repo_key 500 (30 remote-less repos live) — fixed in v0.29.42.

**IN FLIGHT at checkpoint:** daemon rebuild+swap command running
(build release, backup to /tmp/senseid-live-v41.bak, brew services
stop, cp to Cellar 0.21.1 bin/senseid, codesign -f -s -, start).
Binary target/release/senseid in sensei/.

**Remaining:**
- Confirm daemon up on v0.29.42; rerun live: candidates on scratch
  ws (expect 200 with null-key rows), group-together again
  (expect already_grouped for A), add null-key member + clone
  attempt (expect honest cannot-clone error).
- Clean scratch livecheck: ws `_livecheck-group-499ae35f`
  (479bc0d9-543f-45ca-bc21-2c8d7471ad64), moved dir
  ~/Developer/livecheck-group-499ae35f/, repos/folder rows
  (ids in /tmp/livecheck.json; else match repo_key/name pattern).
- 2.3 dojo-side suggestions (surface TBD).

**Next command:**
`curl -s http://127.0.0.1:7744/api/workspaces/<ws>/candidate-repositories`
(scratch ws above) — 200 = new daemon live; then finish recheck.

**Open questions:** dojo-side tracked-branch storage (dojo repo);
SSH keys present for private clones (live check will tell).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
