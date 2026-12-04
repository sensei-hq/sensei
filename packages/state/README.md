# @sensei/state

Domain state shared by the desktop app (`app/`) and the dōjō (`dojo/`). Source only: no build and no
dependencies of its own. Each host aliases it (`svelte.config.js`, `vitest.config.ts`) and compiles it as its
own code.

## What it holds

| Part | Files | What it is |
|------|-------|------------|
| Entity state | `stage.svelte.ts` | `ReactiveStageContext<T>`: rows keyed by `id`, changed by `apply(event)` |
| Event shape | `events.ts` | `StateEvent`: `{action: add\|update\|remove\|set, entity, data}` |
| Stream contract | `source.ts` | `StateStream<E>`, `sseEvents`, `realtimeEvents` |
| SSE socket | `event-manager.ts` | `EventManager`: one socket, parse failures reported to `onError` |
| Results | `result.ts` | `ApiResult`, `ApiError`, `failureReason` |

## The source contract

A state never fetches. It is built with a source, and the page builds the source.

- A source has the reads and writes the state needs, and `events`, a `StateStream<E>`.
- `StateStream<E>` is `(on, onOpen, onFault?) => teardown`. `on` gets every event. `onOpen` runs on every open: the
  first, and each reconnect. A broadcast has no replay, so the state re-reads on each open. `onFault` gets the reason
  the stream went down; a state holds it until the next open and a screen shows it, since stale data is a fault
  (D83).
- The desktop builds streams over the daemon's SSE (`sseEvents`); the dōjō over Supabase realtime
  (`realtimeEvents`).

## Migration order

Domains move into the package in this order. A domain moves when it has a stream and a second plane needs it.

1. **Scan** — the wire shapes, client and stream are here (#496); `ScanState` follows.
2. **Health** — `app/src/lib/health-state.svelte.ts` has a `HealthTransport` seam. Adopt `StateStream`.
3. **Wizard** — depends on health and scan (`app/src/lib/wizard-state.svelte.ts`).
4. **Dōjō domain states** (library, rule packs, delivery, you) — only when a desktop screen shares them.

## Per-screen checklist

- [ ] Each entity is a `ReactiveStageContext<T>`; a composite state owns UI state and `apply(event)`.
- [ ] The state is built with a source injected at construction; the page never fetches.
- [ ] The stream is a `StateStream<E>`; each open re-reads (no replay on a broadcast).
- [ ] Selectors are pure functions in the package with unit specs.
- [ ] State specs drive `apply` with canned events and assert on data, no DOM.
- [ ] A Tauri e2e pins a no-refresh update on the screen.

## Tests

The package has no vitest config. `app/vitest.config.ts` runs its specs (`cd app && bun run test:unit`).
