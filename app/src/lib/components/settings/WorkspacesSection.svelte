<script lang="ts">
  import { Notice, StateView } from '@sensei/ui';
    import Kanji from '$lib/components/Kanji.svelte';
  // Settings · Workspaces (#271). Presentation only: what to list, saving a role or
  // a rename, and the error states live in workspaces-section-state.svelte.ts.
  import { Select } from '@rokkit/ui';
  import { apiBase } from '$lib/api.js';
  import { glyphMode } from '$lib/glyphs';
  import { appState } from '$lib/appstate.svelte.js';
  import { ROLES } from '$lib/setup/types.js';
  import WorkspaceGlyph from '../../../routes/(observatory)/workspaces/WorkspaceGlyph.svelte';
  import { workspaceIcon } from '../../../routes/(observatory)/workspaces/buckets.js';
  import {
    derivedRoles,
    repositoriesOf,
    type WorkspacesApi,
    type WorkspacesSectionState,
    roleOptions,
  } from './workspaces-section-state.svelte.js';

  let { state, api }: { state: WorkspacesSectionState; api: WorkspacesApi } = $props();

  // Membership arm/open state lives on the section state (its `state`
  // prop name here would collide with the `$state` rune).

  // Each role with its mark, kanji or icon (#133), so the picker shows the mark it applies.
  const glyphs = $derived(glyphMode(appState.config));
  const roleItems = $derived(roleOptions(glyphs));
  const roleById = new Map(ROLES.map((r) => [r.id, r]));

  // Load open dōjō suggestions once (#19 2.3). loadProposals guards
  // repeats; on failure proposals stays null and the Notice says why.
  $effect(() => {
    void state.loadProposals(api);
  });
</script>

