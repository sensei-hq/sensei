<script lang="ts">
    import { railIcon } from "../observatory-nav";
    import { untrack } from "svelte";
    import { appState } from "$lib/appstate.svelte.js";
    import { senseiApi } from "$lib/api.js";
    import { ShellScreen } from '@sensei/ui';
    import { GroundingState } from "$lib/grounding.svelte.js";

    let { data } = $props();

    // Presentation only: the workspace list read is the loader's
    // (+page.ts); the state owns the selection and the pack read, and
    // every failure it shows is that read's error (#288 pattern).
    const api = senseiApi(appState.port);
    const state = new GroundingState();
    state.setRead(untrack(() => data.workspaces));
    $effect(() => {
        if (state.selectedId) void state.loadPack(api);
    });
</script>

<ShellScreen
    viewId="observatory.grounding"
    mark={{ kanji: '根', icon: railIcon('/grounding') }}
    title="Grounding"
    context="What grounds this session"
    search={false}
>
    <div class="max-w-[960px] mx-auto px-12 pt-8 pb-16">
        <p class="text-sm text-ink-soft m-0 mb-6">
            The exact pack a freshly started or freshly compacted session is grounded on —
            guardrails, workflow state, latest memory, and known tooling — for the selected
            workspace, composed by the daemon in one read.
        </p>

        {#if state.listError}
            <p class="p-5 border border-paper-edge rounded-lg bg-paper-soft text-sm mb-6">
                Could not list workspaces: {state.listError}
            </p>
        {:else if state.workspaces.length > 0}
            <label class="flex items-center gap-3 text-sm mb-6">
                <span class="font-medium">Workspace</span>
                <select
                    class="px-3.5 py-2 border border-paper-edge rounded-md bg-paper-mute text-ink text-sm outline-none"
                    bind:value={state.selectedId}
                >
                    {#each state.workspaces as ws (ws.id)}
                        <option value={ws.id}>{ws.name}</option>
                    {/each}
                </select>
            </label>
        {/if}

        {#if state.loading}
            <p class="text-sm text-ink-soft">Reading grounding pack…</p>
        {:else if state.pack?.error}
            <p class="p-5 border border-paper-edge rounded-lg bg-paper-soft text-sm">
                Could not read the grounding pack: {state.pack.error}
            </p>
        {:else if state.pack}
            {#each state.pack.sections as section (section.title)}
                <section class="p-5 border border-paper-edge rounded-lg bg-paper-soft mb-6">
                    {#if section.title}
                        <h2 class="text-sm font-medium text-ink m-0 mb-3">{section.title}</h2>
                    {/if}
                    <pre class="text-sm text-ink m-0 whitespace-pre-wrap">{section.body}</pre>
                </section>
            {/each}
        {/if}
    </div>
</ShellScreen>
