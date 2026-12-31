<script lang="ts">
    import { Notice } from '@sensei/ui';
    import { Kanji } from '$lib/components';
    import { ShellScreen } from '@sensei/ui';
    import { KANJI_ICONS } from '$lib/glyph-vocabulary';
    import { Button, Select } from '@rokkit/ui';
    import { untrack } from 'svelte';
    import { appState } from '$lib/appstate.svelte.js';
    import { senseiApi } from '$lib/api.js';
    import { page } from '$app/state';
    import {
        BindingAction,
        confirmedChip,
        inferredChip,
        resolveBinding,
        type ConfirmedBinding,
        type InferredBinding,
    } from './about-binding-state.svelte.js';
    import {
        MATURITY_OPTIONS,
        WorkspaceMetadataForm,
        saveStatusLabel,
        type EditableWorkspace,
    } from './about-metadata-state.svelte.js';
    import { AboutReads } from './about-reads-state.svelte.js';
    import { WorkflowSectionState } from './about-workflow-state.svelte.js';

    let { data } = $props();
    let p = $derived(data.workspace);
    const workspaceId = $derived(page.params.id ?? '');

    // The two reads the page draws, seeded from the loader's answer, with a
    // Retry for each that fails. Re-created on navigation, so a Retry still in
    // flight never lands on the next workspace.
    const reads = $derived(new AboutReads(data, () => senseiApi(appState.port), workspaceId));

    // The resolved workflow config (#76): ACP overrides from this
    // workspace's preferred_acp over globals over defaults, seeded
    // from the loader's read with its own Retry.
    const workflowState = new WorkflowSectionState();
    workflowState.seed(untrack(() => data.workflow));

    // R3 workspace→Dōjō binding. The view model (confirmed | inferred | empty) is
    // resolved in the state module; the confirm action + its client-side
    // confirmed override live in `BindingAction` so this stays a template.
    const bindAction = new BindingAction();
    const binding = $derived(
        resolveBinding(p, reads.binding.suggestion, reads.binding.memberships, reads.binding.bindingError),
    );
    // A successful confirm swaps the inferred row for the confirmed view
    // client-side (the loaded data is stale until the next navigation).
    const bindingView = $derived(bindAction.confirmed ?? binding);

    async function confirmBinding(inferred: InferredBinding) {
        await bindAction.confirm(senseiApi(appState.port), workspaceId, inferred);
    }

    // Editable identity metadata (status/client/goal/description). The form
    // model + save controller live in the state module so this stays a
    // template. Auto-saves on change with an idle/saving/saved/error status,
    // mirroring the settings-general form. `persist` fires only from the field
    // handlers (never during hydrate), so no "initial load" guard is needed.
    const form = new WorkspaceMetadataForm();
    // Mutable copy of the readonly enum list for rokkit Select's `items` prop.
    const maturityItems = [...MATURITY_OPTIONS];
    let saveTimer: ReturnType<typeof setTimeout> | null = null;

    // Re-seed the form whenever a fresh workspace loads.
    $effect(() => {
        if (p) form.hydrate(p as EditableWorkspace);
    });

    async function persist() {
        if (!workspaceId) return;
        if (saveTimer) {
            clearTimeout(saveTimer);
            saveTimer = null;
        }
        const ok = await form.save(senseiApi(appState.port), workspaceId);
        if (ok) {
            saveTimer = setTimeout(() => {
                if (form.saveStatus === 'saved') form.saveStatus = 'idle';
            }, 1500);
        }
    }
</script>

