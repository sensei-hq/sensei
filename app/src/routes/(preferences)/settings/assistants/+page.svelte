<script lang="ts">
    import { Notice, StateView, failureNotice } from '@sensei/ui';
    import { Button } from '@rokkit/ui';
    import { appState } from "$lib/appstate.svelte.js";
    import { senseiApi } from "$lib/api.js";
    import { detectFailedNotice } from "$lib/setup/loaders.js";
    import { detectAgain, detectedLabel } from "../settings-reads";
    import { railIcon } from "../settings-nav";
    import { invalidateAll } from "$app/navigation";
    import { StatusDot } from "$lib/components";
    import { ShellScreen } from '@sensei/ui';
    import TranscriptConsentCard from "$lib/components/settings/TranscriptConsentCard.svelte";

    // This machine's installs as detection stored them, or why they could not
    // be read (#288, #455) — read by +page.ts.
    let { data } = $props();
    const assistants = $derived(data.assistants);
    const loadError = $derived(data.error);
    const authError = $derived(data.authError);

    // "Detect again" (#455): probe and store, then re-read; a refusal says why.
    let detecting = $state(false);
    let detectError = $state<string | null>(null);
    const detectNotice = $derived(detectFailedNotice(detectError));
    async function redetect() {
        detecting = true;
        detectError = await detectAgain(senseiApi(appState.port));
        detecting = false;
        if (!detectError) await invalidateAll();
    }

    // Credential-kind switch (openspec assistant-auth-modes): the daemon
    // validates the target credential first; a refusal says why here.
    let switching = $state<string | null>(null);
    let authSwitchError = $state<string | null>(null);
    async function switchAuth(asst: { family: string; authMode: string | null }) {
        const target = asst.authMode === 'subscription' ? 'api_key' : 'subscription';
        switching = asst.family;
        authSwitchError = null;
        const r = await senseiApi(appState.port).setAssistantAuthMode(asst.family, target);
        switching = null;
        if (r.ok) await invalidateAll();
        else authSwitchError = r.error.message;
    }
    const authModeLabel = (mode: string) => (mode === 'subscription' ? 'subscription' : 'api key');
    const authErrorNotice = $derived(authError ? failureNotice('Auth modes unavailable', authError) : null);
    const authSwitchNotice = $derived(authSwitchError ? failureNotice('Auth mode not changed', authSwitchError) : null);
</script>

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow are the
     shell's; the install cards move in unchanged. -->
<ShellScreen
    viewId="settings.assistants"
    mark={{ kanji: '連', icon: railIcon('/settings/assistants') }}
    title="Assistants"
    context="Settings"
    search={false}
>
    <div class="max-w-[720px] mx-auto px-12 pt-8 pb-16" data-testid="settings-assistants">
        {#if loadError}
            <StateView status="error" error={loadError} onretry={() => void invalidateAll()} />
        {:else}
            <div
                class="px-7 py-7 bg-paper-mute border border-paper-edge rounded-lg"
            >
                <div class="flex items-start gap-3 mb-6">
                    <div class="flex-1">
                        <h3 class="text-base m-0 mb-1">Assistants</h3>
                        <p class="text-sm text-ink-mute m-0">
                            AI coding tools detected on this machine.
                        </p>
                    </div>
                    <Button style="outline" size="sm" label="Detect again" loading={detecting} onclick={redetect} data-action="detect-again" />
                </div>
{#if detectNotice}
    <div class="mb-4"><Notice size="inline" expanded {...detectNotice} data-testid="detect-error" /></div>
  {/if}
{#if authErrorNotice}
    <div class="mb-4"><Notice size="inline" expanded {...authErrorNotice} /></div>
  {/if}
{#if authSwitchNotice}
    <div class="mb-4"><Notice size="inline" expanded {...authSwitchNotice} data-testid="auth-switch-error" /></div>
  {/if}
                {#if assistants.length === 0}
                    <p class="text-sm text-ink-mute leading-normal">
                        No assistants detected. Run the setup wizard to configure
                        assistants.
                    </p>
                {:else}
                    <div class="flex flex-col gap-1">
                        {#each assistants as asst}
                            <div
                                class="assistant-row flex items-center gap-3 py-3 border-b border-paper-edge"
                                data-assistant={asst.family}
                            >
                                <div class="flex-1 flex flex-col gap-0.5">
                                    <span class="text-sm text-ink">{asst.name}</span>
                                    <span class="text-xs text-ink-mute" data-detected-at={asst.detectedAt}
                                        >{asst.kind} · {detectedLabel(asst.detectedAt)}</span
                                    >
                                    {#if asst.authMode}
                                        <span class="text-xs font-mono" data-auth-mode={asst.authMode}>
                                            {authModeLabel(asst.authMode)}{#if asst.drift} · config drift{/if}
                                        </span>
                                    {/if}
                                    {#if asst.shadow}
                                        <span class="text-xs" data-auth-shadow>{asst.shadow}</span>
                                    {/if}
                                </div>
                                {#if asst.authMode}
                                    <Button
                                        style="outline"
                                        size="sm"
                                        data-action="switch-auth"
                                        data-assistant-auth={asst.family}
                                        loading={switching === asst.family}
                                        onclick={() => switchAuth(asst)}
                                        label={asst.authMode === 'subscription' ? 'Use API key' : 'Use subscription'}
                                    />
                                {/if}
                                {#if asst.version}
                                    <span class="text-xs text-ink-mute font-mono"
                                        >{asst.version}</span
                                    >
                                {/if}
                                <StatusDot status={asst.configured ? "ok" : "idle"} />
                                <span class="text-xs text-ink-mute w-20"
                                    >{asst.configured ? "configured" : asst.installed ? "installed" : "not installed"}</span
                                >
                            </div>
                        {/each}
                    </div>
                {/if}
            </div>
        {/if}
        <div class="mt-6">
            <TranscriptConsentCard />
        </div>
    </div>
</ShellScreen>
<style>
    .assistant-row:last-child {
        border-bottom: none;
    }
</style>
