<script lang="ts">
  // The Integrations screen (docs/spec/screen/workspace-integrations.md).
  // PRESENTATIONAL: every decision, word and request is integrations-state's;
  // this renders it and reports clicks.
  import { ShellScreen } from '@sensei/ui';
  import { Button } from '@rokkit/ui';
  import { Notice } from '@sensei/ui';
  import { TRACKER_NAME } from '$lib/tracker-errors.js';
  import ModalShell from '$lib/components/ModalShell.svelte';
  import { openExternal } from '$lib/open-external.js';
  import { CREATE_TOKEN_URL, LEVELS, METRICS, type TrackerIntegration } from './integrations-state.svelte.js';

  let { screen }: { screen: TrackerIntegration } = $props();

  const ALERT_ID = 'tracker-alert';
  // A failure takes focus, so it is read out and acted on at once.
  $effect(() => {
    if (screen.alertSeq > 0) document.getElementById(ALERT_ID)?.focus();
  });

  /** The alert describes the field it concerns; otherwise the field's own help. */
  const describedBy = (field: string, help: string | null) =>
    screen.alert?.field === field ? ALERT_ID : (help ?? undefined);

  /** External pages open in the system browser, not the app's webview. */
  function external(e: MouseEvent, href: string) {
    e.preventDefault();
    void openExternal(href);
  }
  function openLink(href: string) {
    void openExternal(href);
  }

  const input =
    'w-full px-3 py-2 border border-paper-edge rounded-md bg-paper-mute text-ink text-sm outline-none focus:border-focus-ring';
</script>

