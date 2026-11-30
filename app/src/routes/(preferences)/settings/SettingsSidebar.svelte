<script lang="ts">
    import { Eyebrow, Rail } from '$lib/components';
    import ScanProgress from '$lib/components/indexer/ScanProgress.svelte';
    import { buildNavItems, resolveActiveHref } from './settings-nav';
    import type { GlyphMode } from '$lib/glyphs';

    interface Props {
        /** Current route, passed from the layout (keeps this component pure). */
        pathname: string;
        /** Kanji or icons (#133); the layout reads it from the preference. */
        glyphs?: GlyphMode;
        /** Release-toggle states; omit until loaded ({} shows everything, #549). */
        toggleStates?: Record<string, boolean>;
    }
    let { pathname, glyphs = 'kanji', toggleStates = {} }: Props = $props();

    const items = $derived(buildNavItems(toggleStates));
    const activeHref = $derived(resolveActiveHref(pathname));
</script>

<Rail component="settings-sidebar" label="Settings" {items} value={activeHref} {glyphs}>
    {#snippet header()}
        <div class="px-2">
            <Eyebrow>Settings</Eyebrow>
        </div>
    {/snippet}
    {#snippet footer()}
        <ScanProgress variant="mini" />
    {/snippet}
</Rail>
