<script lang="ts">
  import type { Snippet } from 'svelte';
  let { children }: { children: Snippet } = $props();
</script>
<div class="workspace-window h-full min-h-0">{@render children()}</div>
