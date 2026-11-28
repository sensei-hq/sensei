<script lang="ts">
    import { railIcon } from "../settings-nav";
  import { ShellScreen } from '@sensei/ui';
  import InstrumentsSection from '$lib/components/settings/InstrumentsSection.svelte';
</script>

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the section moves in unchanged. -->
<ShellScreen
    viewId="settings.instruments"
    mark={{ kanji: '器', icon: railIcon('/settings/instruments') }}
    title="Instruments"
    context="Settings"
    search={false}
>
    <div class="max-w-[820px] mx-auto px-12 pt-8 pb-16">
      <InstrumentsSection />
    </div>
</ShellScreen>
