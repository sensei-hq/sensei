<script lang="ts">
  // packages/ui/StatCard.svelte — sensei's shared stat card: rokkit's card
  // with sensei's sizing. Every direct stat card (the overview blocks, the
  // codemap inspector) renders through it; shell bands cannot — rokkit
  // renders their cards from data — so band screens pass the same sizing via
  // the shell (stat-card-sizing.css) and spans as data (`statSpan`). No
  // auto-span here: span means columns of the parent grid, and only the
  // caller knows its grid. When rokkit ships the size prop (#228), the CSS
  // goes and this passes size.
  import { StatCard as RokkitStatCard, type StatCardProps } from '@rokkit/ui';
  import './stat-card-sizing.css';

  type Props = StatCardProps;

  let { ...rest }: Props = $props();
</script>

<RokkitStatCard {...rest} />
