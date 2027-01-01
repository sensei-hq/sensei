# Checkpoint (current)

**Slice:** v1-blocker batch shipped as sensei v0.31.3 + core-v0.29.57.
Windows/Linux legs are Pavan's; macOS path verified end to end.

**Done:**
- Core #45 closed (pgvector CI service + PGUSER env; access-rules
  green on develop). Core #64 closed (delete_scan_state FK nodes-first,
  PR #79). Core #35 closed (pool statement_timeout 300s, PR #80).
  Core #37 closed as already-fixed Dec 22 (chain pruning + once-warn).
- Sensei #134 closed (/health TTL + version cache; live ~1ms steady
  state). #135 closed (release keypair generated: secret
  SENSEI_TOGGLES_SIGNING_KEY + creds backup; signed manifest ships in
  tarball + brew keg bin; verified live post-upgrade). #137 closed as
  characterized (kern.ipc.somaxconn=128 accept-queue overflow;
  REUSEPORT rejected — would break single-instance AddrInUse guard).
- v0.31.3 released + installed (daemon via brew upgrade, app from CI
  artifact). Core pin 0.29.57.

**Remains:**
- Sensei #86 items 3+6 — maintainer decisions (scaffold move to
  scripts? naming aliases?) — recommendations commented on #86.
- 1.0 epics still open by design: sensei #85 mentor surface (+ core
  #46 facets), #22 metrics targets, #23 memory verbs, #21/#20 team,
  core #48/#49/#50/#52/#53 indexer/dojo, sensei #50-54 burndown.
- #11 Linux window bug (Pavan), #15 Windows/Linux bootstrap (Pavan).

**Next command:**
Decide 1.0.0 scope (which epics block the major bump), or pick the
next epic slice. `make bump v=major` when scope is called.

**Open questions:**
- Release keypair custody: GitHub secret + ~/Developer/sensei-hq/creds/
  toggles-release-key.hex — confirm backup location acceptable.
- Scaffold/naming calls on #86.

**Known broken:**
- impact-traceability observatory total races live drift indexing
  (pre-existing flake).
- myapp --flag form (before --) crashes clap (from #102 comment, not
  this slice).
