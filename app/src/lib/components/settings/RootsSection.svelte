<script lang="ts">
    import { onDestroy } from "svelte";
    import { Notice, failureNotice } from '@sensei/ui';
    import { Button } from '@rokkit/ui';
    import type { StreamFrame } from '@sensei/state';
    import { wizardState } from "$lib/wizard-state.svelte.js";
    import { senseiApi } from "$lib/api.js";
    import { appState } from "$lib/appstate.svelte.js";
    import { EventManager } from "$lib/events.js";
    import { RootExclusions } from "./root-exclusions.svelte.js";
    import { RootRemoval } from "./root-removal.svelte.js";

    const roots = $derived(wizardState.roots.roots);
    let adding = $state(false);
    /** Why the last add failed; the typed path stays in the box (#304). */
    let addError = $state<string | null>(null);
    const addNotice = $derived(failureNotice("Couldn't add that root", addError));

    async function addRoot() {
        if (adding) return;
        adding = true;
        addError = await wizardState.addRoot(senseiApi(appState.port));
        adding = false;
    }

    // ── Removal (#247) ────────────────────────────────────────────────────────
    // The × no longer deletes. It opens a panel that lists what will stop
    // syncing and asks keep-or-remove; the row only changes once the daemon says
    // the removal happened, never before.
    let removingFor = $state<string | null>(null);
    let removal = $state<RootRemoval | null>(null);

    async function startRemoval(id: string) {
        openFor = null;
        removal?.dispose();
        removingFor = id;
        // A fresh stream per removal panel (#45), torn down by the
        // controller's dispose — unsubscribe plus destroy, the
        // watchAssistantEvents shape. Subscribing at construction opens
        // the socket here, at panel open — long before any click can
        // POST the prune whose frames it must catch.
        const events = new EventManager<StreamFrame>(
            `http://127.0.0.1:${appState.port}/api/scan/events`,
            (data) => JSON.parse(data),
        );
        removal = new RootRemoval(id, senseiApi(appState.port), (handler) => {
            const unsubscribe = events.subscribe(handler);
            return () => {
                unsubscribe();
                events.destroy();
            };
        });
        await removal.open();
    }

    async function decide(id: string, decision: "keep" | "remove") {
        if (!removal) return;
        await removal.decide(decision);
        if (removal.outcome === "removed") {
            wizardState.roots.roots = roots.filter((r) => r.id !== id);
            removal.dispose();
        } else if (removal.outcome === "kept") {
            wizardState.roots.roots = roots.map((r) =>
                r.id === id ? { ...r, status: "paused" as const } : r,
            );
            removal.dispose();
        }
    }

    onDestroy(() => removal?.dispose());

    // ── Exclusions ────────────────────────────────────────────────────────────
    // The store, the endpoint and the watcher check all existed; nothing reached
    // them. MEASURED: one workspace carried 1,230 folders, 1,211 under an unpacked
    // Node source tarball — no `node_modules`, so EXCLUDE_DIRS does not apply, and
    // no `.gitignore` in a non-git folder to bound it either.
    //
    // One controller per root, built lazily and kept, so each row owns its own
    // in-flight and error state rather than sharing one.
    const controllers = new Map<string, RootExclusions>();
    function exclusionsFor(r: { id: string; path: string; excluded?: string[] }) {
        let c = controllers.get(r.id);
        if (!c) {
            c = new RootExclusions(
                r.id,
                r.path,
                r.excluded ?? [],
                senseiApi(appState.port),
            );
            controllers.set(r.id, c);
        }
        return c;
    }

    /** Which root's exclusion editor is open. One at a time — the list is a
     *  secondary control and expanding every row would bury the roots. */
    let openFor = $state<string | null>(null);
    let draft = $state('');

    async function addExclusion(r: { id: string; path: string; excluded?: string[] }) {
        const c = exclusionsFor(r);
        if (await c.add(draft)) draft = '';
    }
</script>

