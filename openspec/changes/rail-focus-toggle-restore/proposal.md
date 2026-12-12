# Proposal: rail-focus-toggle-restore

## Why

Sensei #42 (wave 3, #139; also UI walk 2): the observatory rail's
All|Focus Toggle was deleted in `763d7479f` because rokkit's
zen-sumi toggle style let the hover/focus rule (specificity (0,5,0))
beat the selected fill (0,3,0) — focusing the chosen segment erased
its own highlight (dark-mode contrast 4.07:1). The deletion left a
stale comment in `observatory-nav.ts` saying the Toggle "is gone"
and an orphaned Focus doc line in `NavOptions`.

**Upstream has fixed it.** The installed `@rokkit/themes` 1.16.1
`dist/zen-sumi/toggle.css` now restates the selected fill for
selected+hover/focus at (0,6,0) — verified in `node_modules`
(2026-12-12). The workaround (no Toggle) can come out.

## What Changes

- `observatory-nav.ts`: `NavOptions` regains `focus?: boolean`
  (default false — existing callers/tests unchanged). In Focus
  mode the Review group, the separator and Settings are dropped;
  anchors, "Needs you" and the Add-ons group stay. The stale
  "is gone" comment is replaced by the restored contract.
- `ObservatorySidebar.svelte`: a rokkit `Toggle` (All|Focus) in
  the header chrome, bound to a local `focus` state passed to
  `buildNavItems` — the pre-removal shape (`763d7479f^`),
  re-pointed at today's options (`{ workspaceCount, addons,
  focus }`, release-toggle `states` still applied after).
- No dependency change: `@rokkit/ui`/`@rokkit/themes` are already
  `^1.16.1`; zen-sumi is active (`app.css` imports it,
  `app.html` sets `data-style="zen-sumi"`).

## Non-goals

- No persistence of the Focus choice (pre-removal behaviour was an
  ephemeral `$state`; restoring exactly that).
- No `rokkit.config.js` `themes:` comment cleanup (separate stale
  note; CSS arrives via `app.css`).
- No e2e rewrite beyond keeping `zz-rail.spec.ts` consistent if it
  asserts the Toggle's absence (check at implementation).

## Acceptance

- `observatory-nav.spec.ts`: `focus: true` drops Review, the
  separator and Settings; default keeps them (existing pins green).
- `ObservatorySidebar.spec.svelte.ts`: the Toggle renders with All
  selected; choosing Focus removes the Review group from the rail.
- No comment in `observatory-nav.ts` still says the Toggle is gone
  or describes the fixed rokkit bug as present-tense.
