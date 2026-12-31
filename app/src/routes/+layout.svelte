<script lang="ts">
    import "uno.css";
    import "../app.css";
    import { onMount } from "svelte";
    import { goto } from "$app/navigation";
    import { hasTauri } from "$lib/bootstrap.js";
    import { appState } from "$lib/appstate.svelte.js";
    import { DIAGRAM_VIEW_IDS } from "./(workspace)/workspace/[id]/diagrams/diagrams-nav.js";
    import { healthState } from "$lib/health-state.svelte.js";
    import { daemonHealth } from "$lib/daemon-health.svelte.js";
    import { glyphMode, setGlyphMode } from "$lib/glyphs";
    import { personaList } from "$lib/personas.svelte.js";
    import { Banner, Notice, setStateDefaults, setViewStates } from "@sensei/ui";
    import { daemonBanner } from "$lib/daemon-banner";
    import { windowDuties } from "$lib/window-duties.js";
    import { updater } from "$lib/updater.svelte.js";
    import type { UpdaterProgress } from "$lib/updater-notice.js";
    import { openSettingsWindow } from "$lib/stores/windows.svelte.js";
    import { AlertList } from "@rokkit/ui";
    import { alerts } from "@rokkit/states";
    import { startOpsAlerts, stopOpsAlerts } from "$lib/ops-alerts.js";
    import ScanProgress from "$lib/components/indexer/ScanProgress.svelte";
    import { scanState } from "$lib/scan.js";
    import { jobsState } from "$lib/ops.js";

    let { children } = $props();

    // The glyph preference, for every mark below (#133).
    setGlyphMode(() => glyphMode(appState.config));
    // Every screen's open bands, kept in the daemon's `ui.views` (D87 §4).
    setViewStates({
        get: (id) => appState.viewPanels(id),
        set: (id, next) => appState.setViewPanels(id, next),
        error: () => appState.viewsError,
    });
    // The diagrams' four legacy localStorage toggles become `ui.views`, in every
    // diagram's view id — the old header was one header for all of them (D87 §9).
    // After the config read, not before: `migrateLegacyViews` refuses an unread
    // map, and `loaded` is also true when the read failed.
    $effect(() => {
        if (appState.loaded && !appState.configError) void appState.migrateLegacyViews(DIAGRAM_VIEW_IDS);
    });
    // The global scan footer observes passively from app boot — and
    // re-attaches after a wizard reset() drops the subscription. attach()
    // is idempotent, so the idle → starting → idle transitions settle
    // without looping. The jobs state rides along: the footer reads its
    // queue liveness (top-ups bypass the scan stream), and the Operations
    // page shares the subscription.
    $effect(() => {
        if (scanState.status === "idle") void scanState.attach();
        void jobsState.attach();
    });
    // Every screen's failure names the daemon — the one thing every sensei screen depends on.
    setStateDefaults({
      remedy: "Check that the sensei daemon is running, then retry. Health shows which part is down.",
      service: "the sensei daemon",
    });
    const banner = $derived(daemonBanner(daemonHealth.dbMode, daemonHealth.configError, daemonHealth.down));

    // Which window this is decides what it does beyond its own pages: the
    // global work is the main window's alone (a second copy in Settings opened
    // a second browser tab for one renewal). No Tauri (a browser, a test): main.
    const label = (() => {
        if (!hasTauri()) return "main";
        try {
            return (window as { __TAURI_INTERNALS__?: { metadata?: { currentWebview?: { label?: string } } } })
                .__TAURI_INTERNALS__?.metadata?.currentWebview?.label ?? "main";
        } catch {
            return "main";
        }
    })();
    const duties = windowDuties(label);

    // An identity that needs you pauses sync but not sensei: no screen-covering
    // overlay (user, 2026-10-29). The sidebar footer says so while it lasts, and a
    // NEW need is announced once, in the main window, as a toast that fades —
    // with the way to Settings · Dōjō, where every identity has its action.
    const openIdentities = () => void openSettingsWindow("/settings/dojo");

    // Expose appState + healthState on window for E2E test helpers (dev builds
    // and the e2e-testing build only). Tests inject daemon config via
    // `__sensei_state__.appState.config` and can drive the boot gate via
    // `__sensei_state__.healthState.status` to exercise the boot gate (e.g.
    // the fresh-window workspace gate).
    if ((import.meta.env.DEV || (window as { __SENSEI_E2E__?: boolean }).__SENSEI_E2E__) && typeof window !== "undefined") {
        (window as { __sensei_state__?: unknown }).__sensei_state__ = { appState, healthState };
    }

    // One-shot migration: sweep the legacy `sensei:port` key. It used to
    // hold a runtime port override but is no longer used — the port is a
    // build-time constant. A stale value from a previous session would
    // otherwise be ignored harmlessly, but better to clear it than to
    // leave dead state lying around.
    if (typeof localStorage !== 'undefined') {
        try { localStorage.removeItem('sensei:port'); } catch { /* shim */ }
    }

    // Wire up the Tauri native menu → SvelteKit navigation bridge. The
    // Rust side emits `open-logs` (one specific shortcut) and
    // `dev-navigate` (any view-menu item) events; we just translate them
    // into goto() so the routing guard in the boot gate (routes/+layout.ts) applies the same
    // way as in-app navigation.
    onMount(() => {
        // Watch the daemon's own DB-connection mode so a degraded → recovering
        // window (cold-boot race, self-healing) shows a banner. Cheap when the
        // daemon is healthy: it stops after the first `full` reading.
        daemonHealth.start();

        // Release-toggle states for this window's rail (#549). Every window
        // loads its own copy (like its config); the load is Tauri-guarded and
        // fail-open, so a browser dev session simply keeps full nav.
        void appState.loadToggleStates();
        // The installed add-ons for the rail (relay spec E3), loaded the same way.
        void appState.loadAddons();

        // The identity state: every identity's standing, and — in the main window
        // only — the one automatic re-authorization per renewal window (renewal
        // runs the authorize flow in a browser; see PersonaList).
        //
        // Tauri-only. A browser dev session has no opener plugin, and polling
        // there would report a standing nobody can act on.
        if (!hasTauri()) return () => daemonHealth.stop();
        if (duties.handlesMenu) {
            // Self-update (#83): a staged install routes to /upgrade first;
            // otherwise the throttled launch check runs. The prompt renders
            // under the daemon banner; the menu's Check for Updates arrives
            // as an event below.
            void updater.boot().then((needsUpgrade) => {
                if (needsUpgrade) void goto("/upgrade", { replaceState: true });
                else void updater.checkNow(false);
            });
        }
        if (duties.announcesIdentities) {
            personaList.onAttention = (text) =>
                void alerts.push({ type: "warning", text, timeout: 8000, actions: openSettingsAction });
            // Operations alerts toast through the same list, under the same
            // visibility rule: the main window announces, others stay silent.
            startOpsAlerts((toast) => void alerts.push({ ...toast, actions: openOperationsAction }));
        }
        if (duties.renewsCredentials) {
            personaList.renews = true;
            void personaList.load();
            personaList.start();
        }
        const unlistens: Array<() => void> = [];
        // eslint-disable-next-line @typescript-eslint/no-floating-promises
        import("@tauri-apps/api/event").then(({ listen, emit }) => {
            if (duties.handlesMenu) {
                listen<void>("open-logs", () => {
                    goto("/logs");
                }).then((fn) => unlistens.push(fn));
                listen<void>("open-identities", openIdentities).then((fn) => unlistens.push(fn));
                listen<void>("update-check-requested", () => {
                    void updater.checkNow(true);
                }).then((fn) => unlistens.push(fn));
                listen<UpdaterProgress>("updater-progress", (e) => {
                    updater.applyProgress(e.payload);
                }).then((fn) => unlistens.push(fn));
            }
            // A navigation for another window is that window's to take.
            listen<string>("dev-navigate", (e) => {
                if (duties.goesTo(e.payload.split("?")[0])) goto(e.payload, { replaceState: true });
            }).then((fn) => unlistens.push(fn));
            // Each window holds its own copy of the config: a change saved in
            // one (Settings, say) is re-read by the others.
            appState.onConfigSaved = () => void emit("config-saved", { from: label });
            listen<{ from: string }>("config-saved", (e) => {
                if (e.payload.from !== label) void appState.load();
            }).then((fn) => unlistens.push(fn));
            // The same for the workspace list (#115): a rename or membership
            // change in Settings (its own window) re-reads every window's store.
            appState.onWorkspacesChanged = () => void emit("workspaces-changed", { from: label });
            listen<{ from: string }>("workspaces-changed", (e) => {
                if (e.payload.from !== label) void appState.loadWorkspaces(true);
            }).then((fn) => unlistens.push(fn));
            // The same for identities: the sidebar footer (main) and Settings · Dōjō
            // (settings window) each hold the identity state; a sign-in, an
            // approval or a new default in one is re-read by the other.
            personaList.onChanged = () => void emit("identities-changed", { from: label });
            listen<{ from: string }>("identities-changed", (e) => {
                if (e.payload.from !== label) void personaList.load();
            }).then((fn) => unlistens.push(fn));
        });
        return () => {
            for (const fn of unlistens) fn();
            daemonHealth.stop();
            stopOpsAlerts();
            if (duties.renewsCredentials) {
                personaList.renews = false;
                personaList.stop();
            }
            appState.onConfigSaved = null;
            appState.onWorkspacesChanged = null;
            personaList.onChanged = null;
            personaList.onAttention = null;
        };
    });
</script>

{#snippet openSettingsAction()}
    <button type="button" data-open-identities onclick={openIdentities}>Open Settings</button>
{/snippet}

{#snippet openOperationsAction()}
    <button type="button" data-open-operations onclick={() => goto("/operations")}>Open Operations</button>
{/snippet}

<div class="h-dvh flex flex-col">
    <div class="shrink-0">{#if banner}<Banner bleed {...banner} data-daemon-banner />{/if}</div>
    {#if duties.handlesMenu && updater.notice}
        <div class="shrink-0 px-4 pt-2"><Notice size="inline" expanded {...updater.notice} data-updater-notice /></div>
    {/if}
    {#if duties.announcesIdentities}
        <AlertList position="bottom-right" />
    {/if}
    <div class="min-h-0 flex-1 overflow-hidden">{@render children()}</div>
    <ScanProgress variant="band" />
</div>
