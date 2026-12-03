<script lang="ts">
  // The Code map's side panel (M17): what `inspect` says about the selection —
  // eyebrow, title, a line on what it is, its numbers as stat cards, its
  // actions, and what to look at. Under a focus it is the focus's own panel.
  import { Button, type StatCardTone } from '@rokkit/ui';
  import { StatCard } from '@sensei/ui';
  import type { Inspection, Tone } from './inspector';

  let {
    data,
    onopen,
    onclear,
  }: {
    data: Inspection;
    onopen: (id: string) => void;
    /** Clear the focus — given only while something is focused. */
    onclear?: () => void;
  } = $props();

  const CARD: Record<Tone, StatCardTone | undefined> = { ink: undefined, danger: 'danger', warning: 'warning', success: 'success', faint: 'muted' };

  const TONE: Record<Tone, string> = {
    ink: 'text-ink',
    danger: 'text-danger',
    warning: 'text-warning',
    success: 'text-success',
    faint: 'text-ink-faint',
  };
</script>

<aside class="flex flex-col gap-3 text-sm" data-testid="codemap-inspector">
  <div class="flex flex-col gap-1">
    <span class="text-xs uppercase tracking-wide text-ink-mute" data-testid="inspector-eyebrow">{data.eyebrow}</span>
    {#if data.title}
      <h4 class="m-0 font-mono text-sm text-ink break-all" data-testid="inspector-title">{data.title}</h4>
    {/if}
    {#if data.sub}<p class="m-0 text-ink-soft">{data.sub}</p>{/if}
  </div>
  {#if data.stats.length}
    <div class="grid grid-cols-2 gap-2">
      {#each data.stats as st (st.label)}
        <StatCard
          label={st.label}
          value={st.value}
          tone={CARD[st.tone]}
          class={String(st.value).length > 9 ? 'col-span-2' : undefined}
          data-testid={`inspector-stat-${st.label}`}
        />
      {/each}
    </div>
  {/if}
  {#if data.open || onclear}
    <div class="flex flex-wrap gap-2">
      {#if data.open}
        <Button size="sm" style="outline" icon="i-solar-folder-open-bold-duotone" label="Open files"
          onclick={() => onopen(data.open!)} data-testid="codemap-open" />
      {/if}
      {#if onclear}
        <Button size="sm" style="ghost" icon="i-solar-close-circle-bold-duotone" label="Clear focus"
          onclick={onclear} data-testid="codemap-clear-focus" />
      {/if}
    </div>
  {/if}
  {#if data.list.length}
    <div class="flex flex-col gap-1">
      {#if data.listLabel}<span class="text-xs uppercase tracking-wide text-ink-mute">{data.listLabel}</span>{/if}
      <ul class="m-0 p-0 list-none flex flex-col gap-1 max-h-80 overflow-auto">
        {#each data.list as item, i (i)}
          <li class="flex items-baseline justify-between gap-2">
            <span class={`break-words ${TONE[item.tone]}`}>{item.text}</span>
            {#if item.value}<span class="font-mono text-ink-mute">{item.value}</span>{/if}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</aside>
