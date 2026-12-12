# Proposal: root-removal-progress

## Why

Two UI-walk leftovers:

- **#45 (UI walk 3):** root removal shows no progress. `RootRemoval`
  (app `root-removal.svelte.ts`) has a local `busy` bool; the prune
  (`prune_and_exclude` → store `prune_repository_root`, one
  transaction) runs server-side with no events. Indexing progress
  streams over SSE (`StateEvent` broadcast → `StreamHub`); removal
  is the one long settings operation that doesn't.
- **#46 (UI walk 4):** the Libraries summary promises the future:
  chip "{n} will be wrapped" (counting `enabled` rows) and heading
  "Detected · sensei will wrap" (LibrariesSection.svelte:44-48).
  The API payload already carries what sensei HOLDS per library —
  `pageCount`, `skillCount`, `agentCount`
  (`list_libraries_with_usage`) — the screen just doesn't say it.

## What Changes

### Root-removal progress (#45)

- senseid handlers emit `StateEvent`s on the existing broadcast
  (`state.event_tx`, entity `watch_root`, key = root id):
  - prune start: `Action::Update`, `data {"phase":"pruning","path":…}`,
    not done;
  - prune success: same key, `data {"phase":"pruned","pruned":{…counts}}`,
    `.done()`;
  - prune failure: `.failed("prune-failed", &e)` (two-arg
    constructor, events.rs:204) before the 500 returns.
  Emit sites (depth-review enumerated): once around the whole
  prune in `prune_and_exclude` (covers its already-excluded branch
  and the set_root_exclusions branch, and both callers
  `prune_path`/`exclude_repo`), and once in `delete_watch_root`
  around its direct prune+row-removal (done only after the row
  removal succeeds; failed covers either step). Pre-prune refusals
  (404/409/exclusion-write 500) emit no start frame.
- `watch_root` joins the scan-stream allowlist
  (`stream.rs allows_entity(Scan, …)` + its test assertion) —
  without it frames ring-buffer but never reach `/api/scan/events`.
- The prune transaction itself is unchanged (one tx — atomicity
  kept; no per-statement progress).
- App: `RootRemoval` gains an optional event subscription
  (constructor-injected, mirroring the existing fakeable `api`
  seam): events drive ONLY the live `removing` indicator (the
  awaited HTTP response remains the source of message/failure —
  spec is normative here). `decide()`/`pruneRepository()` clear
  `removing` when the response lands regardless of event arrival.
  Local `busy` remains the click-disable source. No subscription
  injected (tests, other callers) → today's behaviour exactly.

### Libraries copy (#46)

- Heading: "Detected · sensei will wrap" → "Detected".
- Summary chip: "{n} will be wrapped" → held totals from the
  payload: "{pages} pages · {skills} skills · {agents} agents held"
  (summed over listed libraries; segments with total 0 are dropped,
  all-zero reads "nothing held yet"). Types: `DaemonLibEntry`
  (setup/contracts.ts) gains `skillCount`/`agentCount`, copied by
  both mappers (`mapLibraries`, `refreshLibraries`) — `LibEntry`
  already carries all three counts.

## Non-goals

- No per-statement prune progress (tx stays atomic).
- No new SSE endpoint or event types — existing `StateEvent`
  vocabulary (`Update` + `done`/`failed`) only.
- No libraries pagination/count plumbing — payload already carries
  the counts.

## Acceptance

- Handler tests: `prune_path` AND `delete_watch_root(remove)` on
  seeded roots emit started + finished(done) frames naming the
  root, finished carrying the prune counts.
- `root-removal.spec.svelte.ts`: with a fake subscription, events
  drive `removing` → message; without one, existing behaviour
  unchanged (current spec stays green).
- Libraries screen test: summary shows held counts and no
  "will wrap"/"will be wrapped" text remains in the component.
