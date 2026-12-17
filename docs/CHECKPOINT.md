# Checkpoint (current)

**Slice:** sync-workspace-identity phase 1 (team-first workspaces,
clone-on-sync, daemon-owned tracked branches).
**State:** spec `f9117ef24`. 1.1 (core v0.29.33), 1.5 (core
v0.29.34), 1.6 detach (core v0.29.35, sensei `ff2ff09ea`) shipped.
1.2 teams discovery in code: `GET /api/auth/teams` +
`/api/auth/team-repos/{org}/{team}` (paginated, stored-token,
loud errors), unit tests green. Live use blocked: neither persona
has a stored provider token (sessions predate capture) — needs an
OAuth re-sign-in, then daemon rebuild+restart (DDL applies then).

**Done:** roots cleaned; 1.1 org tagging; 1.5 tracked branches;
1.6 detach; 1.2 teams reads.

**Remaining (phase 1):**
- 1.3 connect: team → workspace create/match by normalized remote
  URL, record missing repos as clone candidates.
- 1.4 clone-on-sync: `git clone` under selected watch root
  `<root>/<workspace>/<repo>` (single: `<root>/<repo>`), register
  via existing folder path; private-auth spike first.
- Live verification on rebuilt daemon (StorySmith 12 repos).

**Next command:**
`cargo test -p senseid --bin senseid connect` (sensei/) — red
test for 1.3 lands there first.

**Open questions:** dojo-side tracked-branch storage (dojo repo);
clone credential form (SSH vs HTTPS+token); dojo web repo (phase 2).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