<div class="max-w-[780px]">
    <p class="text-sm text-ink-mute leading-normal m-0 mb-6">
        Where your work lives. Sensei recurses each root and finds repositories.
    </p>

    <div class="flex gap-2 mb-6">
        <input
            type="text"
            class="folder-input flex-1 min-w-0 px-3 py-2 text-sm font-mono text-ink bg-paper-mute border border-paper-edge rounded-md outline-none"
            bind:value={wizardState.roots.newPath}
            onkeydown={(e) => {
                if (e.key === "Enter") addRoot();
            }}
            placeholder="~/Developer"
            disabled={adding}
        />
        <Button variant="primary" size="sm" onclick={addRoot} disabled={adding} data-testid="root-add" label={adding ? "Adding…" : "Add"} />
    </div>
    {#if addNotice}
        <div class="-mt-4 mb-6"><Notice size="inline" expanded {...addNotice} data-testid="root-add-error" /></div>
    {/if}
    {#if wizardState.lastConsolidation}
        {@const consolidation = wizardState.lastConsolidation}
        <div class="-mt-4 mb-6" data-testid="root-consolidated">
            <p class="text-xs text-ink-soft m-0 leading-normal">
                Consolidated {consolidation.absorbed.length}
                {consolidation.absorbed.length === 1 ? "inner root" : "inner roots"}
                under {consolidation.parent}:
                {consolidation.absorbed.map((a) => a.path).join(", ")}. Their
                indexed data moved up with them.
            </p>
        </div>
    {/if}

    <div class="flex flex-col gap-3 mb-8">
        {#each roots as r (r.id)}
            <div
                data-component="root-item"
                class="flex items-center gap-3 px-5 py-4 bg-paper-mute rounded-lg"
            >
                <div class="flex-1 min-w-0">
                    <div
                        data-component="root-path"
                        class="text-sm font-mono whitespace-nowrap overflow-hidden text-ellipsis"
                    >
                        {r.path}
                    </div>
                    {#if r.repos_found > 0}
                        <div class="text-xs text-ink-mute mt-0.5">
                            {r.repos_found} repositories found
                        </div>
                    {/if}
                </div>
                {#if r.status === "paused"}
                    <span
                        data-testid="root-paused"
                        class="text-xs text-ink-mute border border-paper-edge rounded-md px-2 py-0.5 whitespace-nowrap"
                        >paused · not syncing</span
                    >
                {:else if r.status === "watching"}
                    <span
                        class="chip-watching text-xs text-on-success-soft border border-success bg-success-soft rounded-md px-2 py-0.5 whitespace-nowrap"
                        >watching</span
                    >
                {:else}
                    <span
                        class="text-xs text-ink-mute border border-paper-edge rounded-md px-2 py-0.5 whitespace-nowrap"
                        >recursive</span
                    >
                {/if}
                <!-- The count is the controller's, not the loaded root's: it is seeded
                     from `r.excluded` and is authoritative afterwards, so it follows an
                     add or a remove instead of going stale. -->
                <Button
                    style="outline"
                    size="sm"
                    data-testid="root-skips"
                    onclick={() => {
                        openFor = openFor === r.id ? null : r.id;
                        draft = "";
                    }}
                    label="{exclusionsFor(r).excluded.length} skipped"
                />
                <Button
                    style="ghost"
                    size="sm"
                    icon="i-solar-close-circle-bold-duotone"
                    data-testid="root-remove"
                    aria-label="Remove {r.path}"
                    onclick={() => startRemoval(r.id)}
                />
            </div>

            {#if removingFor === r.id && removal}
                <div
                    data-component="root-removal"
                    data-root={r.id}
                    class="ml-8 -mt-1 px-5 py-4 bg-paper-soft rounded-lg flex flex-col gap-3"
                >
                    {#if removal.failure}
                        <p class="text-xs text-warning m-0" data-testid="root-removal-error">
                            {removal.failure}
                        </p>
                    {/if}
                    {#if removal.message}
                        <p class="text-xs text-ink m-0" data-testid="root-removal-message">
                            {removal.message}
                        </p>
                    {/if}
                    {#if removal.removing}
                        <p class="text-xs text-ink-mute m-0" data-testid="root-removal-progress">
                            Removing…
                        </p>
                    {/if}

                    {#if removal.loaded && removal.outcome === null}
                        <p class="text-xs text-ink-mute m-0" data-testid="root-removal-question">
                            {removal.question}
                        </p>
                        {#if removal.repositories.length > 0}
                            <ul class="flex flex-col gap-1 list-none p-0 m-0" data-testid="root-removal-repositories">
                                {#each removal.repositories as repo (repo.path)}
                                    <li class="flex items-baseline gap-3">
                                        <span class="text-xs font-mono text-ink truncate flex-1 min-w-0">{repo.path}</span>
                                        <Button
                                            style="link"
                                            size="sm"
                                            disabled={removal.busy}
                                            onclick={() => removal?.pruneRepository(repo.path)}
                                            label="remove this one"
                                        />
                                    </li>
                                {/each}
                            </ul>
                        {/if}
                        <div class="flex flex-wrap gap-2">
                            <Button
                                variant="primary"
                                size="sm"
                                data-testid="root-removal-keep"
                                disabled={!removal.canDecide}
                                onclick={() => decide(r.id, "keep")}
                                label="Stop syncing, keep the data"
                            />
                            <Button
                                variant="danger"
                                style="outline"
                                size="sm"
                                data-testid="root-removal-remove"
                                disabled={!removal.canDecide}
                                onclick={() => decide(r.id, "remove")}
                                label="Remove everything indexed here"
                            />
                            <Button
                                style="outline"
                                size="sm"
                                onclick={() => {
                                    removal?.dispose();
                                    removingFor = null;
                                    removal = null;
                                }}
                                label="Cancel"
                            />
                        </div>
                    {/if}
                </div>
            {/if}

            {#if openFor === r.id}
                {@const ex = exclusionsFor(r)}
                <div
                    data-component="root-exclusions"
                    data-root={r.id}
                    class="ml-8 -mt-1 px-5 py-4 bg-paper-soft rounded-lg"
                >
                    <p class="text-xs text-ink-mute m-0 mb-3 max-w-[560px] leading-normal">
                        Folders sensei will not walk under this root. A plain name skips
                        every folder with that name; a full path skips one subtree.
                    </p>

                    {#if ex.excluded.length === 0}
                        <p class="text-xs text-ink-soft m-0 mb-3" data-empty>
                            Nothing skipped. Only .gitignore and the built-in list
                            (node_modules, target, dist…) bound this root — a folder that
                            is not a git repository has neither.
                        </p>
                    {:else}
                        <div class="flex flex-col gap-1 mb-3" data-exclusion-list>
                            {#each ex.excluded as value (value)}
                                <div
                                    class="flex items-baseline gap-3"
                                    data-exclusion={value}
                                >
                                    <span class="text-xs font-mono text-ink truncate">{value}</span>
                                    <span class="text-xs text-ink-faint flex-1 min-w-0 truncate">
                                        {ex.describe(value)}
                                    </span>
                                    <Button
                                        style="link"
                                        size="sm"
                                        disabled={ex.saving}
                                        onclick={() => ex.remove(value)}
                                        label="remove"
                                    />
                                </div>
                            {/each}
                        </div>
                    {/if}

                    <div class="flex gap-2">
                        <input
                            type="text"
                            data-testid="exclusion-input"
                            class="folder-input flex-1 min-w-0 px-3 py-1.5 text-xs font-mono text-ink bg-paper-mute border border-paper-edge rounded-md outline-none"
                            bind:value={draft}
                            onkeydown={(e) => {
                                if (e.key === "Enter") addExclusion(r);
                            }}
                            placeholder="node_modules  ·  {r.path}/some/subtree"
                            disabled={ex.saving}
                        />
                        <Button
                            variant="primary"
                            size="sm"
                            disabled={ex.saving || !draft.trim()}
                            onclick={() => addExclusion(r)}
                            label="Skip"
                        />
                    </div>

                    {#if draft.trim() && !ex.error}
                        <!-- Says what it will do BEFORE it is saved: the two forms look
                             almost identical typed and behave very differently. -->
                        <p class="text-xs text-ink-faint mt-2 mb-0" data-preview>
                            {ex.describe(draft.trim())}
                        </p>
                    {/if}
                    {#if ex.notice}
                        <div class="mt-2"><Notice size="inline" bare expanded {...ex.notice} data-error /></div>
                    {/if}
                </div>
            {/if}
        {/each}
    </div>
</div>

<style>
    /* Folder input pseudo-classes */
    .folder-input::placeholder {
        color: var(--ink-mute);
    }
    .folder-input:focus {
        border-color: var(--ink-mute);
    }
</style>
