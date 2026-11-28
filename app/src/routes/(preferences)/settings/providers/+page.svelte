<script lang="ts">
    import { railIcon } from "../settings-nav";
  import { ShellScreen } from '@sensei/ui';
  import ProvidersSection from '$lib/components/settings/ProvidersSection.svelte';
</script>

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the section moves in unchanged. -->
<ShellScreen
    viewId="settings.providers"
    mark={{ kanji: '鍵', icon: railIcon('/settings/providers') }}
    title="Providers"
    context="Settings"
    search={false}
>
    <div class="max-w-[820px] mx-auto px-12 pt-8 pb-16">
      <ProvidersSection />
    </div>
</ShellScreen>
