// Workspace · About — the page's two reads, and the Retry each failed one offers.
//
// One copy of each read: the loader (`+page.ts`) calls `readRepos` and
// `readBinding` to fill `data`, and a Retry calls the same function again —
// never `invalidateAll()`, which would re-run every load on the route. A failed
// read is carried as its error (#262), never as zero repos or "no binding".
//
// `AboutReads` holds what the page draws, seeded from the loader's answer. The
// page re-creates it when `data` changes (a navigation), so a Retry still in
// flight lands on the instance it started from and never over the new
// workspace. A second press while a read is in flight joins that read.

import { failureNotice } from '@sensei/ui';
import type { SenseiApi } from '$lib/api.js';
import type { DojoBindingSuggestion, DojoMembership } from '$lib/types.js';
import { bindingLoadNotice } from './about-binding-state.svelte.js';

/** A repository row as the workspace's repos read returns it. */
export interface AboutRepo {
  id: string;
  name: string;
  path: string;
  kind?: string;
  role?: string;
}

/** The repos read: the list, or the error it failed with (never both). */
export interface ReposRead {
  repos: AboutRepo[];
  reposError: string | null;
  reposNotice: ReturnType<typeof failureNotice>;
}

/** The binding read: the suggestion + the memberships, or the error either failed with. */
export interface BindingRead {
  suggestion: DojoBindingSuggestion | null;
  memberships: DojoMembership[];
  bindingError: string | null;
}

/** Read this workspace's repositories. A failure is the error, never `[]`. */
export async function readRepos(api: SenseiApi, workspaceId: string): Promise<ReposRead> {
  const res = await api.tryGetWorkspaceRepos(workspaceId);
  const error = res.ok ? null : res.error.message;
  return {
    repos: res.ok ? (res.data.repos ?? []) : [],
    reposError: error,
    reposNotice: failureNotice("Couldn't read this workspace's repositories", error),
  };
}

/** Read the inferred binding and the membership list together — the pair the
 *  binding view resolves from. Either failing is the binding's error. */
export async function readBinding(api: SenseiApi, workspaceId: string): Promise<BindingRead> {
  const [suggestion, memberships] = await Promise.all([
    api.tryGetDojoSuggestion(workspaceId),
    api.tryGetDojoMemberships(),
  ]);
  return {
    suggestion: suggestion.ok ? suggestion.data.suggestion : null,
    memberships: memberships.ok ? memberships.data : [],
    bindingError: !suggestion.ok
      ? suggestion.error.message
      : !memberships.ok
        ? memberships.error.message
        : null,
  };
}

const retryAction = (onclick: () => void, busy: boolean) => ({ label: 'Retry', onclick, name: 'retry', busy });

/** What the About page draws from its reads, and the Retry for each. */
export class AboutReads {
  repos = $state<ReposRead>({ repos: [], reposError: null, reposNotice: null });
  binding = $state<BindingRead>({ suggestion: null, memberships: [], bindingError: null });

  #api: () => SenseiApi;
  #workspaceId: string;
  #reposFlight = $state<Promise<void> | null>(null);
  #bindingFlight = $state<Promise<void> | null>(null);

  constructor(initial: ReposRead & BindingRead, api: () => SenseiApi, workspaceId: string) {
    this.repos = { repos: initial.repos, reposError: initial.reposError, reposNotice: initial.reposNotice };
    this.binding = {
      suggestion: initial.suggestion,
      memberships: initial.memberships,
      bindingError: initial.bindingError,
    };
    this.#api = api;
    this.#workspaceId = workspaceId;
  }

  /** The failed repos read's Notice, with its Retry; null when the read landed. */
  get reposNotice() {
    const n = this.repos.reposNotice;
    return n ? { ...n, primary: retryAction(() => void this.retryRepos(), this.#reposFlight !== null) } : null;
  }

  /** The failed binding read's Notice, with its Retry; null when the read landed. */
  bindingNotice(view: { state: string; message?: string }) {
    const n = bindingLoadNotice(view);
    return n ? { ...n, primary: retryAction(() => void this.retryBinding(), this.#bindingFlight !== null) } : null;
  }

  /** Read the repos again. A press while one is in flight joins it. */
  retryRepos(): Promise<void> {
    if (this.#reposFlight) return this.#reposFlight;
    const flight = (async () => {
      try {
        this.repos = await readRepos(this.#api(), this.#workspaceId);
      } finally {
        this.#reposFlight = null;
      }
    })();
    this.#reposFlight = flight;
    return flight;
  }

  /** Read the binding pair again. A press while one is in flight joins it. */
  retryBinding(): Promise<void> {
    if (this.#bindingFlight) return this.#bindingFlight;
    const flight = (async () => {
      try {
        this.binding = await readBinding(this.#api(), this.#workspaceId);
      } finally {
        this.#bindingFlight = null;
      }
    })();
    this.#bindingFlight = flight;
    return flight;
  }
}
