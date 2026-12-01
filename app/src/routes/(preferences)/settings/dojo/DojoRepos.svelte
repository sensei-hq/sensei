<script lang="ts">
  // One identity's dōjōs and the repositories each has filed. Presentational:
  // every line is decided in dojo-connection.ts.
  import { Card } from '@rokkit/ui';
  import { Notice } from '@sensei/ui';
  import { Kanji, Switch } from '$lib/components';
  import type { DojoGroup } from './dojo-connection.js';
  import type { ScreenNoticeProps } from './dojo-connection-state.svelte.js';

  let {
    dojos,
    ontoggle,
    electionNotice = null,
    electionsError = null,
    busy = null,
    revision = 0,
  }: {
    dojos: DojoGroup[];
    /** Turn a repository's sync on or off (only rows with a `toggle` offer it). */
    ontoggle?: (key: string, elected: boolean) => void;
    /** What the last change could not do, and why. */
    electionNotice?: ScreenNoticeProps | null;
    /** Why the dōjō's rulings could not be read: no switch can be shown. */
    electionsError?: string | null;
    /** The repository whose change is in flight. */
    busy?: string | null;
    /** Bumped after every change, so a refused one remounts its switch at the ruled value. */
    revision?: number;
  } = $props();
  const DOT = { syncing: 'bg-success', off: 'border border-ink-faint', failing: 'bg-danger' } as const;
</script>

<div class="flex flex-col gap-3">
  {#if electionsError}
    <div data-elections-error>
      <Notice size="panel" tone="fault" title="Couldn’t read which repositories you can change" detail={electionsError}
              remedy="Select this identity again to retry." code="elections" />
    </div>
  {/if}
  {#if electionNotice}
    <div data-election-notice><Notice size="panel" {...electionNotice} /></div>
  {/if}
  {#each dojos as d (d.id)}
    <section data-dojo={d.id} aria-label={d.name}>
      <Card>
        {#snippet header()}
          <div class="flex flex-wrap items-center gap-2.5">
            {#if d.kind !== 'unfiled'}<Kanji char={d.kanji} size="base" tone="accent" />{/if}
            <h3 class="m-0 text-sm font-medium text-ink">{d.name}</h3>
            {#if d.kind !== 'unfiled'}<span class="font-mono text-xs text-ink-mute border border-paper-edge rounded-full px-2">{d.kind}</span>{/if}
            {#if d.count !== null}<span class="ml-auto text-xs text-ink-mute" data-dojo-count>{d.count}</span>{/if}
          </div>
        {/snippet}
        {#if d.isOrg}
          <p class="m-0 mb-2 text-xs text-ink-mute">Sync for this organization's repositories is set by its admin. Everything is on unless they turn it off.</p>
        {/if}
        {#if d.empty}
          <p class="m-0 text-sm text-ink-mute" data-dojo-empty>Nothing in this view.</p>
        {:else if d.repos.length > 0}
          <ul class="m-0 p-0 list-none divide-y divide-paper-edge">
            {#each d.repos as r (r.key)}
              <li data-repository={r.key} data-state={r.state} class="py-2 flex flex-col gap-1">
                <div class="flex items-center gap-3">
                  <span class="text-sm text-ink truncate flex-1 min-w-0">{r.name}</span>
                  <span class="flex items-center gap-1.5 text-xs text-ink-mute whitespace-nowrap">
                    <span aria-hidden="true" class="inline-block w-2 h-2 rounded-full {DOT[r.category]}"></span>{r.status}
                  </span>
                  {#if r.toggle}
                    {@const on = r.toggle.on}
                    <span data-repo-toggle>
                      {#key `${r.key}:${on}:${revision}`}
                        <Switch
                          value={on}
                          label={`Sync ${r.name}`}
                          disabled={busy === r.key}
                          onchange={() => ontoggle?.(r.key, !on)}
                        />
                      {/key}
                    </span>
                  {/if}
                </div>
                {#if r.notice}<Notice size="inline" bare {...r.notice} />{/if}
              </li>
            {/each}
          </ul>
        {/if}
      </Card>
    </section>
  {/each}
</div>
