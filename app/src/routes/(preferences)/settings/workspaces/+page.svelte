<script lang="ts">
    import { railIcon } from "../settings-nav";
  import { onMount } from 'svelte';
  import { ShellScreen } from '@sensei/ui';
  import WorkspacesSection from '$lib/components/settings/WorkspacesSection.svelte';
  import { WorkspacesSectionState } from '$lib/components/settings/workspaces-section-state.svelte.js';
  import { senseiApi } from '$lib/api.js';
  import { appState } from '$lib/appstate.svelte.js';

  // The page owns the state so the header and the search can sit in the
  // screen's fixed header above the list (#271, #293).
  const workspaces = new WorkspacesSectionState(() => appState.notifyWorkspacesChanged());
  const api = senseiApi(appState.port);
  onMount(() => {
    void workspaces.load(api);
  });
</script>

{#snippet filterBand()}
  <div class="py-3 px-7" data-testid="settings-workspaces-header">
    <input
      type="search"
      bind:value={workspaces.query}
      placeholder="Search workspaces or repositories"
      aria-label="Search workspaces or repositories"
      class="w-full text-sm px-3 py-2 rounded-md border border-paper-edge bg-paper-soft text-ink
             placeholder:text-ink-faint outline-none focus:border-ink-mute"
    />
  </div>
{/snippet}

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the search is the filters band (same binding, hook kept); the
     list moves in unchanged. -->
<ShellScreen
  viewId="settings.workspaces"
  mark={{ kanji: '組', icon: railIcon('/settings/workspaces') }}
  title="Workspaces"
  context="Settings"
  search={false}
  filters={filterBand}
>
  <div class="max-w-[820px] mx-auto px-12 pt-4 pb-16" data-testid="settings-workspaces">
    <WorkspacesSection state={workspaces} {api} />
  </div>
</ShellScreen>
