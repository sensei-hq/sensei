<script lang="ts">
    import { Toggle } from '@rokkit/ui';
    import { Eyebrow, Rail, Wordmark } from '$lib/components';
    import ScanProgress from '$lib/components/indexer/ScanProgress.svelte';
    import { buildNavItems, resolveActiveHref } from './observatory-nav';
    import { LOCAL_OVERRIDES_KEY } from '$lib/toggles';
    import type { GlyphMode } from '$lib/glyphs';
    import type { AddonNav } from '$lib/api';

    interface Props {
        /** Daemon port, shown in the footer. */
        port: number;
        /** Current route, passed from the layout (keeps this component pure). */
        pathname: string;
        /** Cached workspace count for the Workspaces badge; omit until loaded. */
        workspaceCount?: number;
        /** Kanji or icons (#133); the layout reads it from the preference. */
        glyphs?: GlyphMode;
        /** What needs you, in one sentence (PersonaList.attentionLine), or null. */
        attention?: string | null;
        /** Where that is handled — Settings · Dōjō. */
        onAttention?: () => void;
        /** Release-toggle states; omit until loaded ({} shows everything, #549). */
        toggleStates?: Record<string, boolean>;
        /** Locally overridden module ids; non-empty badges the footer (#549). */
        localOverrides?: string[];
        /** Installed add-ons with a UI (relay spec E3); omit until loaded. */
        addons?: AddonNav[];
    }
    let { port, pathname, workspaceCount, glyphs = 'kanji', attention = null, onAttention, toggleStates = {}, localOverrides = [], addons = [] }: Props = $props();

    // All|Focus segmented control (#42): Focus collapses the rail to
    // anchors + "Needs you". Ephemeral by design (pre-removal behaviour);
    // lives in the header chrome, never inside a List group header —
    // rokkit disables non-collapsible group headers, so a Toggle there
    // would be inert.
    let focus = $state(false);
    const RAIL_MODES = [
        { label: 'All', value: false },
        { label: 'Focus', value: true },
    ];

    const items = $derived(buildNavItems({ workspaceCount, addons, focus }, toggleStates));
    const activeHref = $derived(resolveActiveHref(pathname));
</script>

<Rail component="observatory-sidebar" label="Observatory" {items} value={activeHref} {glyphs}>
    {#snippet header()}
        <div class="px-1">
            <Wordmark />
        </div>
        <div class="flex items-center gap-2 px-2">
            <Eyebrow>Observatory</Eyebrow>
            <span class="flex-1"></span>
            <Toggle options={RAIL_MODES} bind:value={focus} size="sm" />
        </div>
    {/snippet}
    {#snippet footer()}
        <ScanProgress variant="mini" />
        {#if attention}
            <button
                type="button"
                data-attention
                class="flex items-start gap-2 w-full text-left text-xs leading-snug text-warning bg-transparent border-0 p-1 rounded-sm cursor-pointer hover:bg-paper-mute"
                onclick={() => onAttention?.()}
            >
                <span class="mt-1 w-1.5 h-1.5 shrink-0 rounded-full bg-warning" aria-hidden="true"></span>
                <span>{attention}</span>
            </button>
        {/if}
        <div class="border-t border-paper-edge pt-2 text-xs leading-relaxed">
            <span class="font-mono text-ink-soft">daemon · running</span><br />
            <span class="font-mono text-ink-faint">port {port}</span>
            {#if localOverrides.length > 0}
                <br /><span
                    data-toggles-modified
                    class="font-mono text-warning"
                    title={`local override active (${LOCAL_OVERRIDES_KEY}): ${localOverrides.join(', ')}`}
                >modified toggles</span>
            {/if}
        </div>
    {/snippet}
</Rail>
