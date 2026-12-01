// Settings · Dōjō · the sync switch on each repository (WP8, D46): what the
// identity's dōjō rules on its repositories (who may change each one's sync),
// and the change itself. The dōjō decides; this state only reads its ruling and
// asks it to record a change. A refused change says why — never a switch that
// silently flips back, and never a failed read shown as "nothing to change".
import type { ApiError, SenseiApi } from '$lib/api.js';
import type { DojoRepositoryRow } from '$lib/types.js';
import type { ScreenNoticeProps } from './dojo-connection-state.svelte.js';

export type ElectionsApi = Pick<SenseiApi, 'tryGetDojoRepositories' | 'tryPatchRepositoryElection'>;

const bodyOf = (e: ApiError): Record<string, unknown> | undefined => ('body' in e ? e.body : undefined);

/** The dōjō's reason when the daemon carried one, else what the daemon said. */
function reasonOf(e: ApiError): string {
  const reason = bodyOf(e)?.reason;
  return typeof reason === 'string' && reason ? reason : e.message;
}

/** A refused or failed change, as the Notice that says so (the daemon's codes:
 *  crates/senseid/src/api/handlers/repositories.rs). */
export function electionNotice(e: ApiError): ScreenNoticeProps {
  const raw = bodyOf(e)?.error;
  const code = typeof raw === 'string' ? raw : null;
  if (e.status === 409 && code === 'not_yours_to_change') {
    return { tone: 'refusal', title: 'Only this organisation’s admin can change this repository’s sync', detail: reasonOf(e), code };
  }
  if (e.status === 409 && code === 'not_registered') {
    return { tone: 'refusal', title: 'The dōjō hasn’t registered this repository yet', code };
  }
  if (e.status === 409 && code === 'not_decidable_yet') {
    return { tone: 'refusal', title: 'The dōjō can’t decide this repository’s sync yet', detail: reasonOf(e), code };
  }
  if (e.status === 401) {
    return {
      tone: 'action',
      title: 'Sign in again to change this repository’s sync',
      detail: reasonOf(e),
      remedy: 'Use Sign in again on the identity above.',
      code: 'session_rejected',
    };
  }
  return { tone: 'fault', title: 'Couldn’t change this repository’s sync', detail: reasonOf(e), code: 'election_failed' };
}

export class RepoElections {
  /** The dōjō's rulings by repo key; `null` until read, or when the read failed. */
  rows = $state<Map<string, DojoRepositoryRow> | null>(null);
  /** Why the rulings could not be read. */
  error = $state<string | null>(null);
  /** What the last change could not do, and why. */
  notice = $state<ScreenNoticeProps | null>(null);
  /** The repository whose change is in flight. */
  busy = $state<string | null>(null);
  /** Bumped after every answer to a change. */
  revision = $state(0);

  readonly #api: ElectionsApi;
  readonly #persona: () => string | null;

  constructor(api: ElectionsApi, persona: () => string | null) {
    this.#api = api;
    this.#persona = persona;
  }

  /** Read the selected identity's rulings. No identity: nothing is ruled. An
   *  answer that arrives after the identity changed is dropped. */
  async load(): Promise<void> {
    const persona = this.#persona();
    this.rows = null;
    this.error = null;
    this.notice = null;
    if (!persona) return;
    const r = await this.#api.tryGetDojoRepositories(persona);
    if (this.#persona() !== persona) return;
    if (!r.ok) {
      this.error = reasonOf(r.error);
      return;
    }
    const list = (r.data as { repositories?: unknown } | undefined)?.repositories;
    if (!Array.isArray(list)) {
      this.error = 'The daemon answered without a repository list.';
      return;
    }
    this.rows = new Map((list as DojoRepositoryRow[]).map((row) => [row.repo_key, row]));
  }

  /** Ask the dōjō to record `elected` for `repoKey`; show what it recorded, or
   *  why it would not. Nothing flips until the dōjō says so. */
  async toggle(repoKey: string, elected: boolean): Promise<void> {
    const persona = this.#persona();
    if (!persona) return;
    this.busy = repoKey;
    const r = await this.#api.tryPatchRepositoryElection(repoKey, persona, elected);
    this.busy = null;
    // Every answer remounts the switch at the ruled value: a refused change must
    // not leave it where it was clicked.
    this.revision += 1;
    if (this.#persona() !== persona) return;
    if (!r.ok) {
      this.notice = electionNotice(r.error);
      return;
    }
    this.notice = null;
    const current = this.rows?.get(repoKey);
    if (this.rows && current) {
      const next = new Map(this.rows);
      next.set(repoKey, { ...current, elected: r.data.elected, sync_enabled: r.data.sync_enabled });
      this.rows = next;
    }
  }
}
