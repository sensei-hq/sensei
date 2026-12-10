# Tasks: fix-wizard-linux-window

## 1. Red: probes for both defects

- [x] 1.1 (#11) Extend `app/e2e/tests/multi-window.spec.ts` (existing 'Workspace window — chrome' describe block, existing `getFirstWorkspaceId()` + `navigateToScreen` mechanism — no new file, no second context): after the `[data-component="workspace-sidebar"]` assertion, assert `[data-screen="workspaces"]` is absent (count 0). Run it and record the branch — FAIL means hypothesis (2) (startup/navigation or load; fix in 2.1), PASS means hypothesis (1) (Linux prod asset protocol; skip 2.1 and report the evidence on #11). This is branch-neutral: no pre-assumption that it fails.
- [x] 1.2 (#4) Add `app/e2e/tests/banner-fits-viewport.spec.ts`: set the viewport to 1366×768, force the banner via `tauriPage.evaluate("window.__sensei_state__.appState.configError = 'e2e'")` (the dev-only state hook in `+layout.svelte`, same injection style as `settings-metrics.spec.ts`; `configError` drives `daemonBanner`), then: on `/setup/welcome?force=1` assert `[data-daemon-banner]` visible, `[data-component="stage-nav"] [data-action="next"]` bounding-box bottom ≤ 768, and `[data-testid="rail"]` bottom ≤ 768; on `/health?auto=false` (the auto-leave hold, per the `zz-screenshots.spec.ts` convention — without it HealthView navigates to `/` once healthy and the exemplar would measure the wrong page) assert `[data-daemon-banner]` visible and the page's `.overflow-y-auto` scroll container bottom ≤ 768 (`html, body` is `overflow: hidden`, so document `scrollHeight` is vacuous). Run it and confirm it fails.
- [x] 1.3 (#11 minor) Add a unit assertion on `(observatory)/workspaces/+page.svelte:136` (`description="⌘K to jump"`): with `healthState.platform` set to `linux` and to `windows` the rendered hint is `Ctrl+K to jump`; with `macos` it stays `⌘K to jump`. Confirm the non-macOS cases fail.

## 2. Green: fix the proven causes only

- [x] 2.1 (#11) SKIPPED per the branch rule: 1.1 PASSED on the dev bundle (sidebar renders, `[data-screen="workspaces"]` absent), pointing at hypothesis (1) — the Linux prod asset-protocol deep path, unverifiable without a Linux build. Evidence to be reported on #11; #11 stays open.
- [x] 2.2 (#4) In `app/src/routes/+layout.svelte` make the root shell a full-height flex column with the banner as a non-shrinking sibling and `{@render children()}` inside a `min-h-0 flex-1 overflow-hidden` container; change every route-group shell root `h-screen` → `h-full` — `(config)`, `(health)`, `(observatory)`, `(preferences)`, `(workspace)/workspace/[id]` — so each fills the bounded container instead of adding 100vh below the banner. `WizardRail.svelte` needed no change (grid stretch fills its cell). Run 1.2 green.
- [x] 2.3 (#11 minor) Branch the description on `healthState.platform` in `app/src/routes/(observatory)/workspaces/+page.svelte`. Run 1.3 green.

## 3. Verify and release

- [x] 3.1 Run the full gates (`bun run check`, `bun run test:unit`, `app/e2e/tests/multi-window.spec.ts`, `app/e2e/tests/banner-fits-viewport.spec.ts`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`) and confirm zero failures.
- [ ] 3.2 Merge to `develop`, then PR to `main` and release a patch (`make bump v=patch`, changelog entry, tag + Release workflow, install to `/Applications`, verify `sensei --version` and `sensei doctor`). Human approval required before the merge and before the tag push.
- [ ] 3.3 After the release is verified on the shipped artifact, close #4 on `sensei-hq/sensei`; close #11 only if 1.1 FAILED and 2.1 shipped (if 1.1 PASSED, leave #11 open with the evidence comment). Human approval required before closing.
