# Design: leftovers-closeout

## Half 1 — WebKit e2e project: not-applicable

- `app/e2e/playwright.config.ts` defines exactly one project,
  `tauri` (socket mode via `@srsholmes/tauri-playwright`), with the
  stated "No webServer — Vite is not used; app is pre-built by
  globalSetup" design. A `webkit` Playwright project would launch
  the WebKit BROWSER against a dev server this harness does not run.
- The actual WebKit surface — WKWebView inside the Tauri app — is
  exercised by the tauri project and by cold mode
  (`playwright.cold.config.ts`, real built app). `app/e2e/helpers.ts`
  documents the WKWebView reload behaviour the harness works around
  (`navigateTo` via the SvelteKit router), i.e. WebKit behaviour is
  already under test through the only WebKit this app ships in.
- Adding a dead browser project nobody runs would be config theatre,
  not coverage.

## Half 2 — B4 reviewer copies: premise dissolved

Measured 2026-12-13:

- The five agents `/review-slice` names (`sensei:sensei-*-reviewer`)
  exist ONLY as marketplace plugin agents
  (`marketplace/plugins/sensei/agents/`). No copies exist in
  `~/.claude/agents` (1 unrelated file), `sensei/.claude/agents` or
  `sensei-core/.claude/agents`.
- The repo-local agents (adversarial, done-gate-verifier, kavach×2,
  rokkit×2, spec-doc, wrong-gate-hunter — identical tracked sets in
  both repos) are DISTINCT agents: different names, mandates and
  triggers from the plugin five (e.g. local `spec-doc-reviewer` is a
  pre-implementation completeness check; plugin
  `sensei-spec-conformance-auditor` is a post-implementation diff
  audit). Core docs reference the local names extensively — they are
  live workflow, not dead copies.
- The user approved deleting "the local B4 reviewer copies" on the
  issue's premise. The audit shows no such copies exist; deleting
  the distinct locals would destroy live agents beyond that premise.
  They are retained; if the user meant the cross-repo duplicate set,
  that is a fresh precise decision, not this batch.

## Depth review

- Observable acceptance: both halves carry the greps/counts above;
  backlog row struck; #47 closed citing this inventory.
- Baselines measured: 2026-12-13 greps and listings named inline.
- Mutations that must flip either half: a web-mode Playwright entry
  point appearing in the harness (WebKit half becomes real work), or
  a same-name copy of a plugin reviewer appearing under any
  `.claude/agents` (B4 half becomes a deletion). Neither exists.
- Blast radius: docs/issues only. No agent files deleted, no config
  changes.
- Rollback: reopen #47; nothing else changed.
