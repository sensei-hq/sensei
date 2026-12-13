# Design: dead-code-closeout

## Audit evidence (2026-12-12)

Dead scan: every non-test file under `app/src` (+ `app/e2e`)
checked for import references from ALL files (specs and
harnesses count as referencers; routes/+error conventions
excluded). Zero-reference survivors:

- `app/src/lib/sparkline.ts` (19 lines) — zero imports
  (`from '...sparkline'` grep empty across src+e2e).
- `app/src/lib/components/TabBar.svelte` (31 lines) — zero
  usages outside itself.

False-positive traps checked and excluded: `logger.ts`,
`mock-contracts.ts`, `test-mount.ts`, fixtures (all referenced
by specs); `playwright*.config.ts` (tooling entrypoints);
`+error.svelte` (SvelteKit convention).

Step 2 evidence: `Switch.svelte` wraps `@rokkit/ui` `Switch`;
`ChartCanvas.svelte` hosts `@rokkit/chart` `PlotState`;
`MetricSparkline.svelte` imports `Plot` from `@rokkit/chart`.
No remaining custom component duplicates a rokkit primitive
(ModalShell/status/metric cards are sensei semantics).

## Change

Delete the two files. Nothing else: no import to update
(zero references is the precondition, re-verified by
app-check + unit suite).

## Close-out

Close sensei #41 citing: wrappers/chart adoption (step 2),
the two deletions (step 3), scan method for reuse.
