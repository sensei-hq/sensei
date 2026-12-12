<script lang="ts">
    import Kanji from '$lib/components/Kanji.svelte';
  import { onMount } from 'svelte';
  import { wizardState } from '$lib/wizard-state.svelte.js';
  import { Notice } from '@sensei/ui';
  import { SectionRead } from '$lib/section-read.svelte.js';
  import Switch from '$lib/components/Switch.svelte';

  const read = new SectionRead("Couldn't load libraries");

  const libs = $derived(wizardState.libraries.libs);
  const detectedCount = $derived(libs.length);
  // What sensei HOLDS per the payload (#46) — pages, skills, agents summed
  // over the listed libraries; zero segments omitted.
  const held = $derived.by(() => {
    const pages = libs.reduce((n, l) => n + (l.pageCount ?? 0), 0);
    const skills = libs.reduce((n, l) => n + (l.skillCount ?? 0), 0);
    const agents = libs.reduce((n, l) => n + (l.agentCount ?? 0), 0);
    const parts: string[] = [];
    if (pages > 0) parts.push(`${pages.toLocaleString()} ${pages === 1 ? 'page' : 'pages'}`);
    if (skills > 0) parts.push(`${skills.toLocaleString()} ${skills === 1 ? 'skill' : 'skills'}`);
    if (agents > 0) parts.push(`${agents.toLocaleString()} ${agents === 1 ? 'agent' : 'agents'}`);
    return parts.length > 0 ? `${parts.join(' · ')} held` : 'nothing held yet';
  });

  onMount(() => read.run(() => wizardState.refreshLibraries()));
</script>

<div class="max-w-[820px]">
  <p class="text-sm text-ink-mute leading-normal m-0 mb-6">
    Libraries without their own MCP — sensei indexes docs &amp; code and wraps
    them with its own tools. Anything with a proper MCP (like Postgres or Stripe)
    is managed under Instruments.
  </p>

  {#if read.loading}
    <div data-testid="libraries-loading" class="text-center p-12 bg-paper-mute rounded-lg border border-paper-edge">
      <Kanji char="書" size="inherit" tone="inherit" class="text-4xl text-accent opacity-20 block mb-4" />
      <p class="text-sm text-ink-mute">Loading libraries…</p>
    </div>
  {:else if read.notice}
    <div class="mb-6"><Notice size="panel" {...read.notice} data-testid="libraries-error" /></div>
  {:else if libs.length === 0}
    <div data-testid="libraries-empty" class="text-center p-12 bg-paper-mute rounded-lg border border-paper-edge">
      <Kanji char="書" size="inherit" tone="inherit" class="text-4xl text-accent opacity-20 block mb-4" />
      <p class="text-sm text-ink-mute">No libraries detected yet. Run the scan stage first.</p>
    </div>
  {:else}
    <div class="flex items-center gap-2 mb-6" data-testid="libraries-summary">
      <span class="font-mono py-1 px-2 text-xs text-ink-soft bg-paper-mute border border-paper-edge rounded-sm">
        {detectedCount} detected
      </span>
      <span class="font-mono py-1 px-2 text-xs text-on-success-soft bg-success-soft border border-success rounded-sm">
        {held}
      </span>
    </div>

    <div class="text-xs uppercase tracking-wider text-ink-mute mb-2">
      Detected
    </div>

    <div class="flex flex-col bg-paper-mute border border-paper-edge rounded-md overflow-hidden">
      {#each libs as lib, i (lib.id)}
        <div
          data-testid={`library-row-${lib.id}`}
          data-enabled={lib.enabled}
          class="grid grid-cols-[1fr_auto_auto] gap-3 py-3 px-4 items-center transition-opacity duration-fast"
          class:opacity-45={!lib.enabled}
          class:border-t={i > 0}
          class:border-paper-edge={i > 0}
        >
          <div class="min-w-0">
            <div class="flex items-baseline gap-2">
              <span class="text-sm text-ink font-medium truncate">{lib.name}</span>
              {#if lib.version}
                <span class="font-mono text-xs text-ink-mute bg-paper-mute rounded-sm px-1.5 py-0.5">{lib.version}</span>
              {/if}
              {#if lib.ecosystem}
                <span class="font-mono text-xs text-ink-mute uppercase">{lib.ecosystem}</span>
              {/if}
            </div>
            {#if lib.description}
              <div class="text-xs text-ink-mute mt-0.5 truncate">{lib.description}</div>
            {:else if lib.repos.length > 0}
              <div class="font-mono text-xs text-ink-mute mt-0.5 truncate">
                used by {lib.repos.slice(0, 3).join(', ')}{lib.repos.length > 3 ? ` +${lib.repos.length - 3} more` : ''}
              </div>
            {/if}
          </div>

          <span class="font-mono text-xs text-ink-mute whitespace-nowrap">
            {lib.repoCount} repo{lib.repoCount === 1 ? '' : 's'}
          </span>

          <Switch
            bind:value={lib.enabled}
            label={`Wrap ${lib.name}`}
          />
        </div>
      {/each}
    </div>
  {/if}
</div>
