<script lang="ts">
    import { railIcon } from "../settings-nav";
    import { ShellScreen } from '@sensei/ui';
    import InferenceAssignmentsPanel from "../InferenceAssignmentsPanel.svelte";
    import LocalModelsPanel from "../LocalModelsPanel.svelte";
</script>

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the panels move in unchanged. -->
<ShellScreen
    viewId="settings.inference"
    mark={{ kanji: '想', icon: railIcon('/settings/inference') }}
    title="Inference"
    context="Settings"
    search={false}
>
    <div class="max-w-[720px] mx-auto px-12 pt-8 pb-16 flex flex-col gap-5">
        <InferenceAssignmentsPanel />
        <LocalModelsPanel />
    </div>
</ShellScreen>
