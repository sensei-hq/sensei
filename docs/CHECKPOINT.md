# Checkpoint (current)

**Slice:** sync-workspace-identity phase 2.3 (dojo-side suggestions)
— COMPLETE and live-verified. Whole sync-workspace-identity spec
phases 1+2 done.
**State:** core v0.29.44 (`bdb4624e`): detection SQL `fd921705`,
proposals store `ff8bced0`, protocol `728eeaa5`, sync fetch
`98bfe15f`, FK index `0df41edc`, module mapping `7a2c4283`.
Sensei `58e306b67` pushed. Daemon rebuilt on v0.29.44 and live.

**Done:** 2.3 — `dojo.my_suggested_groups()` (owner + 90d
co-activity, placed repos excluded, principal-pinned); daemon
sync fetches `GET /v1/you/suggestions` into signature-deduped local
proposals (dismissed never resurrects); Sensei app suggestion
cards with accept (creates workspace, links local repos, reports
not_local) and dismiss; GitHub team suggestion is a deep link
only. Live-verified against seeded proposals; scratch cleaned.

**Remaining / open:**
- `/v1/you/suggestions` server handler belongs in the dojo repo
  (`dojo/src/lib/server/repositories.ts` sibling; checkout not on
  this machine — relay lane confirmed). Until it ships, daemon
  fetches fail loud in logs and proposals stay as seeded/held.
  Detection SQL deploys via dbd to dojo DBs with core releases.
- Deferred: real clone path live check (private repo + SSH keys);
  dojo-side tracked-branch storage question.

**Next command:**
None queued. Next slice by user direction (candidates: dojo-repo
handler once located; live private-clone check).

**Known-broken (pre-existing, not this slice):** forge_mirror
pull errors; `GET /api/index/doctor` hangs; SDLC signals panic
at `signals.rs:513`.
