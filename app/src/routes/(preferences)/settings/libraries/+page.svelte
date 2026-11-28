<script lang="ts">
    import { railIcon } from "../settings-nav";
  import { ShellScreen } from '@sensei/ui';
  import LibrariesSection from '$lib/components/settings/LibrariesSection.svelte';
</script>

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the section moves in unchanged. -->
<ShellScreen
    viewId="settings.libraries"
    mark={{ kanji: '書', icon: railIcon('/settings/libraries') }}
    title="Libraries"
    context="Settings"
    search={false}
>
    <div class="max-w-[820px] mx-auto px-12 pt-8 pb-16">
      <LibrariesSection />
    </div>
</ShellScreen>
