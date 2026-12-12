# Design: root-removal-progress

## Events (senseid)

`StateEvent` (`sensei_model::model::events`): struct with
`action: Action` (Add/Update/Remove/Set), `entity`, `key`, `data`,
`done`, `error`; constructors `new(...)`, `.done()`, `.failed(code, message)`.
SharedState carries `event_tx: broadcast::Sender<StateEvent>`
(already wired to `StreamHub` by `spawn_frame_loggers`).

Emission sites (workspace.rs, depth-review enumerated — the
current code propagates `StatusCode` via `?`, so first restructure
each site to capture `Result<PruneReport, String>`):

1. `prune_and_exclude` (:696): emit started ONCE around the whole
   prune (both branches: already-excluded direct prune :718 and
   new-entry via `set_root_exclusions` :732), covering callers
   `prune_path` (:691) and `exclude_repo` (:227). Pre-prune
   refusals (404 :702, 409 :705, exclusion-write 500 :728) emit NO
   start frame — restructure so the captured result starts at the
   prune itself.
2. `delete_watch_root` (:808): it calls `prune_repository_root`
   directly, then `remove_watch_root` (:812). Emit started before
   the prune; `done` only after BOTH succeed; `failed` covers
   either step's error.
Do NOT emit inside `set_root_exclusions` (:629): multi-emit per
entry with per-entry counts, and would newly stream the
exclusions-edit path (:594) — not promised here.

```rust
let _ = state.event_tx.send(StateEvent::new(
    Action::Update, "watch_root", root_id.to_string(),
    serde_json::json!({"phase": "pruning", "path": path}),
));
match prune_result {
    Ok(pruned) => { send(... {"phase":"pruned","pruned":pruned}.done()); }
    Err(e) => { send(... .failed("prune-failed", &e)); return Err(...); }
}
```
`.failed(code, message)` is two-arg (events.rs:204; precedent
handlers/tasks.rs:285). PLUS the allowlist: add `"watch_root"` to
`allows_entity(StreamKind::Scan, …)` (stream.rs:246) with an
assertion in the allowlist test (stream.rs:595) — otherwise frames
never reach `/api/scan/events` (scan_events.rs:21 filters).

Send failures ignored (`let _ =`) — broadcast with no receivers is
not an error (existing emitter convention, check executor.rs
usage at implementation). The root-remove decision handler reaches
the prune through the same helper (`set_root_exclusions` path also
calls `prune_repository_root` — verify at implementation whether
the `decide("remove")` flow passes through `prune_and_exclude` or
calls the store directly; if direct, emit around that call too so
both entry points stream, as the proposal promises).

## App wiring

`RootRemoval` constructor: `(rootId, api, subscribe?)` where
`subscribe?: (handler: (frame: StreamFrame) => void) => () => void`
— returns an unsubscribe (`EventManager.subscribe`, returns
unsubscribe and disconnects on last handler). `RootRemoval`
registers in its constructor and gains `dispose()`.

Owner component (verified): `RootsSection.svelte:33` — the only
production construction site. It owns the lifecycle: creates the
manager on open, destroys on cancel (:234-237 currently just nulls
state), completion and unmount. Mirror `watchAssistantEvents`
(wizard-state.svelte.ts:577): NEW manager per caller to
`/api/scan/events`, entity filter, unsubscribe+destroy. There is
no singleton to reuse (`events.ts:3` re-exports the class). Frame
type is `StreamFrame` (`@sensei/state` events.ts:18) — NOT
wizard-state's ad-hoc `{action, entity, data}` (drops key/done).
Register at construction OR await `ready()` before POSTing
(lost-first-wave warning, wizard-state:227).

Semantics (spec normative): events drive `removing` ONLY.
`phase:"pruning"` → `removing=true` (live "Removing…" line; `busy`
still disables buttons); terminal frame → `removing=false`.
`decide()`/`pruneRepository()` ALSO clear `removing` when the HTTP
response lands, regardless of event arrival — a lost terminal
frame must not stick "Removing…" beside a success message.
Message/failure stay response-driven. Per-repository prune
matches: event key is the ROOT id, `data.path` is the repo path;
the controller holds the root id (root-removal.svelte.ts:63).

Tests (`root-removal.spec.svelte.ts` exists): fake api (existing
shape) + fake subscribe capturing the handler; emit pruning →
`removing === true`; emit pruned → `removing === false`. Existing
tests (no subscribe arg) unchanged-green.

## Libraries copy (#46)

`LibrariesSection.svelte`: 
- heading text → `Detected`.
- chip: replace `wrappedCount` (enabled count) chip with held
  totals computed from payload fields:
  `pages = libs.reduce((n,l)=>n+(l.pageCount??0),0)` etc.
  Render segments >0 joined " · ", suffix "held"; all-zero →
  "nothing held yet". Keep `detectedCount` chip.
- Types (depth-review corrected): there is no `Library` interface.
  `LibEntry` (types.ts:407) already has all three counts.
  `DaemonLibEntry` (setup/contracts.ts:73) — the type
  LibrariesSection actually consumes — has `pageCount` only: add
  `skillCount`/`agentCount` there AND copy them in both mappers:
  `mapLibraries` (setup/loaders.ts:87) and `refreshLibraries`
  (wizard-state.svelte.ts:989, the mount path). Without the mapper
  copies the chip is permanently zero.
- Component test: NO LibrariesSection spec exists (verified).
  New spec must stub `fetch` for the onMount refresh
  (LibrariesSection.svelte:15) INCLUDING `tryListWorkspaces`
  returning folders matching the seeded lib's `repos` — otherwise
  the filter at wizard-state:991 purges the seeded rows. Follow
  RootsSection.spec.svelte.ts pattern (jsdom + mountComponent +
  stubbed fetch).

## Sequencing

Sensei-only change (no core pin needed — `StateEvent` is core
model, already vendored). Release rides the batch patch with the
core companion (core-v0.29.10 pin optional if sensei wants it —
not required; skip pin bump unless needed).

Wait — batch pattern pins core each batch. Pin bump to core-v0.29.10
is harmless (lock update only) and keeps the pattern; do it in the
red commit.
