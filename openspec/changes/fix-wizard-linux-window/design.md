# Design: fix-wizard-linux-window

## (A) #11 — Linux workspace window renders the Workspaces list

**Known facts (read from code, 2026-12-10).** `openWorkspaceWindow` creates `new WebviewWindow(label, { url: `/workspace/${workspaceId}`, ... })`. The root `+layout.ts` runs the boot gate on every navigation: `gateTarget(url.pathname, { healthOk: appState.healthOk, setupOk: appState.setupOk })`. `isReachable()` returns true for paths starting with `/workspace/` (singular), and `gateTarget` returns `undefined` (no redirect) before consulting health/setup state. So the gate does not bounce singular `/workspace/{id}` paths — the "gate bounce" hypothesis contradicts the code and is ruled out unless the window's actual pathname differs from the intended one.

**Evidence still missing.** What URL the Linux webview actually loads, and what the app renders at it. Two live hypotheses remain: (1) the bundled app's asset protocol on Linux does not resolve the deep path, so the SPA boots at `/` — the root route then renders/navigates to the Observatory Workspaces list; (2) a startup navigation (`dev-navigate` handler in the root layout, or a "restore last route" step) overrides the initial URL, or the `(workspace)` route's own load fails on Linux and falls back to the list.

**Probe (task 1.1).** An extension of the existing `app/e2e/tests/multi-window.spec.ts` ('Workspace window — chrome' describe block): in the titlebar/sidebar test, after the `[data-component="workspace-sidebar"]` assertion, assert `[data-screen="workspaces"]` is absent (count 0). Same mechanism as the existing tests — `getFirstWorkspaceId()` (`daemonGet('/api/workspaces')`, skip if null) + `navigateToScreen(tauriPage, '/workspace/{id}/overview', ...)`; no new file, no second context (the Tauri harness has a single `tauriPage`). This probe runs against the dev bundle, so it covers hypothesis (2) only — it cannot observe (1), which lives in the prod `asset:` protocol on Linux.

**Branch rule (strict, no guessing).** If the probe FAILS on the dev bundle: the cause is (2) — fix only what the evidence names, re-run green. If the probe PASSES on the dev bundle: the cause is (1), which needs a Linux prod build to verify — task 2.1 is skipped, the evidence is reported on #11 without closing it. macOS behavior is an observation recorded in 1.1's report line, not a gate.

**Diagnosis reads (same task, before the fix).** Root `+page.svelte`/`+page.ts` (what `/` renders or redirects to), `(workspace)/+layout.ts` + `workspace/[id]/+page.ts` loads, the `dev-navigate` duty resolution (`windowDuties`/`goesTo`), and `tauri.conf.json` for Linux-specific values. A Rust config change is permitted only if this reading names the exact key.

## (B) #4 — the banner takes content height, pushing the wizard footer off-screen

**Known facts (read from code, 2026-12-10).** The root `+layout.svelte` renders `{#if banner}<Banner bleed ... />{/if}` above `{@render children()}` with no height reservation: the page is `banner + children` in normal flow, so the full-height wizard shell inherits a reduced viewport height and its footer lands below the fold. The wizard shell (`(config)/+layout.svelte`) is a full-height flex column whose footer is a normal-flow sibling — no `min-h-0`/`overflow` contract with the root.

**Fix shape.** The banner must take height from the content area, not add to the page: root shell becomes a full-height flex column (`h-dvh flex flex-col`), the banner a non-shrinking sibling, `{@render children()}` wrapped in a `min-h-0 flex-1 overflow-hidden` container that each full-height screen fills. Same for every route-group shell: `(config)`, `(health)`, `(observatory)`, `(preferences)`, and `(workspace)/workspace/[id]` layouts each root their full-height shell in `h-screen` (100vh added below the banner — the direct cause of the overflow), each becoming `h-full`. `WizardRail.svelte` needed no change (grid stretch fills its cell, verified by the probe). This is layout-level: shell CSS only in the root layout + five group layouts; no behavior change. The guarantee is structural (every full-height screen inherits it); the layout test proves it with the wizard (Next-button + rail bottoms ≤ 768, selectors named in the spec) plus one health-page exemplar: at `/health?auto=false` (the auto-leave hold, per the `zz-screenshots.spec.ts` convention — otherwise HealthView navigates to `/` once healthy and the exemplar measures the wrong page), the page's scroll container bottom (`.overflow-y-auto`) ≤ 768 — `html, body { overflow: hidden }` makes document `scrollHeight` vacuous, so the invariant is the container bottom inside the viewport; internal containers scroll rather than pushing content out.

## (C) ⌘K hint

The workspace page (`(observatory)/workspaces/+page.svelte:136`) passes `description="⌘K to jump"` to the shared shell. Platform source is decided: `healthState.platform` (the `Platform = 'macos' | 'linux' | 'windows'` type in `health-types.ts`, populated from the daemon health payload) — macOS → `⌘K`, else `Ctrl+K`. No `navigator.platform`, no Tauri `platform()` call: one source, already loaded before the screen renders.

## Non-goals

- No Rust window-config change unless the diagnosis names the exact key.
- No redesign of the wizard or the workspace screen.
- No change to the boot gate (proven not to bounce `/workspace/{id}`).
- No visual test beyond the two exemplars (wizard + health page).