{#snippet field(
  id: string,
  name: 'board_url' | 'confirm_host' | 'email' | 'token' | 'site_url' | 'board_id' | 'iteration_field',
  label: string,
  type: string,
  value: string,
  set: (v: string) => void,
  help: string | null,
)}
  <div class="flex flex-col gap-1">
    <label for={id} class="text-sm text-ink">{label}</label>
    <input
      {id}
      {type}
      class={input}
      data-field={name}
      autocomplete={type === 'password' ? 'off' : undefined}
      spellcheck="false"
      aria-describedby={describedBy(name, help ? `${id}-help` : null)}
      {value}
      oninput={(e) => set((e.currentTarget as HTMLInputElement).value)}
    />
    {#if help}
      <p id="{id}-help" class="m-0 text-xs text-ink-mute">{help}</p>
    {/if}
  </div>
{/snippet}

<!-- On the ScreenShell (D87 §9): the header's mark/title/eyebrow/description are
     the shell's; the forms move in unchanged. -->
<ShellScreen
  viewId="workspace.integrations"
  mark={{ kanji: '繋', icon: 'i-solar-link-bold-duotone' }}
  title="Issue trackers"
  context="Integrations"
  description="Connect this workspace’s Jira, GitLab or GitHub boards, each at a level, so sensei can link AI sessions to tickets and report time, tokens and cost per ticket. On tickets assigned to you, sensei writes these numbers back to the tracker: as a comment, or on Jira in the fields you map. It never comments on a public or internal GitLab project or GitHub repository."
  search={false}
>
<section data-screen="integrations" class="flex flex-col">

  <div class="flex max-w-[640px] flex-col gap-5 px-6 py-6">
    <p role="status" aria-live="polite" class="m-0 min-h-[1lh] text-sm text-ink-mute">{screen.statusText}</p>

    {#if screen.alertNotice}
      <Notice
        size="panel"
        {...screen.alertNotice}
        id={ALERT_ID}
        tabindex={-1}
        secondary={screen.alert?.link
          ? screen.alert.link.href.startsWith('https://')
            ? { label: screen.alert.link.label, onclick: () => openLink(screen.alert!.link!.href) }
            : { label: screen.alert.link.label, href: screen.alert.link.href }
          : undefined}
      />
    {/if}

    {#if screen.view === 'loading'}
      <p class="m-0 text-sm text-ink-mute">Reading the connection…</p>
    {:else if screen.view === 'daemon_error'}
      <div data-view="daemon_error">
        {#if screen.loadNotice}
          <Notice size="panel" {...screen.loadNotice} primary={{ label: 'Retry', onclick: () => screen.load(), name: 'retry' }} />
        {/if}
      </div>
    {:else}
      {#each screen.groups as group (group.level)}
        <section data-level={group.level} aria-labelledby="level-{group.level}" class="flex flex-col gap-3">
          <h2 id="level-{group.level}" class="m-0 font-heading text-sm text-ink">{group.label}</h2>
          {#each group.trackers as tracker (tracker.id)}
            <div data-tracker={tracker.id} class="flex flex-col gap-3 rounded-lg border border-paper-edge bg-paper-soft p-4">
              <p class="m-0 text-sm text-ink">{screen.cardTitle(tracker)}</p>
              {#if screen.sprintsLine(tracker)}
                <p class="m-0 text-xs text-ink-soft" data-sprint-source={tracker.sprint_source}>{screen.sprintsLine(tracker)}</p>
              {/if}
              {#if screen.sourceChangeNotice(tracker)}
                <p class="m-0 text-xs text-ink" role="note" data-notice="sprint-source">{screen.sourceChangeNotice(tracker)}</p>
              {/if}
              <p class="m-0 flex items-center gap-2 text-xs text-ink-soft" data-status={tracker.status}>
                <span
                  aria-hidden="true"
                  class="inline-block size-2 rounded-full"
                  class:bg-success={tracker.status === 'connected'}
                  class:bg-warning={tracker.status === 'stale' || tracker.status === 'pending'}
                  class:bg-danger={tracker.status === 'error'}
                ></span>
                {screen.cardStatus(tracker)}
              </p>
              {#if tracker.writeback.supports.comment}
              <div class="flex flex-wrap items-center gap-3">
                <label class="flex items-center gap-2 text-sm text-ink">
                  <input
                    type="checkbox"
                    data-action="writeback"
                    checked={tracker.writeback.enabled}
                    disabled={screen.busy !== null}
                    onclick={(e) => {
                      // The daemon's answer decides the state; never the click alone.
                      e.preventDefault();
                      void screen.toggleWriteback(tracker);
                    }}
                  />
                  Write back to {TRACKER_NAME[tracker.kind]}
                </label>
                <p class="m-0 text-xs text-ink-mute" data-writeback-state={tracker.writeback.state}>
                  {screen.writebackLine(tracker)}
                </p>
              </div>
              {#if screen.notPrivateLine(tracker)}
                <p class="m-0 text-xs text-ink-mute" data-writeback="not-private">{screen.notPrivateLine(tracker)}</p>
              {/if}
              {#if !tracker.writeback.supports.fields}
                <p class="m-0 text-xs text-ink-mute" data-writeback="comment-only">
                  {screen.commentOnlyNote(tracker)}
                </p>
              {/if}
              {#if tracker.writeback.supports.fields}
              <div class="flex flex-col gap-2">
                <div class="self-start">
                  <Button
                    style="outline"
                    size="sm"
                    data-action="fields"
                    aria-expanded={screen.editingFields === tracker.id}
                    disabled={screen.busy !== null}
                    onclick={() => screen.openFields(tracker)}
                    label="Fields ({tracker.writeback.mapped} mapped)"
                  />
                </div>
                {#if screen.editingFields === tracker.id}
                  <div data-section="fields" class="flex flex-col gap-2 rounded-md border border-paper-edge p-3">
                    {#each screen.fieldRows as row, i (i)}
                      <div data-field-row={i} class="flex flex-col gap-1">
                        <div class="flex flex-wrap items-center gap-2">
                          <label class="flex items-center gap-1 text-xs text-ink">
                            Metric
                            <select data-field-metric bind:value={row.metric} class="rounded border border-paper-edge bg-paper p-1 text-sm">
                              {#each METRICS as m (m.metric)}
                                <option value={m.metric}>{m.label}</option>
                              {/each}
                            </select>
                          </label>
                          <label class="flex items-center gap-1 text-xs text-ink">
                            Jira field id
                            <input
                              data-field-ref
                              bind:value={row.field_ref}
                              placeholder="customfield_10050"
                              aria-invalid={screen.fieldError?.row === i}
                              class="rounded border border-paper-edge bg-paper p-1 text-sm"
                            />
                          </label>
                          <Button style="outline" size="sm" data-action="remove-field" onclick={() => screen.removeFieldRow(i)} label="Remove" />
                        </div>
                        {#if screen.fieldError?.row === i}
                          <div data-field-error><Notice size="inline" bare expanded {...screen.fieldNotice!} /></div>
                        {/if}
                      </div>
                    {/each}
                    <p class="m-0 text-xs text-ink-mute">
                      Each ticket counts its own sessions in full; don’t sum these fields across tickets.
                    </p>
                    <div class="flex flex-wrap gap-2">
                      <Button style="outline" size="sm" data-action="add-field" onclick={() => screen.addFieldRow()} label="Add a field" />
                      <Button
                        variant="primary"
                        size="sm"
                        data-action="save-fields"
                        disabled={screen.busy !== null}
                        onclick={() => screen.saveFields()}
                        label={screen.busy === 'fields' ? 'Saving…' : 'Save fields'}
                      />
                    </div>
                  </div>
                {/if}
              </div>
              {/if}
              {:else}
                <p class="m-0 text-xs text-ink-mute" data-writeback="unsupported">
                  Write-back: not available for {TRACKER_NAME[tracker.kind]} yet
                </p>
              {/if}
              <div class="flex flex-wrap gap-2">
                <Button
                  style="outline"
                  size="sm"
                  data-action="sync"
                  disabled={screen.busy !== null}
                  onclick={() => screen.sync(tracker.id)}
                  label={screen.busy === 'sync' && screen.busyTracker === tracker.id ? 'Syncing…' : 'Sync now'}
                />
                <Button
                  style="outline"
                  size="sm"
                  data-action="replace"
                  disabled={screen.busy !== null}
                  onclick={() => screen.startReplace(tracker)}
                  label="Replace token"
                />
                <Button
                  variant="danger"
                  style="outline"
                  size="sm"
                  data-action="disconnect"
                  disabled={screen.busy !== null}
                  onclick={(e: MouseEvent) => {
                    // Focus it first so closing the dialog returns here, also where a
                    // click does not focus buttons (WebKit).
                    (e.currentTarget as HTMLElement).focus();
                    screen.askDisconnect(tracker);
                  }}
                  label="Disconnect"
                />
              </div>
            </div>
          {/each}
        </section>
      {/each}

      {#if screen.view === 'connected' && !screen.showForm}
        <div>
          <Button style="outline" size="sm" data-action="add" onclick={() => screen.startAdd()} label="Add a board" />
        </div>
      {/if}

      {#if screen.showForm}
        <form
          class="flex flex-col gap-4"
          onsubmit={(e) => {
            e.preventDefault();
            void screen.connect();
          }}
        >
          <fieldset
            class="m-0 flex flex-col gap-2 border-0 p-0"
            data-field="level"
            aria-describedby={describedBy('level', null)}
          >
            <legend class="mb-1 text-sm text-ink">What the board serves</legend>
            {#each LEVELS as l (l.level)}
              <label class="flex items-start gap-2 text-sm text-ink">
                <input
                  type="radio"
                  name="level"
                  value={l.level}
                  checked={screen.level === l.level}
                  onchange={() => (screen.level = l.level)}
                />
                <span>{l.label} <span class="text-xs text-ink-mute">· {l.help}</span></span>
              </label>
            {/each}
          </fieldset>

          <fieldset class="m-0 flex gap-4 border-0 p-0">
            <legend class="mb-1 text-sm text-ink">Tracker</legend>
            <label class="flex items-center gap-2 text-sm text-ink" data-tracker="jira">
              <input
                type="radio"
                name="tracker"
                value="jira"
                checked={screen.kind === 'jira'}
                disabled={screen.replacing !== null}
                onchange={() => (screen.kind = 'jira')}
              /> Jira
            </label>
            <label class="flex items-center gap-2 text-sm text-ink" data-tracker="gitlab">
              <input
                type="radio"
                name="tracker"
                value="gitlab"
                checked={screen.kind === 'gitlab'}
                disabled={screen.replacing !== null}
                onchange={() => (screen.kind = 'gitlab')}
              /> GitLab
            </label>
            <label class="flex items-center gap-2 text-sm text-ink" data-tracker="github">
              <input
                type="radio"
                name="tracker"
                value="github"
                checked={screen.kind === 'github'}
                disabled={screen.replacing !== null}
                onchange={() => (screen.kind = 'github')}
              /> GitHub
            </label>
          </fieldset>

          {#if screen.kind === 'github'}
            {@render field(
              'tracker-board-url',
              'board_url',
              'Project URL',
              'text',
              screen.boardUrl,
              (v) => (screen.boardUrl = v),
              'Open the project on GitHub and copy the address bar, e.g. https://github.com/orgs/acme/projects/3.',
            )}
            {@render field(
              'tracker-token',
              'token',
              'Access token',
              'password',
              screen.token,
              (v) => (screen.token = v),
              'Create a fine-grained, read-only token with Projects: read on the owner and Issues: read on the project’s repositories. A classic token with repo and read:project also works, but can write to every repository it reaches. A ticket in a repository the token can’t read shows as not found. Write-back also needs Issues: read and write.',
            )}
            {@render field(
              'tracker-iteration-field',
              'iteration_field',
              'Iteration field (optional)',
              'text',
              screen.iterationField,
              (v) => (screen.iterationField = v),
              'Only when the project has more than one Iteration field: its name, as the project shows it.',
            )}
            {#if screen.iterationFields.length > 0}
              <div class="flex flex-wrap items-center gap-2 text-sm text-ink" data-github-choices>
                <span class="text-ink-mute">This project’s Iteration fields:</span>
                {#each screen.iterationFields as name (name)}
                  <Button
                    style="outline"
                    size="sm"
                    label={name}
                    onclick={() => (screen.iterationField = name)}
                  />
                {/each}
              </div>
            {/if}
          {:else if screen.kind === 'gitlab'}
            {@render field(
              'tracker-board-url',
              'board_url',
              'Group or project URL',
              'text',
              screen.boardUrl,
              (v) => (screen.boardUrl = v),
              'Open the group or project in GitLab and copy the address bar, e.g. https://gitlab.example.com/acme/platform. https only, on the standard port.',
            )}
            {#if screen.needsConfirmHost}
              {@render field(
                'tracker-confirm-host',
                'confirm_host',
                'Confirm the host',
                'text',
                screen.confirmHost,
                (v) => (screen.confirmHost = v),
                'Type the host from the URL again (e.g. gitlab.example.com). sensei sends your token only to this host.',
              )}
            {/if}
            {@render field(
              'tracker-token',
              'token',
              'Access token',
              'password',
              screen.token,
              (v) => (screen.token = v),
              'In GitLab, create a personal or group access token with the read_api scope, and paste it here. Write-back also needs the api scope.',
            )}
          {:else if !screen.advanced}
            {@render field(
              'tracker-board-url',
              'board_url',
              'Board URL',
              'text',
              screen.boardUrl,
              (v) => (screen.boardUrl = v),
              'Open your board in Jira and copy the address bar, e.g. https://acme.atlassian.net/jira/software/projects/AUTH/boards/42.',
            )}
          {/if}

          {#if screen.kind === 'jira'}
          <div class="flex flex-col gap-3">
            <div>
              <Button
                style="link"
                size="sm"
                aria-expanded={screen.advanced}
                aria-controls="tracker-advanced"
                onclick={() => (screen.advanced = !screen.advanced)}
                label={screen.advanced ? 'Use a board URL instead' : 'Advanced ▸'}
              />
            </div>
            {#if screen.advanced}
              <div id="tracker-advanced" class="flex flex-col gap-3">
                {@render field(
                  'tracker-site-url',
                  'site_url',
                  'Site URL',
                  'text',
                  screen.siteUrl,
                  (v) => (screen.siteUrl = v),
                  'Use instead of Board URL.',
                )}
                {@render field('tracker-board-id', 'board_id', 'Board id', 'text', screen.boardId, (v) => (screen.boardId = v), null)}
              </div>
            {/if}
          </div>

          {@render field(
            'tracker-email',
            'email',
            'Atlassian account email',
            'email',
            screen.email,
            (v) => (screen.email = v),
            'The email you sign in to Jira with. Atlassian needs it together with the API token.',
          )}
          {@render field(
            'tracker-token',
            'token',
            'API token',
            'password',
            screen.token,
            (v) => (screen.token = v),
            'Sign in to Atlassian with the same account as the email above, create a token, and paste it here.',
          )}
          <a
            href={CREATE_TOKEN_URL}
            data-link="create-token"
            class="self-start text-sm text-primary underline"
            onclick={(e) => external(e, CREATE_TOKEN_URL)}>Create an API token</a
          >
          {/if}

          <p class="m-0 text-xs text-ink-mute">
            Your token is stored in your system keychain, not in sensei’s database.
          </p>

          <div class="flex gap-2">
            <Button
              type="submit"
              variant="primary"
              size="sm"
              data-action="connect"
              disabled={!screen.canConnect || screen.busy !== null}
              label={screen.busy === 'connect'
                ? 'Checking credentials and board…'
                : screen.replacing !== null
                  ? 'Replace token'
                  : 'Connect'}
            />
            {#if screen.replacing !== null}
              <Button style="outline" size="sm" data-action="cancel-replace" onclick={() => screen.cancelReplace()} label="Cancel" />
            {:else if screen.adding}
              <Button style="outline" size="sm" data-action="cancel-add" onclick={() => screen.cancelAdd()} label="Cancel" />
            {/if}
          </div>
        </form>
      {/if}
    {/if}
  </div>
</section>
</ShellScreen>

<ModalShell
  open={screen.confirmingDisconnect !== null}
  component="disconnect-dialog"
  labelledBy="disconnect-title"
  onClose={() => screen.cancelDisconnect()}
>
  <h2 id="disconnect-title" class="m-0 font-heading text-base text-ink">
    Disconnect board #{screen.confirmingDisconnect?.board_ref}?
  </h2>
  <p class="m-0 text-sm text-ink-mute">
    This removes this board’s synced sprints, tickets and session links from sensei. The workspace’s other boards stay, and the tracker itself is not changed.
  </p>
  <div class="flex justify-end gap-2">
    <Button style="outline" size="sm" data-action="cancel-disconnect" onclick={() => screen.cancelDisconnect()} label="Cancel" />
    <Button variant="danger" size="sm" data-action="confirm-disconnect" onclick={() => screen.confirmDisconnect()} label="Disconnect" />
  </div>
</ModalShell>