{#snippet card(workspace: (typeof state.workspaces)[number])}
  {@const repos = repositoriesOf(workspace)}
  <div class="rounded-lg p-4 border border-paper-edge bg-paper-mute" data-testid={`workspace-card-${workspace.id}`}>
    <div class="flex items-center gap-3">
      <div class="w-10 h-10 flex items-center justify-center rounded-full bg-paper-soft border border-paper-edge kanji text-2xl text-accent">
        <WorkspaceGlyph icon={workspaceIcon(workspace, apiBase(appState.port), glyphMode(appState.config))} />
      </div>
      <div class="min-w-0 flex-1">
        <input
          value={workspace.name}
          onchange={(e) => state.rename(api, workspace.id, (e.target as HTMLInputElement).value)}
          aria-label="Workspace name"
          class="display text-xl font-normal bg-transparent border-none outline-none w-full p-0 text-ink"
        />
        <div class="font-mono text-xs text-ink-mute mt-0.5" data-repo-count>
          {repos.length} {repos.length === 1 ? 'repository' : 'repositories'}
        </div>
      </div>
    </div>

    {#if repos.length > 0}
      <div class="grid grid-cols-1 md:grid-cols-2 gap-2 mt-3">
        {#each repos as repo (repo.id)}
          {@const derived = derivedRoles(workspace, repo.id)}
          <div class="flex items-center gap-2 p-2 rounded-md bg-paper-soft border border-paper-edge" data-repo={repo.name}>
            <div class="min-w-0 flex-1">
              <div class="text-sm text-ink truncate">{repo.name}</div>
              <div class="font-mono text-xs text-ink-faint truncate" title={repo.path}>{repo.path}</div>
              {#if derived.length > 0}
                <div class="flex flex-wrap gap-x-2 text-xs text-ink-soft mt-0.5" data-derived-roles={derived.join(' ')} title="Inferred from its packages' manifests">
                  {#each derived as id (id)}
                    {@const role = roleById.get(id)}
                    {#if role}
                      <span><Kanji char={role.kanji} icon={role.icon} size="inherit" tone="inherit" class="text-accent align-[-2px]" /> {role.label}</span>
                    {/if}
                  {/each}
                </div>
              {/if}
            </div>
            <Select
              size="sm"
              items={roleItems}
              value={repo.role ?? ''}
              onchange={(v) => state.setRole(api, repo.id, v as string)}
            />
            {#if state.confirmRemoveId === repo.id}
              <button
                type="button"
                class="text-xs text-red-600 hover:text-red-700 px-1 whitespace-nowrap"
                data-confirm-remove={repo.name}
                onclick={() => {
                  void state.removeRepository(api, workspace.id, repo.id);
                  state.confirmRemoveId = null;
                }}
              >
                Confirm remove
              </button>
            {:else}
              <button
                type="button"
                class="text-xs text-ink-mute hover:text-ink px-1 whitespace-nowrap"
                data-remove-repo={repo.name}
                title="Remove this repository from the workspace (it stays on disk)"
                aria-label={`Remove ${repo.name} from ${workspace.name}`}
                onclick={() => (state.confirmRemoveId = repo.id)}
              >
                Remove
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    <div class="flex flex-wrap items-center gap-2 mt-3">
      <button
        type="button"
        class="text-xs text-ink-soft hover:text-ink"
        data-add-repo-toggle={workspace.id}
        onclick={() => {
          state.addOpenForId = state.addOpenForId === workspace.id ? null : workspace.id;
          if (state.addOpenForId === workspace.id) void state.loadCandidates(api, workspace.id);
        }}
      >
        Add repository
      </button>
      {#if state.addOpenForId === workspace.id}
        {@const cands = state.candidatesFor(workspace.id)}
        <Select
          size="sm"
          items={[
            { label: cands ? 'Choose a repository…' : 'Loading repositories…', value: '' },
            ...(cands ? cands.map((c) => ({ label: c.repo_key ?? c.name, value: c.id })) : []),
          ]}
          value=""
          onchange={(v) => {
            if (v) void state.addRepository(api, workspace.id, v as string);
            state.addOpenForId = null;
          }}
        />
      {/if}
      <button
        type="button"
        class="text-xs text-ink-soft hover:text-ink"
        data-merge-toggle={workspace.id}
        onclick={() => {
          state.mergeForId = state.mergeForId === workspace.id ? null : workspace.id;
          state.mergeArmedId = null;
        }}
      >
        Merge into…
      </button>
      {#if state.mergeForId === workspace.id}
        {@const others = state.workspaces.filter((w) => w.id !== workspace.id)}
        <Select
          size="sm"
          items={[
            { label: 'Choose target…', value: '' },
            ...others.map((w) => ({ label: w.name, value: w.id })),
          ]}
          value={state.mergeTarget[workspace.id] ?? ''}
          onchange={(v) => (state.mergeTarget[workspace.id] = v as string)}
        />
        <button
          type="button"
          class="text-xs {state.mergeArmedId === workspace.id ? 'text-red-600 hover:text-red-700' : 'text-ink-soft hover:text-ink'}"
          data-merge-confirm={workspace.id}
          onclick={() => {
            const target = state.mergeTarget[workspace.id] ?? '';
            if (!target) return;
            if (state.mergeArmedId !== workspace.id) {
              state.mergeArmedId = workspace.id;
            } else {
              void state.mergeInto(api, workspace.id, target);
              state.mergeArmedId = null;
              state.mergeForId = null;
            }
          }}
        >
          {state.mergeArmedId === workspace.id ? 'Confirm merge' : 'Merge'}
        </button>
      {/if}
      <span class="flex items-center gap-2" onfocusin={() => void state.loadWatchRoots(api)}>
        <Select
          size="sm"
          items={[
            {
              label: state.watchRoots ? 'Group under root…' : 'Loading roots…',
              value: '',
            },
            ...(state.watchRoots
              ? state.watchRoots.map((r) => ({ label: r.path, value: r.id }))
              : []),
          ]}
          value={state.groupRootFor(workspace.id)}
          onchange={(v) => (state.groupRootId[workspace.id] = v as string)}
        />
        <label class="text-xs text-ink-soft flex items-center gap-1">
          <input type="checkbox" bind:checked={state.groupCloneMissing} />
          Clone missing
        </label>
        <button
          type="button"
          class="text-xs {state.groupArmedId === workspace.id ? 'text-red-600 hover:text-red-700' : 'text-ink-soft hover:text-ink'}"
          data-group-toggle={workspace.id}
          onclick={() => {
            void state.loadWatchRoots(api);
            if (state.groupArmedId !== workspace.id) {
              state.groupArmedId = workspace.id;
            } else {
              void state.groupTogether(api, workspace);
            }
          }}
        >
          {state.groupArmedId === workspace.id ? 'Confirm grouping' : 'Group together'}
        </button>
      </span>
    </div>
  </div>
{/snippet}

{#if state.loading}
  <StateView status="loading" />
{:else if state.error}
  <StateView status="error" error={state.error} onretry={() => state.load(api)} />
{:else if state.workspaces.length === 0}
  <StateView
    status="empty"
    kanji="組"
    title="No workspaces yet"
    description="Add a folder to watch under Settings · Roots, and its repositories appear here."
  />
{:else}
  {#if state.saveNotice}
    <div class="mb-3"><Notice size="inline" expanded {...state.saveNotice} data-save-error /></div>
  {/if}

  <!-- Dōjō workspace suggestions (#19 2.3): loaded once on mount (see
       the script's $effect); a failed load stays retryable (proposals
       stays null) through the Notice above, never an empty section. -->
  {#if state.teamSuggestion}
    <div
      class="mb-3 flex flex-wrap items-center gap-2 rounded-md border border-paper-edge bg-paper-mute p-3 text-sm"
      data-team-suggestion
    >
      <span>
        Create the <code class="font-mono">{state.teamSuggestion.suggested_slug}</code> team in
        <span class="font-mono">{state.teamSuggestion.org}</span> to match this workspace?
      </span>
      <a
        class="text-accent hover:underline"
        href={state.teamSuggestion.url}
        target="_blank"
        rel="noreferrer"
      >
        Open GitHub
      </a>
      <button
        type="button"
        class="text-xs text-ink-soft hover:text-ink"
        onclick={() => (state.teamSuggestion = null)}
      >
        Dismiss
      </button>
    </div>
  {/if}

  {#if state.proposals && state.proposals.length > 0}
    <div class="mb-4 flex flex-col gap-2" data-proposals>
      <h3 class="text-sm font-medium text-ink">Suggested workspaces</h3>
      <p class="text-sm text-ink-mute leading-normal">
        The dōjō noticed repositories you work across together. Accepting creates the workspace
        and links the ones on this machine; dismissing a suggestion never offers it again.
      </p>
      {#each state.proposals as proposal (proposal.id)}
        <div
          class="rounded-md border border-paper-edge bg-paper-soft p-3"
          data-proposal={proposal.id}
        >
          <div class="text-sm font-medium text-ink">
            {proposal.owner}
            <span class="text-ink-faint font-normal">({proposal.provider})</span>
          </div>
          <ul class="mt-1 flex flex-wrap gap-1">
            {#each proposal.repo_keys as key}
              <li class="rounded bg-paper-mute px-1.5 py-0.5 font-mono text-xs text-ink-soft">
                {key}
              </li>
            {/each}
          </ul>
          <div class="mt-1 text-xs text-ink-faint">
            Active in {proposal.active_repos}
            {proposal.active_repos === 1 ? 'repository' : 'repositories'}{#if proposal.last_activity_at}
              · last activity {proposal.last_activity_at.slice(0, 10)}{/if}
          </div>
          <div class="mt-2 flex flex-wrap items-center gap-2">
            <input
              value={state.proposalNames[proposal.id] ?? proposal.owner}
              onchange={(e) =>
                (state.proposalNames[proposal.id] = (e.target as HTMLInputElement).value)}
              aria-label="Workspace name"
              class="rounded border border-paper-edge bg-paper px-2 py-1 text-sm text-ink"
            />
            <button
              type="button"
              class="text-xs text-accent hover:underline"
              data-proposal-accept={proposal.id}
              onclick={() => void state.acceptProposal(api, proposal)}
            >
              Accept
            </button>
            <button
              type="button"
              class="text-xs text-ink-soft hover:text-ink"
              data-proposal-dismiss={proposal.id}
              onclick={() => void state.dismissProposal(api, proposal)}
            >
              Dismiss
            </button>
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <p class="text-sm text-ink-mute leading-normal mt-0 mb-4">
    A workspace's repositories are its git checkouts and subtrees. Set each one's role; it is saved
    as you choose it. Remove a repository, add one from the candidates, or merge this workspace
    into another from its card — removals keep the checkout on disk.
  </p>

  {#if state.placed.length === 0 && state.query.trim() !== ''}
    <p class="text-sm text-ink-soft" data-no-match>No workspace or repository matches “{state.query}”.</p>
  {/if}
  <div class="flex flex-col gap-3" data-placed>
    {#each state.placed as workspace (workspace.id)}
      {@render card(workspace)}
    {/each}
  </div>

  {#if state.unplaced.length > 0}
    <details class="mt-8" data-unplaced>
      <summary class="text-sm text-ink-mute cursor-pointer">
        {state.unplaced.length}
        {state.unplaced.length === 1 ? 'workspace has' : 'workspaces have'} no repository on this machine
      </summary>
      <p class="text-xs text-ink-soft mt-2 mb-3 leading-normal">
        Their checkouts were removed or never scanned here. Their history stays; repository metrics
        need a git checkout, so they have none until one is added.
      </p>
      <div class="flex flex-col gap-3">
        {#each state.unplaced as workspace (workspace.id)}
          {@render card(workspace)}
        {/each}
      </div>
    </details>
  {/if}
{/if}
