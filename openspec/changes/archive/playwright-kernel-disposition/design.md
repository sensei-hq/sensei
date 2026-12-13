# Design: playwright-kernel-disposition

## Audit inventory (measured 2026-12-13)

- `grep -rn "kernel" app/e2e` — zero hits. No kernel module, type or
  comment exists; there is no surface a #583 defect could attach to.
- Live harness shape: `app/e2e/playwright.config.ts` (tauri project,
  socket mode via `@srsholmes/tauri-playwright`), plus
  `playwright.cold.config.ts` and `playwright.inspect.config.ts`,
  each with its globalSetup/globalTeardown pair; the cold/inspect
  setups are referenced by their configs, specs and Makefile targets
  (`test:e2e:cold`, `app-e2e-build`) — not orphaned.
- 87 `*.spec.ts` files under `app/e2e/` (tests/, tests-cold/, lib/).
- `app/package.json` scripts: `test:e2e` (tauri project) and the cold
  variant are wired. E2E needs a built Tauri app and IPC socket, so
  it runs via Makefile targets, not CI — unchanged by this audit.
- `repos.toml` (split record) assigns `app/` to sensei; core holds
  no Playwright harness, so no second copy can contradict this.

## Verdict

**Undescribable.** The pre-split defect named "Playwright kernel"
has no referent in the surviving harness: nothing called a kernel
exists to be defective, and the harness that does exist is coherent
(configs ↔ setups ↔ specs ↔ scripts all cross-reference). If a future
e2e failure appears it will be filed against the harness that exists,
with a reproduction — which is the correct shape #583 never got.

## Depth review

- Observable acceptance: the inventory above is reproducible by the
  greps named; backlog row struck with the verdict; #48 closed
  citing this design.
- Baseline measured: the greps and counts above, run against the
  tree at audit time.
- Mutation that must flip the verdict: any `kernel` referent found
  in `app/e2e` (module, fixture, config) — then the defect is
  described against it and filed precisely instead. None exists.
- Blast radius: docs-only (this spec, backlog row). No harness,
  config or test changes.
- Rollback: revert the docs commit; #48 reopens by `gh issue reopen`.
