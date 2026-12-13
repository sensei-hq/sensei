# Tasks: rail-focus-toggle-restore

Baselines (2026-12-12): upstream fix verified in installed
@rokkit/themes 1.16.1; `observatory-nav.spec.ts` +
`ObservatorySidebar.spec.svelte.ts` green today (default mode).
Zero-errors: red pins first, then green; gates before PR.

## 1. Red

- [ ] 1.1 `observatory-nav.spec.ts`: `buildNavItems({ focus: true })`
  → groups `["Needs you"]`, no separator, no `/settings`.
- [ ] 1.2 `ObservatorySidebar.spec.svelte.ts`: Toggle renders;
  choosing Focus removes Review from the rail. Run both specs → red.

## 2. Green

- [ ] 2.1 `observatory-nav.ts`: `NavOptions.focus?` (default
  false); Review/separator/Settings under `if (!focus)`; stale
  comment replaced (rokkit 1.16.1 fix cited).
- [ ] 2.2 `ObservatorySidebar.svelte`: `focus` $state + rokkit
  Toggle in the header Eyebrow row; pass `focus` to
  `buildNavItems`. Run 1.1/1.2 green; existing specs unchanged-green.
- [ ] 2.3 `zz-rail.spec.ts`: adjust only if it asserts absence.

## 3. Gates, PR, release

- [ ] 3.1 `make test-fast` + `make app-check` green.
- [ ] 3.2 Rides the batch PR (core companion: `zed-streaming-parse`).
