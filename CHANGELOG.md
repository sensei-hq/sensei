# Changelog

All notable changes to this project are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and
this project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While the major version is `0`, a MINOR bump may carry a breaking change; those
are marked **BREAKING**.

> **Earlier releases.** This file starts at `0.10.0`. The 67 tags before it
> (`v0.1.0` … `v0.9.1`, from 2026-05-03) are not reconstructed here — writing
> entries for releases nobody summarised at the time would mean inventing them.
> Use `git log v0.9.0..v0.9.1` for any of them; `make bump` has tagged every
> release since the beginning, so the history is complete in git.

## [Unreleased]

## [0.29.14] — 2026-12-14

### Changed

- **Community detection is Leiden** (core `core-v0.29.16`, core #16).
  The engine now partitions code graphs with deterministic Leiden
  (local moving, refinement, aggregation) over weighted edges
  instead of label propagation, so dense cores no longer collapse
  into giant communities. Node ids, membership rules, and rank-id
  assignment are unchanged.

## [0.29.2] — 2026-12-10

### Fixed

- **Startup failures name their cause and the next step** (#7, #8, #9, #6). The database check
  logs in as the daemon's host role and fails with Postgres's own error, with an `ALTER ROLE`
  reset remedy on Windows; database remedies follow the failing step (authentication first, no
  host `createdb` on Windows); `sensei doctor` prints the daemon's degraded message instead of a
  bare 503; and the pre-commit hook refuses a staged lockfile that lost the core's sources.
- **The daemon no longer floods the dōjō's Supabase project.** One idle install wrote ~1,000 log
  lines an hour to the cloud dōjō, enough to exceed Supabase's free log allowance. Three causes,
  three fixes (core `core-v0.29.3`): a persona's dōjō session is reused until its last minute
  instead of refreshed before every call (each refresh was five log lines and a dead
  `auth.refresh_tokens` row); the sync registers your repositories only when the offer changed
  (a new clone, a joined or left team, or once a day) instead of every cycle; and rules and
  artifacts are pulled from the dōjō hourly instead of every 5 minutes. A repository that becomes
  mappable on the dōjō side now maps within a day.

## [0.29.0] — 2026-12-05

### Added

- **Memory & Knowledge completes its epic (#569): the failure → lesson loop closes.** Memory scopes grow
  `user`/`repository`/`organization` rungs (D56) with an overlay read that layers them; one verb, Share,
  replaces propose/promote/publish along the promotion path (D65 — the old MCP tools keep working with
  deprecation pointers); `skill` becomes a memory kind; impact verdicts linked to memories drive
  Reinforce on success and Retire on failure, suggesting retire on mixed (D74); new `report_memory_use`
  and `report_learning` tools feed session-end self-reports and flagged learnings in, and memories
  ignored five straight sessions earn a `retire_memory` recommendation. The `learnings` toggle from
  the epic is the `learnings-knowledge` module, already on for v1 — no flip needed.
- **The `karpathy-guidelines` rule pack, and design and review that apply it.** Andrej Karpathy's notes on agent
  coding (2026-01-26) name the failures: wrong assumptions made silently and run with, no pushback, drive-by edits,
  bloat, no checks. The pack holds nine rules for the gaps Ponytail and TDD discipline leave, in the library and
  opt-in. Two are adapted to this codebase: stop-and-ask yields to an agreed plan, and real failures are never
  replaced by a default.
  - `/sensei:design` writes an assumptions ledger (each marked verified, asked or defaulted), the interpretations
    considered, and the simpler alternative.
  - The plan-depth reviewer has a seventh check: a feature with unmarked assumptions fails.
  - A new `sensei-scope-discipline-reviewer` traces every hunk to the request (drive-by edits, orphans, dead code
    deleted unasked, speculative surface) and joins the `/sensei:review` swarm.
- **A code read says which checkout answered it, and what the index has not seen yet.** `search`, `context_pack`,
  `get_symbol`, `get_callers`, `get_callees` and `get_impact` each return an `index` block:
  - `scope`: the checkout asked for, the one served, and its branch. When they differ, `match` is false, with the
    reason and the fix.
  - `state`: `complete`, `indexing`, `stale` or `unindexed`.
  - `pending`: the files not indexed yet, from the task queue, the watcher, and files awaiting a parse.
  - `stale`: returned files changed on disk since indexing.

  Every row names its `checkout` and `branch`. An empty answer while files are pending sets `absent_is_unproven`.

  Before this, a worktree the daemon had not registered silently read the main checkout. A checkout still indexing
  (309 of 3,149 files parsed, live) answered "not found" for code it had not reached.
- **A read waits briefly for a file just saved.** When 50 or fewer files are pending, a read waits up to 1.5 s for
  them to be indexed. `wait_ms` sets the wait (up to 10 s; `0` turns it off), and `index.waited_ms` reports it.
- **The MCP server puts a `NOTE:` line on top** when a read is incomplete, stale, or served from another checkout.
  It sends the session's cwd, so the daemon finds the real checkout, even one it has not registered. An
  undiscovered checkout under a watch root gets a scan queued. `openspec/changes/add-code-read-provenance`.
- **An agent can say which checkout it is working in.** The MCP server's directory is fixed when the assistant starts
  it, so moving into a worktree or another repository used to change nothing.
  - Every code read takes optional `path` (a directory in the checkout) and `branch`. A `path` also picks that
    checkout's workspace, so one call can read `rokkit` while the session works on `sensei`.
  - `use_checkout(path?, branch?)` pins them for the session; with no arguments it clears the pin.
  - A `branch` is read through the checkout that has it checked out. When none or several do, the answer says so
    (`branch_not_checked_out`, `branch_ambiguous`) and lists the checkouts to pick from.
  - Every `fix`, and the NOTE line, names the remedy: pass `path`/`branch`/`workspace`, or call
    `use_checkout`/`use_workspace`. A session in a folder of several repositories (no checkout, no workspace) now
    says nothing was searched (`no_checkout`) instead of "unindexed".

### Changed

- **The source is open.** The app, daemon, CLI and MCP server live in
  [sensei-hq/sensei](https://github.com/sensei-hq/sensei) under MIT; the engine they build on lives in
  [sensei-hq/sensei-core](https://github.com/sensei-hq/sensei-core) under FSL-1.1-ALv2 (each version becomes
  Apache-2.0 after two years). Report problems on sensei's Issues. Binaries still download from
  sensei-releases, and `brew install sensei-hq/tap/sensei` is unchanged.
- **A `vX.Y.Z-<suffix>` tag publishes a pre-release.** It is flagged as a pre-release, never marked latest, and the
  Homebrew tap is rendered and checked but not pushed, so `brew` users stay on the last full release.

### Fixed

- **Member calls on imported types resolve to library edges (#588).** A new ladder rung mints `lib·` from the
  import's path when the member inventory proves no first-party type declares the member; sibling-crate members
  exact-match to first-party instead. The floor now hands both arms the production-faithful world, and the parser
  ratchet rises to 47% (measured 49.16%).
- **Files whose project never compiled now place what the parser proves (#588).** The compiler step stamped every
  call `engine_not_run` when no compile ran, so uncompiled files placed nothing even where the walk and ladder prove
  the target from the source alone — 97% of recent Rust misses. The walk's references now reach the ladder unstamped;
  a later compile still refines them. The placement floor gains a parser arm (same files, no compile) with a 5%
  ratchet, tightened to measured once this lands.
- **Each lane gets its own Rust test-template database.** `make test-template` and the suite defaulted to one
  shared `sensei_test`, so two lanes stamping alternately failed each other with behind-the-tree refusals. Both now
  default to a branch-derived `sensei_test_<lane>` (the same lane `run.sh` derives, via
  `scripts/lane-db-url.sh`); an explicit `TEST_DATABASE_URL` still wins everywhere, and stamp refusals name the
  template they checked. Checkouts on no branch keep the shared `sensei_test`.
- **The daily community refresh no longer floods the task queue.** It queued a `detect_communities` task for every
  indexed folder, subfolders included: 14,569 tasks live, though only checkouts own files and nodes. Index work
  queued behind them; one lane's manifests waited 52 minutes. It now queues checkouts only, and only those changed
  since their last detection (22 of 71 live). Changed means a file parsed since then or a community member deleted;
  the member count reads a new partial index on `nodes(folder_id, community_id)`. Ordering index work ahead of
  derived work is #584.
- **A Rust function you just wrote is searchable in seconds, not minutes.** A file in a compiled language was
  parsed only after a full recompile of its project, and at most two compiles run at once: live, a new file waited
  more than 8 minutes. An edit now indexes the file's symbols at once and labels its calls `placement_pending`; a
  placement pass re-parses it once the fresh compile lands, and the compiler places the calls. Nothing is guessed
  from syntax, so a compiled language's placed edges are still the compiler's. Scans still wait for the compile, so
  no file is parsed twice. `openspec/changes/add-two-phase-placement`.
- **Files being edited are indexed first (#584).** The task queue now runs work in three bands: files changing now
  (a watcher batch and every task it fans out to), then the rest of indexing, then everything else. Metrics moved
  from the top band to the last: they held all 16 workers for 2–3 minutes a task while index work waited behind
  derived work. A live edit to a file a bulk re-index already queued lifts that task instead of queuing a second.
  `/api/tasks/kinds` reports `indexing` in place of `highPriority`.
- **A restart re-queues only the tasks that restart interrupted.** The boot sweep for crash-orphaned tasks had no
  time bound, so every restart revived every orphan ever recorded: 7,019 rows live, back to September, 1,374 of
  them already retried to completion. An orphan is now re-queued once, by the boot that marked it.
- **A code read names a whole-checkout pending entry.** A queued folder-wide task on the checkout showed in
  `pending.files` as a bare `**`; it now reads "(the whole checkout: a folder-wide re-index is queued)".
- **Removing a folder's index takes minutes, not most of an hour (#545).** `call_sites.from_node_id` cascades from
  `nodes` but had no index, so each deleted node scanned all of `call_sites`: 47 minutes for one deleted worktree.
  It and six smaller cascading keys are now indexed, and a test fails on any cascading key left without one.
- **A git worktree reports its branch, and a branch switch inside it is noticed.** A linked worktree's `.git` is a
  file pointing into the main repository, so its branch was read from a path that does not exist (all 9 worktrees
  here showed none) and its HEAD writes were never seen. The scan now follows the gitlink, records which repository
  store each checkout shares (`folders.git_common_dir`), and the watcher reconciles a worktree when its HEAD moves.
  First step of `openspec/changes/add-worktree-overlay-index`.
- **A code search returns each symbol once, not once per worktree.** Every linked worktree shares its repository,
  so `search`, `get_callers`, `get_callees` and `get_impact` read the main checkout and every worktree (one function
  came back 9 times). A workspace now reads the main checkout; a session whose cwd is inside a worktree reads that
  worktree, and naming a worktree by path or folder name reads it.
- **An upgrade rescans once, not on every boot (#544).** The daemon recorded its version only after the whole task
  queue went idle, which a machine with file watchers never reaches. It now records it once every root's per-file
  gate is cleared and its rescan queued.

## [0.28.2] — 2026-11-27

### Fixed

- **Sensei installs for people outside the org (#538).** Release binaries, the DMG and the `.deb` were published
  only to the private `sensei` repo, so the website's download link, `brew install` and the cask all hit a 404.
  They now publish to the public `sensei-hq/sensei-releases`, and the tap is rendered only after an anonymous
  download of each asset succeeds. "Report an issue" links point there too.
- **A fresh install creates its database with no network.** The schema ships inside the binary and is written to
  `~/.sensei/schema/v{version}/` on first run, instead of being fetched from the private repo. `SENSEI_DDL_DIR`
  still overrides it.

- **The daemon answers requests while it boots.** Boot's database work (schema deploy, startup reconciles, the
  version rescan, scan resume) ran before the HTTP server started, so when one step waited on database locks every
  request, `/health` included, hung with it — for 40+ minutes on one machine. Boot now runs in the background.
- **A query from a daemon that has exited no longer keeps running.** Postgres only noticed a vanished client when
  it next wrote to it, so a long statement kept its locks after a restart. The daemon's connections now ask Postgres
  to check every 5 seconds (`client_connection_check_interval`) and abort statements whose client is gone.
- **The relay janitor only cleans repositories the relay worked in (#543).** Its hourly scratch scavenge and
  manifest cleans (`make clean-temp`, `pnpm store prune`, …) ran in every repository sensei had indexed. They now
  run only in checkouts of a repository a relay task names.

## [0.28.1] — 2026-11-27

### Fixed

- **The relay janitor no longer deletes worktrees it did not create.**
  0.28.0's janitor (#444 §10.2) ran `git worktree remove --force` on every
  linked worktree no live lane held, in every indexed repository, so a
  person's own worktrees were deleted with their uncommitted changes. It now
  removes only a worktree the relay recorded for a lane that has since
  unregistered (absolute paths only), and never forces: git refuses a tree
  with changes, so uncommitted work survives. **Upgrade from 0.28.0
  immediately**; until then, stop the daemon (`sensei stop`) if you keep
  worktrees outside the relay.

## [0.28.0] — 2026-11-26

### Added

- **Linux desktop app** (`.deb`, Ubuntu 22.04 or newer, x86_64). `release.yml`
  gains `build-app-linux`, built on `ubuntu-22.04` and attached to the GitHub
  release; README gains an *Install (Linux)* section.
- **Relay archive** (#393). Ended runs and closed crews move to
  `relay_archive` mirror tables (10 per sweep pass while backfilling) and are
  purged 30 days after `archived_at`, with archived/deleted events. History
  reads span live and archive through union views; auth, gates, close,
  unregister and reregister keep their documented answers on archived rows.
- **Dōjō repo diagrams** (#268). A repository route draws one tracked
  branch's files, nodes and edges (resolved at read time), with a branch
  picker, a lens switcher and a schema ER lens. A tracked-branch manager
  tracks and untracks branches behind an authority check and an in-page
  confirm; its errors render through `Notice`.
- **Relay health sentinel** (#444 §10.1). A scheduled task watches disk and
  swap: at ≤ 25 GB free or ≥ 60 % swap it warns and cleans up; below 15 GB or
  above 80 % swap relay claims are refused (`relay_host_disk_exhausted`).

### Changed

- **Relay builds share compiler caches** (#444 §10.3). Broker builds are
  serialized process-wide; a lane's build offload waits for the shared build
  to finish, records its properties and frees its slot.
- **Dead worktrees are reclaimed** (#444 §10.2) by the relay janitor, hourly
  and when a run ends.

### Fixed

- **Workspaces no longer merge unrelated same-named repos** (#541). The scan
  mints a distinct workspace when a same-named repo is not nested with the
  existing one (explicit README `workspace:` grouping is unchanged);
  `get_rules` resolves by the caller's folder instead of the workspace name;
  resolving rules by a workspace name spanning repositories is a 409 with
  candidates; and the index audit heals already-merged workspaces (one per
  repository), reported by `sensei index doctor`.

- **First-run setup installs pgvector.** The desktop app's health check
  started PostgreSQL 17 but never installed pgvector, so `CREATE EXTENSION
  vector` failed on a fresh machine. The postgres step now runs `brew install
  pgvector` once postgres is up, and the database step's remedy names it
  (instead of `createdb`) when the extension is missing.

### Removed

- **CodeQL workflow.** The repository is private without GitHub Advanced
  Security, so every run failed at the upload step. Restore
  `.github/workflows/codeql.yml` from git history if code scanning returns.

## [0.27.1] — 2026-11-23

### Fixed

- **Ticket URLs link sessions** (#504). A session that names its ticket by
  URL (GitLab `/-/work_items/N` or `/-/issues/N`, GitHub `/issues/N`) now
  links to the task whose scope is that `host/path` and whose iid is that
  number, so the ticket shows its time and tokens. Previously only `path#n`
  and a bare `#n` matched.
- **`codesign-local` skips signing off macOS.** On Linux, `make install-debug`
  died on a missing `codesign` after copying the binaries, leaving the daemon
  down; the script now reports the skip and exits 0.

### Security

- **`cookie` 0.18.2 → 0.18.3** in the desktop app (RUSTSEC-2026-0594,
  private cookie nonces can repeat in processes that fork). Reached through
  Tauri; lockfile-only update.

## [0.27.0] — 2026-11-23

### Added

- **Relay launch templates** (#513). Each catalogue tool carries a seeded
  `launch_template`; `GET /relay/catalogue` takes `workspace_id` + `crew_id`
  and resolves `{repo}` to the crew's checkout, else the workspace's first
  repo. AddMember renders the resolved launch as its own copyable block
  under the paste line.
- **Hook sessions report their host** (#512). A shared env-to-host table in
  `sensei-bootstrap`; the plugin forwards `TERM_PROGRAM` and cursor-trace
  presence, and the daemon fills a missing `sessions.host` through the
  catalogue gate without ever clearing a transcript-derived host.
- **Indexer phase timing.** Per-file parse/resolve/write splits persist to
  the new `task_executions.phases_ms` column, so a slow file says where its
  seconds went.

### Changed

- **Indexer compile governor.** At most two concurrent compiler subprocess
  spawns; callers for the same (engine, root) share one in-flight compile
  instead of piling up.
- **Ops center list caps.** Alerts, failures, pipelines and sync render at
  most 200 rows with an honest overflow count, so large scan storms no
  longer choke the webview.
- **Ops alert clears redeliver.** Uncleared drops stay pending and retry on
  every refresh until one lands; each write has its own timeout, a
  recurrence cancels the stale pending write, and late responses from
  superseded attempts are dropped.

### Fixed

- **Stale folders stop failing.** A vanished directory deletes its tree and
  skips cleanly instead of failing and alerting; community detection and
  git-history scans share the same live-folder gate.

## [0.26.0] — 2026-11-22

### Added

- **Operations center.** One live surface for everything the daemon runs in
  the background: the scan/index queue with waits and backoff, transcript
  and metric pipeline waves with progress, schedules with next runs and
  logs, sync state with per-persona activity, and a failures feed (failed
  tasks with an attempt drill-down and retry, watchdog abandonments, index
  errors), plus unified alerting with acks. New endpoints cover queue,
  failed/abandoned feeds, schedules, sync state, task detail, task retry,
  and wave history, all on one uniform SSE envelope with per-domain state
  singletons.
- **Crash recovery.** Operations persist so a crash recovers instead of
  restarting blind: alert dispositions in `activity.alert_acks` (acks
  survive restarts, recurrences escalate), wave runs in
  `activity.wave_runs` (terminals close `done`, boot closes leftovers
  `abandoned`), retry lineage across sessions, and a bounded boot orphan
  re-queue sweep. Proven by a kill-restart matrix: index resume without
  redo, wave abandon and re-drive, orphan lineage, ack survival, and boot
  backfills.
- **Global scan-progress footer** with mini, band, and full variants riding
  one shared scan state (#496).
- **Root consolidation**: adding a parent root absorbs the inner roots it
  covers instead of refusing.

### Fixed

- Security lane (#518): three zizmor findings closed and five advisories
  patched (tokio, rustix, aws-smithy-json CVE-2026-18140, block-buffer,
  async-executor).

### Changed

- History and failure lists render keyed by row id — session-restarting
  ids can no longer throw `each_key_duplicate` and blank the center.

## [0.25.0] — 2026-11-20

### Added

- **Structured response forms on relay decisions (#389).** A lane asks the person
  with a `response` schema and reads typed values back; the Relay screen draws
  one control per property live with no refresh — selects, numbers, yes/no,
  a pick-several MultiSelect, long text — checked inline as the daemon checks
  them. The task view answers task-bound forms the same way.
- **Assistant catalogue and AddMember picker (#455).** A seeded catalogue tells
  assistants (harnesses that run a model) from editors (hosts); sessions carry
  their host, the transcript adapters attribute through it, and register detects
  the host itself — a detected catalogue editor wins over the self-report.
- **Native Windows support, first slices (#505).** Windows CI, compile and
  runtime fixes, and the no-DB suites running on Windows; consumer install and
  daemon lifecycle continue in follow-up slices.
- A crew whose lanes hold dead leases can close: close releases each dead lane
  instead of refusing (#398).

### Changed

- The relay gate fails closed: an unclear reply to a high-risk step is denied,
  and gate outcomes are recorded in the run's activity (#312, slice 1).
- Relay task view and Now read through shared `@sensei/state` sources with a
  realtime channel adapter; the dōjō hosts the package too (#414).
- `@rokkit/*` 1.16.1: the decision card draws MultiSelect directly and shows
  chooser placeholders — the nested-control, disabled-fade and placeholder
  workarounds are gone (upstream #206–#209; #205 still open).
- Qlty coverage uploads paused while analysis minutes are exhausted; DeepSource
  reports continue.

### Fixed

- The Ollama router waits 600 s for a 27B cold load instead of timing out at
  120 s (#447 follow-up).

### Database

- New: `sensei.assistant_catalogue` and `sensei.assistant_installs` (staging
  table, import procedure, seed, `assistant_catalogue_words` view), the
  `sensei.tool_kind` enum, `activity.sessions.host`; the relay Now view carries
  each asked decision's `response`.
- Retired: `sensei.assistants` — nothing ever read or wrote it, and an apply
  hook drops it while empty (a row in it refuses the deploy rather than
  deleting data).
- Seed: Ollama `timeout_ms` 120000 → 600000.

## [0.24.0] — 2026-11-17

### Added

- **Corrections by intent, not key phrases (#447).** A local model (qwen3.8 on the
  new `intent` chain — Ollama only, no cloud leg) labels each of your turns that
  answers an agent reply as correction, principle or neither, in two stages. Session
  corrections, first-try-right, outcomes, the per-turn flag, the drill-down's
  correction quote, correction-prone patterns and recurring corrections all read the
  label. Measured on 490 labelled real turns: precision 0.84, recall 0.77 — the
  phrase list found ~5% of corrections. Recall tuning continues in #485.
- **The daily intent pass** (`classify_turn_intent`) labels new turns and, on its
  first run, backfills history in chained batches (several hours of local model time,
  once). A turn the model cannot answer is labelled by the phrase list with source
  `phrase` and relabelled later; labels carry their source so metrics can tell them
  apart.
- **Lanes show their host editor** — "in Cursor" — kept on `relay.lanes.host` (#396).
- **Now's lanes by run or by agent**, the choice kept per viewer (#422).

### Changed

- The relay task view listens through its state's source, like Now (#414); ticket
  links open in the system browser (#381).
- `record_outcome` refuses outcomes it cannot read and says why, instead of
  recording none (#481).
- The old gemma refinement of phrase matches (`classify` chain) is removed — it could
  only drop a phrase match, never find a correction the phrases missed.

### Fixed

- RUSTSEC-2026-0459: rusqlite 0.43 and dbd v0.27.10 without its sqlite feature; the
  audit exception is gone (#446).

### Database

- `activity.transcript_turns` gains `intent`, `intent_source`, `intent_at` (enums
  `sensei.turn_intent`, `sensei.turn_intent_source`); `sensei.task_execution_kind`
  gains `classify_turn_intent` (with an apply hook for existing databases);
  `relay.lanes.host`. All additive.

## [0.23.0] — 2026-11-16

### Added

- **Relay runs end to end.** Runs draft without a crew, start on a live crew and
  cancel at any time; the Crew view starts or cancels a draft, and **Past runs**
  open read-only in both windows (`GET /relay/runs`, `/relay/runs/{id}`) (#419, #424).
  The whole journey — Queue → draft → crew → Start → planner ask/answer → plan
  review → claims and steps → reviews → gate merge → Past runs — is covered by an
  end-to-end test (#426).
- **Codenames.** Registering a lane mints a colour-star codename; the task view
  names lanes by it, and *Handed off* says by whom and to whom (#419, #425).
- **Nudges.** Every wait offers *Nudge {party}*, and Sensei's last nudge shows
  beside a long wait (#419).
- **Queue management.** Queue items close, reorder and retitle; a ticket joins the
  backlog from its tracker; the person can close a crew, releasing its lanes (#419).
- **Tracker comment write-back.** GitLab and GitHub write back the usage comment,
  and the app shows it. Sensei never comments on a ticket in a public or internal
  repository; a rate-limit 403 on a write is retried (#436–#441).
- **Phone layout.** Below `md` the Rail is a drawer and the shell's info band starts
  closed (#420).
- **`/preview`** replaces `/gallery`: a page per component with fixture tabs and
  theme · marks · width toggles (#429).

### Fixed

- A stream row that lands while a read is in flight is no longer lost — the roster
  stops blinking while a crew joins (#426, #450).
- Every API helper reports the daemon's reason for a refusal, not just its code (#451).
- Now and Needs you list open crews only; a closed crew's questions leave Needs you (#426).
- `make bump` runs on Linux (GNU sed) as well as macOS.

## [0.22.1] — 2026-11-15

### Fixed

- **Release: the macOS daemon binaries are notarized.** `ci-notarize.sh` handed
  `ditto -c -k` three binaries; it archives one source, so v0.22.0's macOS daemon
  builds failed and no v0.22.0 GitHub release or tap update was published. The
  binaries now go up as one folder. 0.22.1 carries everything listed under 0.22.0.
- The marketplace mirror keeps its MIT `LICENSE` (it now lives in `marketplace/`).

## [0.22.0] — 2026-11-15

### Added

- **Raw transcript backup.** Every ingested transcript's bytes are kept gzipped
  in `activity.transcript_raw` (sha-keyed, so re-reads never rewrite the blob),
  and pruned 90 days past their last sighting (`activity.transcript_raw_retention_days`)
  on the daily activity prune pass — rotated files stay recoverable for the window.
- **`/sensei:register`** joins a session to the active crew in one command (#415).
- **SDD framework per ticket.** Each ticket records the spec-driven framework it was
  built with (#390, #391, #392).
- **Transcript export of a missing file** is lossy rather than an error: what was
  ingested is exported and the missing source is said (#435).
- **Relay autonomous queue.** A crew runs on a queue instead of hand-offs: lanes claim
  ready tasks and floating reviews first-come-first-served (`POST /api/relay/tasks/claim_next`,
  `/{id}/claim`, `/{id}/claim_review`, `/{id}/release`, `/{id}/checkpoint`, `GET /api/relay/queue`;
  MCP `relay_claim_next` … `relay_get_queue`), a report floats for any non-author lane, a
  claim-early task's report is gated until its dependencies are done
  (409 `relay_upstream_deps_unmet`). The person creates a **sprint run** from the Relay
  screen (`POST /relay/runs`): Task 0 plans it, a peer approves, the plan unpacks into
  ready tasks, and the band shows the run's counts; "Needs a reviewer" lists floating
  reviews and each lane shows the review it holds. A **deterministic merge gate** merges
  what a peer approved (`git merge-tree` probe, verify in a throwaway worktree, `--no-ff`),
  or sends it back with a `merge_conflict` / `build_failure` finding. `register` needs
  only a family (role defaults to contributor, the one active crew is joined, a
  `suggested_name` becomes the lane title); guidance v2 spells the loop out.
- **Sweeper duties:** limit pauses end at `resumes_at` (never on a beat; `limit_resume`
  ends one early), abandoned review claims are released after 60 s, dead lanes' wait
  holds are evicted, a review floating 15 min nudges everyone, and a run completes itself.

### Changed

- **BREAKING** (relay schema): `relay.tasks.reviewer_lane_id` is gone (`review_claimed_by`
  + `review_claimed_at`), `ready` is the pool default, `assigned_at` is nullable, and
  three tables arrive (`relay.runs`, `relay.run_items`, `relay.lane_waiters`). `sensei
  upgrade` converges it; planned-but-unassigned tasks become `ready`. The reviewer
  re-pick and `assign`'s `reviewer_lane` are gone. Reading an envelope never starts a
  task; the holder's first write does. `tasks/wait` and `tasks` refuse unknown query
  keys and take `timeout_seconds`.
- **Embedding calls are capped per scan run** and the rest continue in the
  background, so a large scan no longer stalls on the model (#359).

### Fixed

- **Rust projects without a committed `Cargo.lock` indexed nothing on Rust 1.100.**
  rust-analyzer 1.100 writes a lockfile into such a project; it read as an edit, so
  every compile was stale on arrival. A file the compile writes itself is now part of
  what it compiled; an edit made during the compile still counts.
- **The relay merge gate's cleanup** removes a verify worktree left locked by a
  `git worktree add` the budget killed.
- **The schema diagram canvas** is sized to its content (#432).

### Security

- `quinn-udp` 0.5.16 (RUSTSEC-2026-0538). RUSTSEC-2026-0459 (bundled SQLite in
  `libsqlite3-sys` 0.30.1) is a recorded exception until the sqlx 0.9 move (#446).

## [0.21.1] — 2026-10-27

### Added

- **The Code map** (M17), the workspace window's first diagram: modules → files →
  symbols, with lenses Structure, Wheel, Cycles, Matrix, Zones, Hidden coupling
  (modules that change together with no edge) and Complexity (function complexity
  from local qlty). Shared with the dōjō as `@sensei/codemap`. World and Atlas are
  retired.
- **The Playground runs any MCP tool through its own server**, as an assistant
  would, in the workspace you pick ("Runs in" — only workspaces under a watched
  root). Register and remove an MCP server by hand (#343).
- **Libraries show what a library provides** — its packages, docs, skills and
  agents (#341).
- **Settings is its own window**: Preferences… (⌘,), with its own sidebar.
- **Make default**: choose which identity is the default, over the git-email rule.
- **Settings · Dōjō by identity**: each identity's credential, then what it agreed
  with its dōjō, by day and repository; every sync record names its identity.
- **The glyph choice (kanji or icons) syncs** between the app and the dōjō (#133).
- **`get_duplicates` reads what qlty's scan found** at each repository's HEAD,
  instead of a similarity search per call (over 200s on a large workspace).
- **A baseline of the app** (`docs/baseline/2026-10-27-app.md`): every screen
  crawled, and every read-only sensei tool run and checked against an answer
  worked out without it (31 of 32 right).

### Fixed

- The Playground ran tools in the daemon's own folder, so a tool that takes no
  workspace answered about the wrong place.
- `get_patterns` was always empty; workspace conventions counted no files;
  `match_pattern` answered 500; pattern reads for an unknown workspace answered an
  empty success; `recommend_playbook` and `get_pending_nudges` hid their refusals;
  `get_communities` returned half a megabyte.
- A library name two ecosystems share (`uuid`) broke its docs, skills and agents;
  every `design.yaml`'s extensions failed to file (830 failures a day).
- An expired credential asks for a sign-in, not a Keychain approval first; a
  finished sign-in clears "your browser is open".
- No request for a workspace icon the daemon cannot serve.
- Only the main window renews credentials and answers the menu; a setting saved
  in one window reaches the others.

### Changed

- **rokkit 1.9.1**: the switch reads when off, and every size lands right.
- Settings · General's digest, tone and glyph choices are toggle groups.

### Security

- **The dōjō database**: row level security on every table it carries (13 had
  none, among them `sensei.metrics` and `sensei.reason_codes`, which production
  exposed through its API); every function pins its `search_path`; a test holds
  that each SECURITY DEFINER function a signed-in person can call answers only
  for the caller. A stale copy of `dojo.upsert_repository_metrics`, renamed long
  ago, is dropped.

## [0.21.0] — 2026-10-26

### Added

- **My metrics in the dōjō** (`/you/metrics`). A developer's own sessions,
  first-try rate, rework share and tokens over 30 days, each with a daily line.
  They are the Teams view's metrics, pooled the same way, so a person's numbers
  and their lead's agree. Read through `GET /v1/you/metrics` and
  `dojo.my_metric_series`, as the caller only.
- **`cache_read_per_day`**: cache reads, counted on their own.
- **The dōjō's access rules run in CI** (`dojo-db.yml`). On every schema change and
  nightly, the schema is deployed to a fresh Supabase with the same script the
  release uses (`scripts/deploy-dojo-db.sh`), and the 58 row-level-security test
  files run against it. A failed nightly opens an issue. Until now none of them ran
  in CI.

### Changed

- **Tokens no longer count cache reads.** `tokens_per_day` is now fresh input +
  cache writes + output. Before, cache reads made it about 45 times too high
  (62.9 billion of 64.3 billion tokens over 90 days). A day whose sessions lack the
  cache split has no total, rather than an inflated one.
- **dbd 0.27.8.** A changed table comment is now detected and applied (dbd#110).
  `design.yaml` is read through dbd, including workspace designs with `modules:`,
  which imported nothing before (#190).
- **Every database writer takes a typed row** (#161), so a field added to a row
  cannot be dropped silently.

### Fixed

- **This week's sessions include a long one that started earlier.** "Last 7 days"
  and a workspace's session count went by start date, so one long session holding
  a week's work left the week empty.
- **Communities are named by where most of their code lives.** The largest ones
  used to read "function ()".
- **Scheduled workers run every interval** (#338). They ran every other one.
- **VS Code transcripts** (#123):
  - the daemon reads through the installed scan (OTel and event streams included);
  - a session with both a journal and an event stream is ingested once (on a shared
    sample, 121 units for 84 sessions before);
  - a journal's large opening snapshot is replayed (two real journals had kept 13
    of 167 prompts);
  - a line anchor (`main.ts#1-50`) no longer hides a file's language;
  - a non-ASCII folder name decodes correctly.
- **A failed dōjō read is an error, not an empty list** (rule packs,
  contributions). Counts in billions read `17.7B`.
- **`sensei start`/`stop`/`restart` report a daemon killed by a signal as a
  failure** (128 + the signal), not success.
- **Session report:**
  - one failure-rate denominator;
  - no invented turn ends;
  - a failed facet write is reported;
  - the docs say what it reads.

## [0.20.2] — 2026-10-25

### Security

- **Only the desktop app may write to the daemon** (#334). Before this, any web
  page could write to it: the origin check covered only the tracker routes, and
  CORS allowed every origin. Now the guard covers every route, and CORS answers
  only the app's origins.
- **Dependency advisories cleared** (#172, #195): Rust 16 → 0 actionable, the
  desktop app's Tauri lockfile 10 → 0, and the critical and high JS advisories in
  the dōjō, app and website. `cargo audit` now gates CI over every lockfile; the
  accepted exceptions are listed, with their proof, in `.cargo/audit.toml`.

### Fixed

- **A file too large to parse safely is skipped, not parsed** (#178). Over 2 MiB,
  or with a line over 10,000 bytes, it is recorded as `oversized`. A parse that
  overflows the stack had taken the whole daemon down with it.
- **Long Claude sessions are captured within the watchdog's time limit** (#336).
  A transcript was read five times per pass; it is now read once (25 s → 5 s on a
  1.28 GB transcript, which had been abandoned 117 times in 14 days).
- **Transcripts are ingested only for sessions under the watch roots** (#125).
  Turns from untracked repositories were stored with no session to own them.
  Registering a new repository makes the skipped transcripts eligible again, so
  widening the watch roots brings them in.
- **App writes report what the daemon did** (#304). A refused root, scan, toggle,
  config or setup write is shown as an error, not as done.
- **Each daemon sign-in keeps its own verifier** (#294), so two sign-ins in
  flight no longer break each other.
- **The dōjō shows a failed read as a failure** (#335, #106). Org screens,
  constitutions, workspace previews and Plan & billing no longer show fixture
  people, plans, prices or rules in place of an error.
- **The dōjō runs kavach 1.3.0** (#329). Its landing guard replaces the dōjō's
  own, so a switched account is never shown.

### Added

- **Watchdog abandonments are visible** (#188): `GET /api/tasks/abandoned`, and a
  Watchdog section in `sensei doctor`, count them per day and name the worst
  offenders.

### Changed

- **Tool calls pair on keys stored at write** (#298, dbd 0.27.6): Instruments
  loads in 0.6 s instead of 6–8 s.

## [0.20.1] — 2026-10-23

### Fixed

- **Upgrading the daemon to 0.20.0 failed its schema deploy,** so the daemon kept
  the previous schema ("column \"level\" of relation \"trackers\" does not
  exist").
  - **Cause:** the upgrade ran `apply` before `reconcile`. `apply` re-runs a
    table's whole DDL file, so a comment on a column this release adds ran
    before `reconcile` had added the column.
  - **Fix:** the deploy now reconciles first, then applies.
  - **Verified:** a new upgrade test pins the order, and the deploy was
    rehearsed twice on a copy of a real 0.19 schema; `dbd diff` is clean. The
    dōjō deploy was not affected.

## [0.20.0] — 2026-10-23

### Added

- **Azure DevOps comes to the dōjō** (#308 R5b, D36, D42–D44).
  - **Connect through Microsoft Entra:** an organization admin connects with
    Microsoft Entra; the organization becomes a dōjō and each project a
    workspace. Repositories file by project.
  - **The credential:** only Entra's refresh token is kept, encrypted in Supabase
    Vault and rotated on each use. Access tokens are never stored.
  - **Scheduled member read:** a member read runs every 6 hours (a Cloudflare
    Cron) and ends departed members only after a complete read.
- **Sign in with Microsoft** (#308 R5c, D45). The person's Entra object id becomes
  their Azure identity, pinned to their tenant. A member listed by a connected
  organization joins its dōjō as contributor on sign-in.
- **Team views per role** (#307 R8, D38, D41).
  - **Admin and lead:** an admin sees every team; a lead sees the people on the
    teams they lead.
  - **Contributors and maintainers:** they see team totals, and only when at
    least 3 others contributed.
- **Several tracker boards per workspace, each at a level** (`epic`, `sprint`,
  `task`) (#318, D23/D40). One credential per Jira site. `sensei tracker
  connect --level` and `--board`. Integrations groups boards by level; Sprints
  shows one lane per sprint board.
- **Jira linkage:** the backlog (tickets in no sprint), tickets first with
  sprint as a filter, cycle time and the active-time split (F9–F11), and API
  cost per session priced per message (#323).
- **Terms of Service and Privacy Policy** at `/terms-of-service` and
  `/privacy-policy`, linked from sign-in and the nav (#330).

### Fixed

- **Magic-link account switch:** the dōjō no longer shows the previous account's
  data right after one. The page stays hidden until the new session is the
  server's (#329).
- **Duplicate personal dōjō:** a first sign-in no longer creates two. The find
  and the create are one database step under a per-person lock (#331).
- **Failed sign-in:** `/signin` shows the reason Supabase returned, instead of a
  blank form (#297).
- **Nested standalone repositories:** a nested standalone re-absorbed into its
  repository takes the repository's anchor, and no longer stays in a phantom
  workspace (#328).

### Security

- **Two independent security reviews per Azure slice,** with every finding
  fixed test-first:
  - membership ends are scoped to the forge and unit that provisioned them;
  - repository keys match org and project by position;
  - token rotation is compare-and-set;
  - the OAuth state is checked before anything is counted;
  - the rate limiter is atomic;
  - a Microsoft identity is recorded only when Microsoft confirms the email
    (`xms_edov`);
  - a Microsoft token is never sent to GitHub.

### Operations

- **Worker secrets for Azure:** `AZURE_DEVOPS_CLIENT_ID`,
  `AZURE_DEVOPS_CLIENT_SECRET` and `DOJO_CRON_SECRET` (32+ characters) enable
  Azure DevOps; without them the routes answer "not configured".
- **Microsoft sign-in in production needs two things:**
  - the Entra app must send the `email` and `xms_edov` claims;
  - the negative live test must pass (see the spec's "R5c · live check").

## [0.19.0] — 2026-10-22

### Added

- **A dōjō comes from GitHub, end to end** (#308 R5a, D20/D37/D39).
  - **Claim:** an admin of a GitHub org claims the org's dōjō.
  - **Integrations screen (Admin → Integrations):** maps each GitHub org to its
    own dōjō or to a workspace inside a dōjō you administer. Repositories file by
    that mapping; unmapped stays unmapped.
  - **Connect GitHub:** re-authorization provides the screen's token. It lives
    only in an encrypted, login-bound, HttpOnly cookie for up to an hour, and is
    never stored or logged.
- **The dōjō Worker deploys from the release tag, after its database**
  (`release.yml` `deploy-worker`), and fails the release unless the live site
  serves that commit.

### Security

- **A GitHub token is trusted only as the signed-in person's own GitHub
  account.** GitHub's `/user` must match the GitHub identity linked to the
  login before a token is sealed or used to provision. This closes a gap in
  `/v1/you/provision`, where someone holding another person's token could join
  that person's orgs.

### Changed

- **Releases are two steps:** `make bump` on develop, then `make release` on
  main, because main is protected.

## [0.18.0] — 2026-10-22

### Changed

- **BREAKING — the governance ladder is dōjō → workspace → repository** (R6; D25,
  D29, D32, D33).
  - **Retired rungs:** Team and Client.
  - **Stacks:** each one (technology namespace) becomes a rule pack, adopted at
    every repository where the stack is detected, so its reach is unchanged.
  - **Precedence:** a stack's rules now rank at repository precedence, above
    workspace.
  - **Upgrade:** the daemon converts your database in place.
- **BREAKING — a dōjō has no Clients section** (R7, D34). A client is just
  another dōjō.
  - **Removed:** Engagements, Incidents, Client audit, the confidentiality
    ledger and their tables.
  - **Audit trail:** readable by admins only.
- **Releases ship from `main` by version tag.** `make bump` refuses anywhere
  else, and `release.yml` checks that the tag is on main before anything
  publishes.

### Fixed

- **A library docs URL reaches only the public internet** (CodeQL #1, SSRF).
  Every hop is checked, including redirects, and the connection is pinned to the
  address that was checked.
- **CodeQL's remaining alerts are triaged.** Each was fixed or dismissed with a
  written reason.
- **The pre-upgrade backup handles a renamed table**, saving it under the name
  the database still has.
- **The release-guard tests no longer write the real repository's git config**
  when run from the commit hook.
- **A flaky token test no longer races another test's refresh.**

## [0.17.0] — 2026-10-22

### Changed

- **BREAKING — sensei says workspace, everywhere** (#307 R2b, R3; D12, D16, D30,
  D31). A project is a workspace: a group of repositories.
  - **Daemon database:** renamed in place on upgrade, with no data lost
    (`sensei.workspaces`, every `workspace_id`, the views, enums and stored
    values).
  - **API and app:** the daemon's API is now `/api/workspaces`. The desktop app
    and the dōjō's pages, URLs and words follow.
  - **Governance ladder:** the `project` rung is now `workspace` in both
    databases.
  - **README frontmatter:** a README's `project:` key is rewritten to
    `workspace:` on the next scan.
  - **MCP tools:** `list_workspaces`, `find_workspaces`, `use_workspace`,
    `get_workspace_summary`, `get_workspace_conventions`, `get_user_for_workspace`.
    The old names are gone.
  - **CLI:** `sensei tracker … --workspace`.
  - **Not renamed:** other systems' "project": Claude Code's, Jira's, dbd's,
    and compilers'.

### Fixed

- **An unanswered hard-block in an unattended run is denied** (#312, D28). It
  used to proceed when no one answered. Interactive sessions keep failing open.
- **Viewer grants are audited** (#313). Every grant, team grant, revoke, viewer
  invite and removal writes an audit row in the same transaction. A viewer
  reads no row keyed to another person.
- **The Viewers tab shows a viewer's workspaces again.** v0.16.0 read the wrong
  field, so it showed none.
- **The nightly placement floor is green again.** `@sensei/glyphs` has a
  tsconfig, and the plugin's hooks are typed against Claude Code's declarations
  (`make plugin-types` refreshes them).

## [0.16.0] — 2026-10-21

### Added

- **Jira, from sensei** (#274). Connect a Jira Cloud site; sensei syncs it
  read-only, links AI sessions to tickets, and shows AI usage per ticket and
  sprint (project Integrations and Sprints screens, routes and CLI).
- **Repository roles follow the forge** (#307 A2, D5). The dōjō mirrors each
  person's repository roles from GitHub (refreshed every 6 hours); an admin may
  override one. Access follows repository roles, not teams.
- **Viewers** (#307 A1/A3, D8). An admin invites someone into the dōjō as a
  viewer, then grants them a workspace: a read-only window for managers and
  clients. Members & Roles gains the invite screen and the Viewers tab.
- **Teams as groupings** (#307 A3, D7). Admins create teams, manage members and
  grant a workspace to everyone on a team at once. A team grants nothing by
  itself.
- **One item per identity in the keychain** (#302), so approval asks once.

### Changed

- **BREAKING — the dōjō says workspace** (#307 R2a, D12). `dojo.projects` and
  its links are now workspaces, renamed in place; the `/v1` wire, the
  registration body and the daemon's dōjō client say `workspace`.
- **BREAKING — a dōjō is an organization's or a person's** (#307 R1, D11). The
  hand-made (`team`) dōjō, "Create or join" and the self-hosted flag are gone
  (#318); the `developer` role is `contributor`.
- One run view in the dōjō and one screen layout across the app (#293 step 1).

### Fixed

- **Leaving the GitHub org ends the membership org provisioning made** (#309);
  invited members are untouched, and rejoining restores it.
- **Invite tokens are stored only as a hash**, and failed accepts are limited to
  10 per 15 minutes (#311).
- The workspace rename tolerates a database that never had the viewer grants —
  found by rehearsing this release on a copy of production (#315).
- An answer in the inbox is sent to the run's own dōjō (#305); a `/you/runs/<id>`
  link opens that run.
- Linux: opaque native menu bar and project windows (#306).
- An unread metrics registry is the page's error, not an empty catalogue (#288).

## [0.15.0] — 2026-10-20

### Added

- **Sign in once and your repositories sync** (#301). A connected identity's
  repositories are shared by default; turning one off still holds. A personal
  dōjō is now connected to its owner's GitHub account, so repositories under
  that account map to it (they were refused as `no_connection`). Private
  repositories in an organisation still need that organisation's subscription.
- **Synced repositories appear under their dōjō project** (#299). The daemon
  sends each repository's sensei project; the dōjō files it, and lists the
  projects you can read in every dōjō you belong to.
- **The default identity follows your global git email** (#296). With no
  persona named, the app, the CLI and the daemon use the identity that owns
  `git config --global user.email` — not whichever signed in first. No email,
  no owner or two owners is an error that says so.
- **`sensei auth status` lists every identity** (#295), leading with whether
  the daemon can read its session, and **`sensei auth approve`** does what the
  app's Approve button does.
- **One screen layout** (#293): every app and dōjō screen keeps its header in
  place while only its content scrolls (a shared `Screen` in `packages/ui`).
- **Kanji or icons** for every mark in the app and the dōjō (#133).
- **Background tasks** show their next run, average pass, last error and log
  (#96); **Settings → Projects** lists repositories and saves roles (#271).
- **Rework hotspots**: unreviewed rework shows as one anti-pattern, ranked by
  peak re-edits (#287).
- **Token usage per turn** (`activity.turn_usage`), counted once across hook and
  transcript, with session totals derived from it (#280).

### Changed

- **BREAKING (dōjō data)**: `dojo.projects` is the shared project, keyed
  `(tenant_id, slug)` with no owner (#299). Read follows repository access; only
  the sync creates a project, and a relay run attaches to one. Existing project
  rows are dropped when the release reconciles the schema; the sync refiles them.
- **Sign-in opens your browser** (#300), naming the GitHub account to use and
  offering the link for a private window. The daemon refuses a callback from any
  other account, or one held by another identity, before storing anything. The
  in-app window could not complete passkey, SMS or GitHub Mobile.
- The release workflow reconciles the dōjō schema with `--allow-destructive`
  until v1 (the dōjō is pre-v1).
- Reading an assistant's history is on unless turned off (#280).

### Fixed

- No screen shows a failed read as an empty one: the remaining fallback reads
  are gone (#288).
- Settings → General fills an empty display name from the system user name.
- Files are counted where declarations are, so the Atlas and `rework_density`
  work again (#290); "Tools used" moved to project Instruments (#291).
- An unreadable keychain is reported as itself, with an Approve action (#283);
  a router key the keychain withholds is unreadable, not unset (#285).
- Transcripts over 64 MB are streamed instead of skipped; token columns are
  bigint (#280).
- The daemon records why it exited before binding (#179); the essential backup
  fails when a table does not export (#181).
- The dōjō inbox shows a relay outage as an error (#104); its dev server binds
  IPv4 so a local daemon can reach it (#185).
- rustls 0.23.46 (RUSTSEC-2026-0346..0349); dbd 0.27.3.

## [0.14.0] — 2026-10-18

### Added

- **Claude Code usage at the source** (#238): the sensei plugin's mods module
  (Claude Code 2.1.300+) reports each session's context fill, rate-limit
  windows and `/cost` total, and each turn's four token counts and model.
  The cost lands in the new `activity.sessions.list_cost_usd`. It is the list
  price, not billed spend: `metered_cost` keeps a source's billed figure.
  The per-assistant contract is in PRD M3 §Usage & cost capture.
- **Subagent model by risk class** (#238): with a `routing.risk_models` map
  configured (e.g. `{"approve":"opus","review":"sonnet","auto":"haiku"}`), a
  spawned agent runs on the model its change's risk class maps to, through
  `POST /api/review/subagent-model`. With no map, nothing is overridden.
- **Opt-in relay tool gate and run drive** (#238): two plugin options, both off
  by default (`pluginConfigs.sensei.options`).
  - `relayGate` puts tool calls to the daemon's gate. It only tightens a
    decision and fails open.
  - `runDrive` submits a run's dōjō nudges as prompts, each once.
  - The never-registered shell `hooks/gate` is removed.
- **Settings · Dōjō says why a checkout was skipped**, in words (#225).
- **A graph push that lands all but an over-cap file is `partial`, not an error**
  (#225). It is recorded with `synced_at` and names the missing files.
  Settings · Dōjō shows it as "partly agreed <day>" instead of
  "failing · never agreed". `sensei.sync_state.state` gains `partial`.
- **A person's own metrics reach their dōjō** (#240): user-scoped rows that are
  provably the signed-in person's — their session metrics on a repository only
  they elected, and commit metrics under an address GitHub verified for them.
  The dōjō files them under the person from the session; their team lead and a
  tenant admin can read them (access matrix). Colleagues' commits and unverified
  addresses stay on the machine, counted in the sync log.
  **Deploy order:** the ingest now calls `dojo.file_metric_rows`; until the
  release's `deploy-dojo` job applies it, metric pushes fail loudly ("function
  does not exist") and retry, rather than the old `upsert_repository_metrics`
  filing a person's row as repository-wide. Drop the old function once deployed.
- **A team sees THAT a run is going on its project** (#252) — status only,
  never content: `GET …/relay/status` over `dojo.peer_run_status`, for the
  run's owner, a member or lead of a team owning the project, and a tenant
  admin. A relay session now carries its owner's project.

- **Instruments lists the discovered MCP servers by assistant, each with an
  on/off toggle** (#245) — restored after the redesign folded them into the
  Playground rail. A failed read says so instead of showing "none", and a
  refused toggle leaves the row as it was.
- **A repository's code graph is shared with the dōjō** (#225, live-verified: every table equal to local): the
  `dojo.graph_*` tables and `dojo.file_graph_slices`, which files a
  repository's graph file by file, one graph per tracked branch
  (`dojo.repository_graph_branches`: the forge default plus any the team adds,
  e.g. production).
  The daemon pushes each tracked branch it has a checkout of after the metrics:
  committed changes only — a file `git status` reports is held back and kept at
  the dōjō's hash — skipping a checkout whose working tree has moved to another
  branch since it was indexed. Each branch's outcome is in `sensei.sync_state`
  (`repository_graph`, `<repo_key>@<branch>`). The dōjō's diagram screens over
  this graph are not built yet (#268). Live-verified on the local stack: all
  seven tables equal the local index for this repository.
  **Deploy:** `deploy-dojo` first (tables, functions, `/v1/you/graph`); the daemon
  then needs `sync_entity.repository_graph`, which a released daemon deploys on
  first start — a debug build at the same version needs `dbd reconcile`.

### Fixed

- **Light accent text meets AA (4.65:1), and the observatory's scroll region takes
  focus** (#245); Knowledge sources is reachable from the Review rail (#245).
- **A dōjō database function's `invalid_parameter_value` is a 422, not a 500**
  (#225): a refused graph slice reads as the caller's error, not a server fault.
- **A deleted file leaves the index, and so the dōjō** (#225). Two causes:
  - A watcher batch that only deleted reached no repository.
  - A vanished file with no symbols was never pruned. On the development
    machine 363 of 3,078 file rows were stale (185 gone from disk, 178 under a
    since-ignored path), and they rode in the graph manifest.
- **A changed file's graph is shared only once it is parsed** (#225). A push
  between the new content hash and the parse sent the new hash over the old
  nodes, and the dōjō never asked again. Such a file is now held back like an
  uncommitted edit.
- **A repository with an unnamed index can push its graph** (#225):
  `dojo.graph_schema_indexes.name` is nullable, as the local column is; the
  whole batch used to be refused.
- **`make test` with Supabase up**: `database/tests/run.sh` runs each directory
  against the database its scope deploys to, so `gateway/` no longer runs
  against the dōjō.
- **The setup/health gate no longer sticks after it recovers** (#245). SvelteKit
  caches a `reroute` result per URL for the whole session, so once `/` resolved
  to the setup screen it stayed there after setup completed — re-running setup
  or a daemon blip was enough. The gate is now a redirect from the root layout
  load, asked on every navigation.
- **A failed config read no longer sends a set-up user back to setup**: the
  wizard read config through a `{}` fallback, which reads as "incomplete".
- **The dōjō org home's "needs a maintainer" band is the open triage queue**
  (#241), not kit fixtures; below maintainer it shows nothing, and a failed read
  is an error. Health's anomaly feed says "not measured" instead of counting 0.

## [0.13.0] — 2026-10-13

**The dōjō knows the daemon only as the signed-in person.** Device tokens are
gone: every tenant call presents the persona's session, signing in joins every
dōjō that person belongs to, and the daemon now deploys its own schema when a
new version starts.

### Added

- **The daemon deploys its schema on boot when its version changed** (#260).
  `brew upgrade` neither deploys nor restarts the service; the first start of a
  new binary now runs the installer's deploy (reconcile, with the backup), and
  records `sensei.config` `schema_deployed_version` only once it succeeded. A
  failure is logged as an error and retried at the next start.

### Changed

- **Signing in is joining a dōjō** (#236 step 4e). The daemon's sync creates a
  local membership for every dōjō the signed-in persona belongs to, bound to
  that persona; the connections screen sends you to sign in instead of
  offering a pairing form.

### Removed

- **BREAKING — the dōjō no longer accepts a device token** (#236 step 4e). The
  daemon's tenant calls (relay, artifacts, rules) present the signed-in person's
  session, so the table policies decide what they read and write; any other
  bearer is a 401, and the service role never stands in for a caller without a
  session. `dojo.memberships.device_token_hash` is dropped. A daemon older than
  0.12.0 — or a membership no signed-in persona has claimed — must sign in to
  reach its dōjō.
- **Device-token pairing in the daemon and the app**: `POST
  /api/dojo/memberships` (now 405), the connect form, and
  `sensei.dojo_memberships.credential_ref`.
- **`SENSEI_DOJO_URL` and the `sensei-config` crate** (#261): one setting says
  where the dōjō is — `DOJO_URL` / the local config, default
  https://dojo.sensei-hq.com.

### Fixed

- **The project About panel shows a failed read as an error** (#262), not as
  "no dōjō binding" or "Repos (0)".
- **A knowledge source needs a name, on both sides** (#263): the form requires
  it and the daemon refuses a blank one; a source no longer takes a key.
- **Waiting on a gate stops at once when the persona must sign in**, instead of
  polling to its deadline and failing open.
- **The connections screen shows a failed read as an error**, not as "no dōjō
  yet, sign in".

### Upgrade notes

- A membership that no signed-in persona has claimed stops reaching its dōjō:
  sign in under Settings → Dōjō and the next sync binds it.
- The dōjō's production schema drops `memberships.device_token_hash`; the
  release's `deploy-dojo` job refuses a DROP unattended, so it is applied once
  by hand (`dbd reconcile --scope dojo --allow-destructive`). The 0.13.0 dōjō
  does not read the column, so the order does not matter.

## [0.12.1] — 2026-10-13

**Upgrading from 0.11 or earlier works again.** An install's schema now
converges with `dbd reconcile` instead of `dbd apply`, which never adds a value
to an existing enum. On an upgraded install, 0.12.0's seed import failed on
`model_capability.decision`, and skips marked `vendored`/`generated` and git
history scans could not be recorded.

### Fixed

- **The daemon's schema deploy reconciles** (install, upgrade and `sensei
  doctor` all use it): new enum values, columns, constraints and indexes reach
  an existing database, and columns the design dropped are removed. A
  destructive plan first copies each table it alters to
  `~/.sensei/backup/pre-reconcile/<UTC time>/` (and does not run if the copy
  fails), then drops the views that read those tables, which the deploy
  recreates from the design. Whole tables are never pruned. Verified on a
  database built from the v0.11.0 schema and seed.
- **`dbd-core` v0.26.0** in the daemon and bootstrap, and the `dbd` CLI that CI
  and the release install. v0.22 reported drift on a database it had just
  created, so every reconcile after the first would have failed. One version
  everywhere is now a test (`crates/bootstrap/tests/dbd_pins.rs`).
- **Svelte script blocks come from Svelte's own parser** in the TypeScript
  driver, not a pattern (CodeQL `js/bad-tag-filter`).

## [0.12.0] — 2026-10-13

**Every call and reference is placed by its language's compiler.** The indexer
now resolves Rust through rust-analyzer and TypeScript, JavaScript and Svelte
through the project's own TypeScript checker, instead of reading names off the
source text. On this repository calls went from 44% placed to 100% (Rust),
99.96% (TS/JS) and 99.94% (Svelte); references to 99.92%, 99.33% and 99.55%.
Every remaining miss carries its root cause. See
`docs/reports/2026-10-13-placement.md`.

### Added

- **Compiler engines in the language adapters** — rust-analyzer (`scip`, all
  features, three target platforms merged) and an embedded TypeScript/Svelte
  driver (`crates/senseid/ts-driver`) that uses the project's own `typescript`,
  runs the project's `svelte-kit sync`, and maps Svelte components through
  svelte2tsx. A repository's projects compile once per state of their sources,
  in a `compile_projects` task the file tasks wait on.
- **New reason codes**, persisted on every edge and visible in
  `sensei.graph_placement`: `resolved_by_compiler` (rung), `engine_not_run`,
  `compiler_no_symbol`, `symbol_unnamed`, `declaration_not_found`,
  `untyped_receiver`.
- **Indexing engines are installed and checked by bootstrap.** `sensei doctor`
  reports them (`--fix` installs what is missing) and the daemon installs
  missing ones at boot: `rust-analyzer` + `rust-src` via rustup, the driver's
  npm packages into `~/.sensei/engines`.
- **Only code the repository owns is indexed** — files `.gitattributes` marks
  `linguist-vendored` / `linguist-generated`, or whose head says `@generated`,
  are recorded with skip reason `vendored` / `generated` and shed their nodes.
- **The placement floor** (`indexer::quality::placement`, nightly workflow):
  no language, package or edge kind may fall below 90%.
- `sensei.resolution_quality` decomposes placement by package (crate or app).
- **Diagrams**: World (#219), Neighbourhood (#220), Layers and Cycles (#222,
  #232), Zones (#223), Schema/ER from the schema store (#221, #251) — with a
  coverage line on each.
- **Schema store** — `schema_entities/_columns/_indexes/_refs`, filled from dbd
  designs and EF Core mappings (#251).
- **dōjō access as the person** (#236): every console read and write and every
  daemon call (runs, projects, artifacts, rules, metrics) runs as the signed-in
  person under row-level security; `GET /v1/you/memberships`; personas claim
  the memberships the dōjō lists under them.
- Reading an assistant's conversation history is its own consent, off by
  default (#218). Removing a scan root asks keep-or-remove (#247).

### Changed

- **R5 is now "externals are named, never walked"**: a compiler may read a
  dependency's declarations to resolve a call; nothing of it becomes a node.
  A use of a local, a parameter, an anonymous function or a value's member is
  no edge at all.
- Twenty-five metric queries and the last positional writers moved into the
  persistence layer as typed rows (#161, #227). Diagram payloads are cached
  against the project's graph version (#233).
- Installs no longer take a full `pg_dump` first; two essential-backup
  snapshots are kept, not five.
- gateway v0.5.1 → v0.7.0; `decision` routes to `Capability::Decision` (#202).

### Fixed

- A file edited during a scan is no longer placed against a stale compile and
  marked parsed; it waits for a fresh compile.
- A call is placed on its own callee, not on a same-named argument
  (`items.filter(filter)` was silently dropped).
- A tool's linked worktree under a repository's dot-directory is no longer
  indexed as a second copy of the repository.
- Capture: a failed tool call (`PostToolUseFailure`) is recorded, and each tool
  call is paired with its own response (#238).
- `git_history` drops stored tips the repository no longer has (#253).
- An isolated daemon instance never writes the user's `~/.claude/CLAUDE.md`
  (#248). Relay data is its owner's alone (#249).


## [0.11.0] — 2026-09-28

**The repository was rebuilt.** `sensei-hq/sensei` is a new repository as of this
release; the pre-scrub original is `sensei-hq/sensei-archive`, private and
archived. Every commit SHA before this release changed. If you have a fork or a
local clone from before 2026-09-28, re-clone rather than pull — the histories
share no commits.

### Security

- **Private client names removed from the whole tree AND from history.** An
  audit found names across tracked files of a PUBLIC repository — in production
  source comments and in test assertions, not only docs — together with metrics
  about those codebases. All of history was rewritten: 4,048 commits, every
  occurrence replaced with an obviously-fictional placeholder, 9 commit messages
  cleaned, and a corporate address removed from commit metadata. Blob counts
  before and after are identical, so nothing was dropped to achieve it.
- **Issues carried names that no history rewrite can reach.** Three private
  names sat in issue bodies, two of which appeared in no git blob at all. All
  200 issues were scrubbed on migration, with their numbers preserved — 173
  distinct `#NNN` references in commit messages would otherwise have broken.
- **The leak guard now catches what it was built to catch.** It only ever
  examined the USERNAME segment of a path, so a client name used as a namespace
  or a package root carried no path and was invisible. There is now a denylist
  rule, sourced from OUTSIDE the repository (`$SENSEI_PRIVATE_NAMES`, else
  `~/.sensei/private-names`) — a committed list of client names would leak
  exactly what it guards.
- **`--audit` asked the wrong question.** Its home-directory rule was two
  whole-file greps: flag a file that contains a home path AND contains no safe
  one *anywhere*. A file holding `/Users/dev/x` on one line and a real home
  directory on the next was reported clean. It is per line now, and names the
  line.
- **A digest is not a name.** A four-letter client name lands inside a checksum
  by chance — 130 times across `Cargo.lock`, `bun.lock` and a tsbuildinfo. Runs
  of 32+ alphanumerics are collapsed before matching, so the rule stops
  accusing hashes. Not an extension exemption: skipping `*.lock` would blind it
  to a real name in a lockfile.

### Added

- **An `architecture` metric family — the first metrics that read the code
  graph.** 27 live metrics across 9 families and not one read `sensei.edges` or
  `sensei.nodes`, while the graph grew to 4,078,536 edges and 1,182,758 nodes.
  Three now do: `graph_confidence` (placed ÷ total edges),
  `public_surface_ratio` (exported ÷ declared symbols) and `symbol_size_p95`
  (p95 callable span, with the over-100 count beside it).
  `graph_confidence` ships first and gates the rest — it is a MEASUREMENT-quality
  signal, and at 31% a structural metric is describing under a third of a
  codebase. Coupling, instability and dependency-cycle metrics are deliberately
  NOT here: the module graph currently collapses to 13 distinct module→module
  pairs, and a confident number over 13 edges is a fabricated one. (#156)
- **`edges.resolved_via` and `edges.unresolved_reason`** — the edge-level
  verdict as columns, reduced from the per-use verdicts in
  `props.occurrences`. Exactly one is set on any edge: a placed edge has a rung,
  a missed one has a reason.
- **An anonymised transcript fixture corpus.** Six adapters were tested from 109
  inline string literals and zero file fixtures, which is a hand-written guess
  at formats that change without notice. `scripts/anonymize-transcript.py` turns
  a real capture into a committable fixture — shape preserved, content replaced —
  verifies its own output and refuses to write when a real home directory,
  mailbox or denylisted name survives. A fixture's `.meta.json` records the tool
  version and a sha256, so a hand-edit fails the build.
- **`copilot` and `vscode` in `sensei.assistant_family`.** Both adapters have
  existed for some time and both returned a family the enum could not store.
- **A gate keeping prose out of column lists** (`make check-ddl-comments`, run
  on every commit), and `docs/database/<schema>.md` as the home for schema design
  history.

### Fixed

- **A first insert left the edge verdict NULL.** Only the merge path derived it,
  and a new edge never goes through that path — of 130,614 edges the indexer
  touched in ten minutes, 14,217 carried a verdict. Both INSERT branches derive
  it now, and the upsert recomputes from the merged props. It went unnoticed
  because every consumer read a VIEW that recomputes the reduction at query
  time, so the materialised column was verified by nothing.
- **Two resolution rungs were never seeded into the live database.**
  `named_by_this_file` and `declared_by_its_type` had been in the seed file since
  2026-09-21 and never imported. The verdict function joins the code table, so an
  occurrence carrying an unseeded rung matched nothing and vanished — 14,486
  placed edges would have been left unclassifiable.
- **Seven DDL files stated no `search_path`**, and four of them were not indexed.
- **The rung and the reason were recorded all along** — the view read one level
  too shallow, at `props->>'rung'` where no writer has ever put them.

### Changed

- **434 lines of prose moved out of 39 column lists.** A `create table` column
  list is a declaration, and paragraphs of rationale between two columns buried
  the shape a reader opened the file for — while being invisible to everything
  except a human reading that one file. What a column MEANS now lives in
  `comment on column`, where the catalog can serve it; why it is that way lives
  in `docs/database/<schema>.md`.
- **dbd 0.19.0 everywhere** — one version, one reference list.

## [0.10.1] — 2026-09-25

**0.10.0 published no artifacts.** Its `build-daemon` aarch64-linux leg failed,
`release` needs every leg, so the GitHub Release, the assets and `update-tap`
were all skipped — while `make bump` had already pushed the tap pointing at
0.10.0 with `REPLACE_WITH_*_SHA256` placeholders. This release is what makes
0.10.0's contents installable; read its notes below for what actually changed.

### Fixed

- **A FRESH POSTGRES COULD NOT PROVISION THE SCHEMA.** Twelve DDL files in the
  `sensei` and `activity` schemas grant to Supabase's `anon`, `authenticated`
  and `service_role`, and nothing in the tree created them. A `GRANT` resolves
  its grantee at apply time, so the first such file aborted the whole deploy
  with `role "authenticated" does not exist`. Those schemas are in the daemon's
  `default` scope, so this was not skippable the way the `policies/dojo/*` files
  are — same end state as 0.10.0's `import_libraries` bug: **a new install came
  up with no daemon.** Invisible on any machine that already had the roles,
  which is every machine that has ever run the dōjō locally.
  `apply/before/roles.sql` creates them NOLOGIN, before the first entity is
  written, and does nothing where they already exist. (#196)
- **The release builds aarch64-linux natively.** It cross-compiled under
  `cross`, where `pg_query`'s bindgen step ran a clang that could not find its
  own `stdbool.h`. `pg_query` arrives through `dbd-core`, so it is not optional.
  The matrix is also no longer fail-fast: one broken leg used to CANCEL the
  other three, so each attempt revealed exactly one problem and each round cost
  a version tag.
- **The Rust CI job can actually provision.** Two errors in the workflow added
  in 0.10.0: the dbd package is `dbd-cli` (the *binary* is `dbd`), and
  `dbd deploy` with no `--scope` applies the full set rather than the `default`
  scope the daemon deploys — which would have given CI a shape production never
  has.
- **Pure-module coverage was running database tests.** A libtest filter is a
  substring match, not a root-module match, so `libraries::` also selected
  `tasks::handlers::libraries::…` — 33 tests pulled into a no-database job, 7 of
  which failed on `pool timed out`. A post-run guard now asserts every test that
  ran has a pure root module.

### Added

- `make check-ddl-grants` — every role the schema grants to (or writes a policy
  for) must be a role the schema creates. Runs in `test-fast`, so on every
  commit, and in CI.

## [0.10.0] — 2026-09-25

The release that makes indexer v2 the production path for seven languages and
retires roughly 5,600 lines of v1.

### Added

- **Seven languages cut over to indexer v2** — Rust, TypeScript (with
  JavaScript, Svelte and Vue), Java, Python, C#, PHP and C. `PRODUCTION_LANGUAGES`
  in `indexer/lang/mod.rs` is the single frontier: adding a language there IS its
  cutover, paired with deleting its v1 parser.
  - C# and PHP were **additive** — 19,404 and 2,251 files that had no graph at
    all now have one.
  - C narrowed on the way: v1 claimed `.cpp`/`.hpp`/`.cc` and read them
    line-by-line; v2 claims `.c`/`.h` only, and `is_cpp` refuses a `.h` holding
    C++ (1,817 of 3,776 vendored files, 0 false positives on real C).
- **SQL reading, both dialects.** `lang::sql` detects the dialect and reads
  PostgreSQL and T-SQL through dbd 0.15.0's `parse_sql_as`. A file that states
  no dialect, or states one nothing can read, is REFUSED as
  `GrammarUnavailable` — never read by a lenient parser that would accept it and
  mint nonsense. (A reader for T-SQL was written here first and deleted the same
  release; see Changed.) Built, **not yet flipped** — SQL is not in
  `PRODUCTION_LANGUAGES`, because a reference whose schema is unstated cannot be
  resolved one file at a time.
- **A Kotlin adapter** — 245 files, 0 unreadable, 3,038 declarations. Built, not
  flipped: two shapes remain (anonymous object expressions, Android product
  flavours).
- **`DbdManifestAdapter`** reads `design.yaml`: `project.name` names the package,
  extensions are dependencies, and `source.dialect` STATES the SQL dialect.
  Before it, no manifest above a `.ddl` file named a package.
- **`CMakeManifestAdapter`** — `project(name)` is the one place a C project
  states its name.
- **Observability views** — one view per question: `graph_nodes` and
  `graph_resolution` carry repository; `activity.task_health` and
  `task_failures` are the restart list.
- **Transcript ingestion has a schedule.** `ingest_captures` joins
  `schedule::SCHEDULABLE` with a 300s cadence.
- **Rust has CI.** No workflow ran `cargo test`, `cargo clippy` or `cargo fmt` —
  `coverage.yml` measured Rust coverage, which uploads a number whether the
  tests passed or not. The 3,300-test senseid suite ran only when someone
  remembered to. `rust.yml` adds a fast `lint` job and a `test` job that
  provisions `sensei_test` from the DDL tree (not a released bundle — that
  drift is what hid the install bug below).
- **A `provisioning` daemon DB state.** `DaemonDbMode` was `full | degraded` —
  two states for three situations. A first install has no database until
  bootstrap creates it, and the daemon stays up through that window on purpose
  (it binds its port before it touches Postgres), so that window could only be
  reported as `degraded`, which means "it was working and stopped". A normal
  first run announced itself as a fault. Which failure it is now comes from
  `database_exists` rather than the connect error's text; provisioning writes no
  `startup-error.log`, carries no remedy and logs INFO, and the app exposes
  `isProvisioning` separately from `isDegraded`.

### Changed

- **BREAKING — v2 is the only scan and process path.** There is no v1 fallback
  anywhere, deliberately: the two mint different identities
  (`languages/fqn.rs` against `indexer/fqn.rs`), so a fallback would put two
  identity schemes in one graph where an edge minted by one could never meet a
  node minted by the other. For a language v2 does not claim, the file is **not
  indexed** — a visible gap, never a silent hand-off.
- **SQL is read through dbd 0.15.0.** This crate's own T-SQL lexer and
  statement-head reader are deleted (1,058 lines) — dbd ships the same reader,
  having reached the same two rules, so a second copy only meant two things to
  re-measure. Identity is preserved exactly (A7 544, 0 intra-file collisions,
  1 miss over 2,419 files); reference extraction is not, at ~52% fewer
  references — raised upstream as sensei-hq/dbd#21.
- **An isolated instance no longer ingests transcripts.** `SENSEI_INSTANCE=e2e`
  gets a throwaway database and data dir, but ingest reached outside both into
  the real `~/.claude` — 590 tasks in the second the port opened.
- The e2e harness captures the app's output instead of discarding it, and waits
  for the daemon to be READY rather than merely bound.
- The indexer spec folder is reorganised around the shipped pipeline, with a
  README index and a vocabulary for the numbers it reports.
- `docs/backlog.md` is an index of OPEN work again (1,718 → 1,242 lines); the
  rules worth keeping moved to `docs/plan/decisions.md`.

### Fixed

- **A FIRST INSTALL COULD NOT PROVISION ITS DATABASE.**
  `staging.import_libraries()` wrote six columns S7b had moved to
  `library_versions` (`version`, `source_type`, `base_url`, `docs_url`,
  `local_path`, `page_count`), so `dbd deploy` failed on any fresh database:

      column "version" of relation "libraries" does not exist

  That took the Database health component to `NeedsHumanAction`, which left
  `daemon_start` skipped on `unmet_deps=[Database]` — **so a new install came up
  with no daemon at all.** Existing installs were provisioned before the drift
  and never re-ran the import, which is why it stayed invisible.
- **An upsert whose identity moved no longer fails the whole file.**
  `ON CONFLICT … DO UPDATE` keeps the OLD `parent_id` when the incoming one is
  NULL, and `parent_id` is part of `nodes_unique_identity` — so the row the
  update collided with and the row `adopt_node_by_identity` searched for were
  different, and `fetch_one` turned that into a failed file. 44 files in one day.
- **A name is a name, never a program.** 357 edges carried a `target_name` that
  was source text rather than an identifier — an IIFE's whole body via
  `name_callee`'s catch-all, and `declare global { … }` via a type reduction that
  validated only its first character. Ten broke a btree or GIN index, and because
  the failing INSERT aborts the task, **nine files lost every symbol and edge they
  had** and retried forever. The guard now lives in `lang::common::readable`,
  which every language already goes through.
- **UTF-16 source is read.** `classifiers::decode_source` owns the decode and
  both the scan gate and the parse path call it; the BOM is checked BEFORE the
  null-byte test, because UTF-16LE ASCII is `X 00 X 00` and the null test was
  calling all **754** such files `binary_content`. Worth 377 more files, +329
  stored procedures, +7,560 references.
- **One bad byte no longer strands the capture spool.** A single invalid UTF-8
  byte held **176 MB of hook events for 8 days**; `parse_spool_lines` now decodes
  per line and skips only the bad one.
- **Transcript ingestion ran once per daemon start and never again** — it was
  enqueued only from the boot block and named in no schedule. Every watermark and
  turn stopped thirteen seconds after boot.
- **Minified bundles with a second suffix are excluded.** `**/*.min.js` requires
  the name to END there, so a vendored bundle saved as `*.min.new.js` was indexed
  — and it is the file whose nesting overflows the parse stack, which aborts the
  process rather than failing the file.
- **A C# conditional-compilation set is one callable and an arm per condition**
  (414 → 392 collisions); the same shape fixed Java overload sets (409 → 14) and
  Rust `cfg`-gated members.
- **A TypeScript function body names what it declares** — A7 collisions 511 → 10,
  then to **0** once a local value stopped minting a node.
- **Python's A7 gate went 72 → 0** while cutting over.
- **`reconcile` is wired** — an earlier note claiming no caller was stale.
- A derived member is a declaration (Rust).

### Known issues

See `docs/production-readiness.md`, which
measures each of these against the live system:

- `activity.sessions.metered_cost` is never non-zero, so no cost metric is
  measured rather than modelled (#181).
- Dōjō sync has never sent a row; the membership never left `authenticating`,
  behind an IPv4/IPv6 reachability failure (#184–#186).
- A repository is marked `indexed` when its files are placed, before any
  cross-file resolution runs — there is no repo-scope resolve barrier (#193).
- SQL references lost ~52% in the dbd switchover, and a reference to a table
  whose schema is unstated cannot be resolved until every file is read (#192,
  upstream sensei-hq/dbd#21 and #22).
- SQL, Kotlin and Swift are not flipped, so `crate::languages` still ships.
- The nesting depth a parser accepts is unbounded, so a deeply-nested file
  aborts the process rather than failing the file — the one bundle that
  triggered it is now excluded, but the failure mode is not fixed (#178).
- A retryable failure is logged at `error` on every attempt, so one bad file
  writes a row per retry forever (#194). `public.logs` reached 25 GB of a 37 GB
  database this way; the rows were pruned, the cause was not.
- The e2e suite is outside the static gates and does not compile clean (#187).

[Unreleased]: https://github.com/sensei-hq/sensei/compare/v0.11.0...HEAD
[0.11.0]: https://github.com/sensei-hq/sensei/compare/v0.10.1...v0.11.0
[0.10.1]: https://github.com/sensei-hq/sensei/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/sensei-hq/sensei/compare/v0.9.1...v0.10.0
