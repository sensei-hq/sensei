# @sensei/ui

Svelte components shared by the sensei desktop app and the dōjō (#293), plus
the setup/health ledger set (#109): `GateRow`, `StatusIndicator`,
`StatusDisc`, `Spinner`, and the `componentStatusView` status→view mapping
with its `Component` / `ComponentStatus` types (`health-types.ts`,
`health-status.ts`).

## Host contract

Components use Tailwind utility classes over the sensei token theme — the
same contract the rest of this package already carries (see `Notice`). A host
shell must provide Tailwind with these theme tokens:

- Colors: `success`, `accent`, `warning`, `ink`, `ink-soft`, `ink-mute`,
  `ink-faint`, `paper`, `paper-edge`
- Fonts: `font-kanji`, `font-display`, `font-mono`

No other host CSS is required; Spinner carries its own `@keyframes`.

## Ledger statuses

`ComponentStatus`: `pending` (dimmed, not reached), `checking`,
`installing`, `ready`, `warn` ("needs you" — configured enough to run
degraded, waiting on the user such as a missing BYOK credential), `failed`
("blocked"). All five render through the one `componentStatusView` mapping,
so the disc, label, and gate numeral always agree within a row.