{#snippet bindingChip(bg: string, text: string, label: string, state: string)}
    <span
        class="font-mono text-xs px-2 py-0.5 rounded-full {bg} {text}"
        data-binding-state={state}
    >{label}</span>
{/snippet}

{#snippet confirmedRow(b: ConfirmedBinding)}
    <div class="flex items-center gap-3 border border-paper-edge rounded-lg bg-paper-soft p-4">
        <Kanji char={b.kanji} size="xl" tone="accent" />
        <div class="flex-1 min-w-0">
            <div class="font-mono text-xs text-ink-soft truncate">{b.tenantKey}</div>
            <div class="font-mono text-xs text-ink-soft truncate mt-0.5">{b.dojoUrl}</div>
        </div>
        {@render bindingChip(confirmedChip().bg, confirmedChip().text, confirmedChip().label, 'confirmed')}
    </div>
{/snippet}

{#snippet inferredRow(b: InferredBinding)}
    <div class="flex items-center gap-3 border border-paper-edge rounded-lg bg-paper-soft p-4">
        <Kanji char={b.kanji} size="xl" tone="muted" />
        <div class="flex-1 min-w-0">
            <div class="text-sm text-ink truncate">matched org · {b.matchedSlug}</div>
            <div class="font-mono text-xs text-ink-soft truncate mt-0.5">{b.tenantKey}</div>
        </div>
        {@render bindingChip(inferredChip().bg, inferredChip().text, inferredChip().label, 'inferred')}
        <Button
            variant="primary"
            size="sm"
            data-testid="binding-confirm"
            disabled={bindAction.pending}
            onclick={() => confirmBinding(b)}
        >{bindAction.pending ? 'Confirming…' : 'Confirm'}</Button>
    </div>
{/snippet}

<!-- On the ScreenShell (D87 §9): the workspace name/goal are the shell's
     title/description; the mark is new (the rail's own About entry — the old
     header had none and the shell needs one); the form moves in unchanged. -->
<ShellScreen
    viewId="workspace.about"
    mark={{ kanji: '情', icon: KANJI_ICONS['情'] }}
    title={p?.name ?? '—'}
    description={p?.goal ?? p?.vision ?? undefined}
    search={false}
>
    <div class="px-6 py-6 max-w-[600px]">
        <section
            class="px-7 py-7 bg-paper-mute border border-paper-edge rounded-lg"
            data-testid="workspace-metadata"
        >
            <div class="flex items-baseline justify-between mb-4">
                <h3 class="text-base m-0">Identity</h3>
                <span
                    class="text-xs"
                    class:text-ink-soft={form.saveStatus === 'idle'}
                    class:text-ink-mute={form.saveStatus === 'saving'}
                    class:text-success={form.saveStatus === 'saved'}
                    class:text-warning={form.saveStatus === 'error'}
                    data-testid="metadata-save-status"
                >{saveStatusLabel(form.saveStatus, form.saveError)}</span>
            </div>

            <div class="flex flex-col divide-y divide-paper-edge">
                <div class="grid grid-cols-[1fr_auto] gap-6 items-center py-3">
                    <div>
                        <div class="text-sm text-ink">Status</div>
                        <div class="text-xs text-ink-soft mt-0.5">
                            Lifecycle stage — from discovery through to archived.
                        </div>
                    </div>
                    <div data-testid="metadata-maturity" class="min-w-[140px]">
                        <Select
                            class="text-xs"
                            items={maturityItems}
                            value={form.maturity}
                            disabled={!p}
                            onchange={(v) => {
                                form.maturity = v as string;
                                void persist();
                            }}
                        />
                    </div>
                </div>

                <div class="grid grid-cols-[1fr_auto] gap-6 items-center py-3">
                    <div>
                        <div class="text-sm text-ink">Client</div>
                        <div class="text-xs text-ink-soft mt-0.5">
                            Who this work is for. Optional.
                        </div>
                    </div>
                    <input
                        type="text"
                        class="w-[220px] px-3 py-2 text-sm border border-paper-edge rounded-md bg-paper-soft text-ink outline-none text-right"
                        data-testid="metadata-client"
                        disabled={!p}
                        value={form.client}
                        oninput={(e) => {
                            form.client = e.currentTarget.value;
                            void persist();
                        }}
                        placeholder="client / organisation"
                    />
                </div>

                <div class="grid grid-cols-[1fr_auto] gap-6 items-start py-3">
                    <div>
                        <div class="text-sm text-ink">Goal</div>
                        <div class="text-xs text-ink-soft mt-0.5">
                            What this workspace is for — its purpose in a line or two.
                        </div>
                    </div>
                    <textarea
                        rows="2"
                        class="w-[260px] px-3 py-2 text-sm border border-paper-edge rounded-md bg-paper-soft text-ink outline-none resize-y"
                        data-testid="metadata-goal"
                        disabled={!p}
                        value={form.goal}
                        oninput={(e) => {
                            form.goal = e.currentTarget.value;
                            void persist();
                        }}
                        placeholder="short goal or purpose"
                    ></textarea>
                </div>

                <div class="grid grid-cols-[1fr_auto] gap-6 items-start py-3">
                    <div>
                        <div class="text-sm text-ink">Description</div>
                        <div class="text-xs text-ink-soft mt-0.5">
                            A fuller description of the workspace. Optional.
                        </div>
                    </div>
                    <textarea
                        rows="3"
                        class="w-[260px] px-3 py-2 text-sm border border-paper-edge rounded-md bg-paper-soft text-ink outline-none resize-y"
                        data-testid="metadata-description"
                        disabled={!p}
                        value={form.description}
                        oninput={(e) => {
                            form.description = e.currentTarget.value;
                            void persist();
                        }}
                        placeholder="describe this workspace"
                    ></textarea>
                </div>
            </div>
        </section>

        <section class="mt-5" data-testid="workspace-bindings">
            <h3 class="text-xs font-semibold text-ink-soft m-0 mb-2 uppercase tracking-wide">
                Bindings
            </h3>
            <p class="text-xs text-ink-soft leading-normal mb-3">
                A default is inferred from each git remote and confirmed at first
                scan — never silently.
            </p>
            {#if bindingView.state === 'confirmed'}
                {@render confirmedRow(bindingView)}
            {:else if bindingView.state === 'inferred'}
                {@render inferredRow(bindingView)}
                {#if bindAction.notice}
                    <div class="mt-2"><Notice size="inline" bare expanded {...bindAction.notice} data-binding-error /></div>
                {/if}
            {:else if bindingView.state === 'error'}
                <Notice size="inline" bare expanded {...reads.bindingNotice(bindingView)!} data-binding-load-error />
            {:else}
                <p class="text-sm text-ink-faint m-0">
                    no dōjō binding — this workspace's findings stay local.
                </p>
            {/if}
        </section>

        <section class="mt-5">
            <h3 class="text-xs font-semibold text-ink-soft m-0 mb-2 uppercase tracking-wide">
                Repos{reads.repos.reposError ? '' : ` (${reads.repos.repos.length})`}
            </h3>
            {#if reads.reposNotice}
                <Notice size="inline" bare expanded {...reads.reposNotice} data-repos-error />
            {/if}
            <ul class="list-none m-0 p-0">
                {#each reads.repos.repos as repo (repo.id)}
                    <li class="repo-row flex gap-3 py-1.5 text-sm border-b border-paper-edge">
                        <span class="font-semibold">{repo.name}</span>
                        <span class="opacity-50 text-xs font-mono overflow-hidden text-ellipsis">{repo.path}</span>
                    </li>
                {/each}
            </ul>
        </section>

        <section class="mt-5">
            <h3 class="text-xs font-semibold text-ink-soft m-0 mb-2 uppercase tracking-wide">
                Workflow
            </h3>
            {#if workflowState.notice}
                <Notice size="inline" bare expanded {...workflowState.notice} />
                <Button
                    class="mt-2"
                    onclick={() => void workflowState.reload(senseiApi(appState.port), workspaceId)}
                >
                    Retry
                </Button>
            {:else if workflowState.config}
                <p class="text-sm text-ink-soft m-0 mb-2">
                    ACP overrides: {workflowState.config.acp ?? 'none — global defaults'}
                </p>
                <dl class="m-0 text-sm">
                    <div class="flex gap-3 py-1.5 border-b border-paper-edge">
                        <dt class="font-semibold shrink-0">Issue tool</dt>
                        <dd class="m-0">{workflowState.config.issue_tool}</dd>
                    </div>
                    <div class="flex gap-3 py-1.5 border-b border-paper-edge">
                        <dt class="font-semibold shrink-0">Spec tool</dt>
                        <dd class="m-0">{workflowState.config.spec_tool}</dd>
                    </div>
                    <div class="flex gap-3 py-1.5 border-b border-paper-edge">
                        <dt class="font-semibold shrink-0">Flow</dt>
                        <dd class="m-0">{workflowState.config.flow} · {workflowState.config.parallel}</dd>
                    </div>
                    <div class="flex gap-3 py-1.5 border-b border-paper-edge">
                        <dt class="font-semibold shrink-0">PR approval</dt>
                        <dd class="m-0">{workflowState.config.pr_approval}</dd>
                    </div>
                    <div class="flex gap-3 py-1.5 border-b border-paper-edge">
                        <dt class="font-semibold shrink-0">Command approval</dt>
                        <dd class="m-0">{workflowState.config.command_approval}</dd>
                    </div>
                    <div class="flex gap-3 py-1.5">
                        <dt class="font-semibold shrink-0">Reviews</dt>
                        <dd class="m-0">
                            depth: {workflowState.config.review_depth} · adversarial: {workflowState.config.review_adversarial}
                        </dd>
                    </div>
                </dl>
            {/if}
        </section>

        {#if p?.stack}
            <section class="mt-5">
                <h3 class="text-xs font-semibold text-ink-soft m-0 mb-2 uppercase tracking-wide">
                    Stack
                </h3>
                <div class="flex flex-wrap gap-1.5">
                    {#each [...(p.stack?.languages ?? []), ...(p.stack?.frameworks ?? [])] as t (t)}
                        <span class="bg-paper-mute text-xs px-2 py-1 rounded-md">{t}</span>
                    {/each}
                </div>
            </section>
        {/if}
    </div>
</ShellScreen>

<style>
    .repo-row:last-child {
        border-bottom: none;
    }
</style>
