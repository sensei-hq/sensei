<script lang="ts">
    import { afterNavigate } from '$app/navigation';
    import RailMenuButton from '$lib/components/RailMenuButton.svelte';
    import { railDrawer } from '$lib/components/rail-drawer.svelte.js';
    import { page } from '$app/state';
    import WorkspaceSidebar from './WorkspaceSidebar.svelte';
    import WorkspaceGlyph from '../../../(observatory)/workspaces/WorkspaceGlyph.svelte';
    import { workspaceIcon } from '../../../(observatory)/workspaces/buckets.js';
    import { apiBase } from '$lib/api.js';
    import { glyphMode } from '$lib/glyphs';
    import { appState } from '$lib/appstate.svelte.js';
    import { MetricsHost, provideMetricsHost } from './metrics/metrics-host.svelte.js';

    let { data, children } = $props();

    // The metrics the Metrics landing and its details share — read once, kept.
    provideMetricsHost(new MetricsHost(() => data.workspaceId));

    // The active section id from /workspace/{id}/{section} — exposed as a stable
    // data-section hook on <main> so e2e + the inspect harness can target any
    // section page by name without depending on per-page markup.
    const section = $derived(page.url.pathname.split('/')[3] ?? 'overview');

    // Resolve the icon the same way the workspace cards do: an image icon (e.g. a
    // repo logo .svg) renders as an <img>, a kanji icon as a glyph, else the 場
    // fallback — never the raw icon value (e.g. "rokkit.svg") shown as text.
    const icon = $derived(
        workspaceIcon(data.workspace ?? { id: data.workspaceId, icon: null }, apiBase(appState.port), glyphMode(appState.config)),
    );
    // Keep an absent FTR as null (honest no-data → "—" in the sidebar), never 0.
    const ftr14d = $derived(data.ftrMetrics?.ftr14d ?? null);
    // A navigation closes the Rail's drawer (#420): left open it would cover the page.
    afterNavigate(() => railDrawer.navigated());
</script>

<div data-component="workspace-shell" class="flex flex-col h-full overflow-hidden bg-paper-soft text-ink">
    <!-- Titlebar / drag region. Left inset (`titlebar-inset`, app.css) clears the
         macOS overlay traffic lights that float top-left, so the workspace name is
         never hidden behind them; with a native title bar it is a normal gutter. `data-tauri-drag-region` is Tauri's drag mechanism; it needs
         the `core:window:allow-start-dragging` capability (granted for workspace-*
         windows in capabilities/default.json) — without it startDragging is denied
         and the window won't move. Tauri's handler walks ancestors (closest) so
         clicking the glyph/name drags too. (No decorative accent stripe: it did
         not aid dragging and read as a stray highlighted top border.) -->
    <div data-component="workspace-titlebar" data-tauri-drag-region class="titlebar-inset h-9 flex items-center gap-2 pr-4 shrink-0">
        <RailMenuButton />
        <WorkspaceGlyph {icon} />
        <span data-component="workspace-name" class="text-sm font-semibold">{data.workspace?.name ?? '…'}</span>
        <span data-component="workspace-window-label" class="text-xs text-ink-faint">· workspace window</span>
    </div>

    <div class="flex flex-1 min-h-0 overflow-hidden">
        <WorkspaceSidebar
            glyphs={glyphMode(appState.config)}
            workspaceId={data.workspaceId}
            {icon}
            name={data.workspace?.name ?? '…'}
            client={data.workspace?.client ?? null}
            {ftr14d}
            ftr14dPrev={data.ftrMetrics?.ftr14dPrev ?? null}
            ftrTrend={data.ftrMetrics?.ftrTrend ?? []}
            sessions7d={data.ftrMetrics?.sessions7d ?? null}
            ftrError={data.ftrError}
            toggleStates={appState.toggleStates}
        />

        <main data-component="workspace-main" data-section={section} class="flex-1 min-w-0 min-h-0 overflow-hidden">
            {@render children()}
        </main>
    </div>
</div>
