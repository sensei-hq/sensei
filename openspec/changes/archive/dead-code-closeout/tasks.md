# Tasks: dead-code-closeout

Baselines (2026-12-12): audit in design.md (zero references
verified). Red = app-check/unit must stay green AFTER
deletion (dangling-import check), i.e. deletions are safe
only if references are truly zero.

## 1. Green (deletion is the change; gate is the proof)

- [x] 1.1 Delete `app/src/lib/sparkline.ts` +
  `app/src/lib/components/TabBar.svelte`.
- [x] 1.2 `make app-check` + app unit green.

## 2. Gates, release

- [x] 2.1 `make test-fast` green.
- [x] 2.2 Rides batch PR (core companion:
  `markdown-adapter-flip`); close #41 citing the audit.
