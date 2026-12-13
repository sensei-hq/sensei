# Proposal: dead-code-closeout

## Why

Sensei #41 (wave 3, #293 steps 2–3): rokkit-first screens +
dead-code removal, "not evidenced in the app". The 2026-12-12
audit (this batch) evidences both steps:

- **Step 2 (rokkit before custom duplicates) — already done.**
  `Switch.svelte` is a thin wrapper over rokkit `Switch`;
  `ChartCanvas.svelte` is a `@rokkit/chart` PlotState host;
  `MetricSparkline.svelte` renders `@rokkit/chart` `Plot`. The
  remaining customs (Kanji, Eyebrow, Rail, Screen, cards…) are
  sensei design-system components with no rokkit equivalent —
  not duplicates. `segmentsToPlan` exists only in relay (no
  sensei copy), as the issue evidence already noted.
- **Step 3 (dead code) — two leftovers.** Verified zero
  references (imports across all of `app/src` + `app/e2e`,
  specs included): `app/src/lib/sparkline.ts` and
  `app/src/lib/components/TabBar.svelte`.

## What Changes

- Delete `sparkline.ts` and `TabBar.svelte`.
- Record the audit on #41 and close it: step 2 evidenced by
  the wrapper/chart adoptions above; step 3 completed by the
  deletions.

## Non-goals

- No component swaps: `ModalShell`, status dots, metric cards
  are sensei-specific (no rokkit equivalent or different
  semantics); replacing them is a design decision, not
  dead-code work, and is not smuggled into this slice.
- No new dead-code tooling (knip etc.): the scan method is
  recorded on #41 for reuse.

## Acceptance

- Both files deleted; `make app-check` + app unit green (no
  dangling imports).
- Sensei #41 closed citing the audit.
