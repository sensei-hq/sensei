# Design: rail-focus-toggle-restore

## Evidence the upstream fix is real (verified 2026-12-12)

`app/node_modules/@rokkit/themes/dist/zen-sumi/toggle.css` (1.16.1):

- Base selected rule: `[data-toggle-option][data-selected='true']`
  at (0,3,0) — vermillion fill, `color: var(--on-primary)`.
- Hover/focus rule at (0,5,0) — `paper-mute` bg.
- NEW override, selected AND hovered/focused at (0,6,0), restating
  the fill (slightly shifted via `oklch(from var(--primary) ...)`)
  with a comment naming this exact bug and the 4.07:1 dark-mode
  contrast. Selection wins again; hover still reads.

The app loads zen-sumi today (`app.css:29` imports
`@rokkit/themes/zen-sumi.css`; `app.html:13` sets
`data-style="zen-sumi"`), so the fix is live with no dep change.

## Nav data (`observatory-nav.ts`)

- `NavOptions.focus?: boolean` — the orphaned doc line at :49
  ("Focus mode collapses the rail…") moves onto the field.
- `buildNavItems({ workspaceCount, addons = [], focus = false },
  states)`: the Review group + separator + Settings block (today
  an unconditional block) is wrapped in `if (!focus)`.
  Add-ons group is NOT inside that block (it sits between
  "Needs you" and Review) and stays in Focus — Focus drops
  exactly what the surviving doc at :74 promises: Review group,
  separator, Preferences/Settings.
- `filterNavByModule(entries, states)` still applies last;
  release toggles compose with Focus unchanged.
- Comment at :79-83 replaced: the Toggle is restored; the rokkit
  bug it was removed for is fixed upstream in 1.16.1 (selected+
  hover/focus restated at (0,6,0)).

## Sidebar chrome (`ObservatorySidebar.svelte`)

Pre-removal shape (`763d7479f^`), adapted to today's Rail/header
snippet:

```svelte
// script
import { Toggle } from '@rokkit/ui';
let focus = $state(false);
const RAIL_MODES = [
  { label: 'All', value: false },
  { label: 'Focus', value: true },
];
const items = $derived(buildNavItems({ workspaceCount, addons, focus }, toggleStates));

// header snippet
<div class="flex items-center gap-2 px-2">
  <Eyebrow>Observatory</Eyebrow>
  <span class="flex-1"></span>
  <Toggle options={RAIL_MODES} bind:value={focus} size="sm" />
</div>
```

Placement rationale (from the pre-removal comment, still true):
the Toggle lives in the header chrome, NOT inside a List group
header — rokkit disables non-collapsible group headers, so a
Toggle there is inert.

`Toggle` bindable `value` confirmed in 1.16.1 types
(`Component<…, "value">`). No persistence: `focus` resets on
remount, exactly as before removal.

## Tests

- `observatory-nav.spec.ts` (exists): add focus pins —
  `buildNavItems({ focus: true })` yields group texts
  `["Needs you"]` only (no addons), no separator entry, no
  `/settings` href; `flatten` contains no Review hrefs.
  Existing default-entries test (:28) stays green.
- `ObservatorySidebar.spec.svelte.ts` (exists): mount (pattern
  at :12-20); assert an "All"/"Focus" toggle exists; click the
  Focus option, `flushSync()`, assert "Review" leaves the DOM
  while "Needs you" stays. Existing all-entries test stays green
  (default = All).
- `zz-rail.spec.ts` (e2e): check whether it asserts Toggle
  absence; update only if so (e2e is not in the unit gate).

## Risks

- Rokkit Toggle in jsdom: if its click handling needs layout APIs
  jsdom lacks, the sidebar pin degrades to rendering-only + nav
  spec carries the behaviour. Decide at red time, honestly.
