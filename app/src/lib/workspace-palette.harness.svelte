<script lang="ts">
  import { commands } from '@rokkit/states';
  import { syncWorkspaceCommands, type WorkspaceCommandSource } from './workspace-palette.js';

  // Mirrors the observatory layout's palette effect exactly: read the list,
  // register its commands, unregister on cleanup.
  let { source, open }: { source: { list: WorkspaceCommandSource[] }; open: (id: string, name: string) => void } = $props();

  $effect(() => {
    const off = syncWorkspaceCommands(commands.registerMany.bind(commands), source.list, open);
    return () => off();
  });
</script>
