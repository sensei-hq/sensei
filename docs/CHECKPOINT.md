# Checkpoint (current)

**Slice:** sync-workspace-identity phase 1 (team-first workspaces,
clone-on-sync, daemon-owned tracked branches).
**State:** spec `6b7239b91`. Phase 1.1 done: core
`tag_orgs_for_persona` (v0.29.33, ac7ec907+2b077277) pinned in
sensei; `/api/auth/orgs` tags the persona's memberships;
senseid test green (tag → suggest_binding fires). Live rows still
`org_slugs: []` until the rebuilt daemon serves an orgs call.

**Done:**
- Roots cleaned to `~/Developer` + `~/Work` (674 folders moved).
- 1.1 org tagging end-to-end (core fn + handler wiring + test).

**Remaining (phase 1, in order):**
- 1.5 daemon-owned tracked-branch set per repo (seed default +
  develop from remote heads; dojo plan becomes acceptance echo).
- 1.6 detach root removal; 1.2 teams discovery (`read:org` scope
  check); 1.3 connect; 1.4 clone-on-sync; live StorySmith check.

**Next command:**
`cargo test -p sensei-engine --lib dojo_sync` (sensei-core/) —
baseline before tracked-branch store work.

**Open questions:** tracked-branch storage shape (column vs join
table); private-repo clone auth spike; dojo web repo (phase 2).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs on live data; SDLC
signals worker panic at `signals.rs:513`.
