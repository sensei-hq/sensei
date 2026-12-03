<script lang="ts">
  // An installed add-on's own screen (relay spec E3): the add-on serves its UI
  // on its loopback URL and this page frames it. What the page shows is decided
  // by `addonView`; this template only renders it.
  import { Notice, EmptyState, ShellScreen } from '@sensei/ui';
  import { page } from '$app/state';
  import { appState } from '$lib/appstate.svelte.js';
  import { addonView } from './addon-page';

  const view = $derived(addonView(page.params.name ?? '', appState.addons, appState.addonsError));
</script>

<ShellScreen
  viewId="observatory.addon"
  mark={view.mark}
  title={view.kind === 'frame' ? view.title : 'Add-on'}
  context="Add-ons"
  search={false}
>
  {#if view.kind === 'frame'}
    <iframe
      data-component="addon-frame"
      title={view.title}
      src={view.url}
      class="h-full w-full border-0 bg-paper"
    ></iframe>
  {:else if view.kind === 'error'}
    <div class="p-6">
      <Notice size="panel" title="Couldn't read the add-ons" detail={view.message} />
    </div>
  {:else}
    <EmptyState
      size="screen"
      kanji={view.mark.kanji}
      title="this add-on is not available"
      description="“{view.name}” is not installed, or its module is off. Installed add-ons appear in the rail."
    />
  {/if}
</ShellScreen>
