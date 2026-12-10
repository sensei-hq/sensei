# Proposal: fix-wizard-linux-window

## Why

Two first-run UI defects block users on the platforms the bootstrap effort (#15) targets. On Linux, opening a workspace window shows the Observatory Workspaces list instead of the workspace screen (#11): the window is titled for the workspace but its content is a duplicate of the main window. On Windows at 1366×768, the daemon health banner pushes the setup wizard's footer (Back/Next) below the window, so the user cannot move past Welcome (#4). Both are the same class: the app shell does not hold its layout when a second window or a banner is involved — the exact screens a new Windows/Linux user meets first.

## What Changes

- A diagnosis task first establishes why the Linux workspace window renders the list, choosing between three named hypotheses (asset-protocol deep-path resolution, a root-layout navigation overriding the initial URL, or a boot-gate bounce) with evidence from code plus a Linux-capable repro (unit/integration, not a human screenshot), then fixes the identified cause only.
- The app shell reserves space for the daemon banner instead of letting it push full-height content: at 1366×768 with the banner visible, the wizard footer and the rail's bottom stay inside the viewport. The change is layout-level (root shell / wizard shell), so every full-height screen inherits the same guarantee structurally; the wizard and the health page are the two exemplars the layout test proves.
- This batch ships as a sensei patch after the PR merges to `main` (human approval before the merge and before the tag push), and closes #4 / #11 only after the shipped artifact is verified (human approval before closing; #11 only if the probe proved an in-bundle cause).
- The Workspaces hero shortcut hint reads `Ctrl+K` on Linux/Windows and `⌘K` on macOS (the minor note in #11, same change).

## Capabilities

### New Capabilities

- `wizard-windows`: how the wizard shell and secondary windows behave when the daemon banner shows and when a workspace window opens on any platform.

### Modified Capabilities

- None (fresh OpenSpec root inventory for this concern; `fix-startup-remedies` deferred the app surfaces to this change).

## Impact

- Affected code: `app/src/lib/stores/windows.svelte.ts` (only if the cause lives there), `app/src/routes/+layout.ts` / `boot-gate.ts` (only if the gate is the cause), `app/src/routes/+layout.svelte` + `app/src/routes/(config)/+layout.svelte` (banner space), `app/src/routes/(observatory)/workspaces/+page.svelte` (hint text).
- The `wearOS`/`tauri.conf.json` window config is out of scope unless the diagnosis proves it is the cause — then this change's tasks name the exact key.
- No daemon, bootstrap, or hook behavior changes.
