# Checkpoint (current)

**Slice:** sync-workspace-identity phase 1 (team-first workspaces,
clone-on-sync, daemon-owned tracked branches).
**State:** spec `f9117ef24`. 1.1 shipped (core v0.29.33). 1.5
shipped in code: core v0.29.34 (`d1351bd9` DDL+store, `e9770d64`
seed+gate) — `repositories.tracked_branches` seeded default +
develop via ls-remote, push gate reads local set, dojo plan is
acceptance echo (`not_in_dojo_plan` skip). Sensei pin + app labels
in flight. Live DB column lands on next daemon boot deploy.

**Done:**
- Roots cleaned to `~/Developer` + `~/Work`.
- 1.1 org tagging; 1.5 tracked-branch store, seeding, gate, offer.

**Remaining (phase 1, in order):**
- 1.6 detach root removal (`?repositories=detach`).
- 1.2 teams discovery (`read:org` scope check); 1.3 connect;
  1.4 clone-on-sync; live StorySmith verification (daemon rebuild
  + restart applies DDL, seeds tracked sets, tags org slugs).

**Next command:**
`cargo test -p senseid --bin senseid delete_watch_root` (sensei/)
— baseline for 1.6.

**Open questions:** `read:org` on current grants; private-repo
clone auth spike; dojo web repo (phase 2); dojo-side storage of
offered tracked branches (dojo repo work, plan echo until then).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs on live data; SDLC
signals worker panic at `signals.rs:513`.
