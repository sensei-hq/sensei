// Settings · Dōjō · the sync switch on each repository (WP8, D46).
import type { SenseiApi } from '$lib/api.js';
import type { DojoRepositoryRow } from '$lib/types.js';
import type { ScreenNoticeProps } from './dojo-connection-state.svelte.js';

export type ElectionsApi = Pick<SenseiApi, 'tryGetDojoRepositories' | 'tryPatchRepositoryElection'>;

export class RepoElections {
  rows = $state<Map<string, DojoRepositoryRow> | null>(null);
  error = $state<string | null>(null);
  notice = $state<ScreenNoticeProps | null>(null);

  constructor(
    private readonly api: ElectionsApi,
    private readonly persona: () => string | null,
  ) {}

  async load(): Promise<void> {
    throw new Error('pending: wp8');
  }

  async toggle(_repoKey: string, _elected: boolean): Promise<void> {
    throw new Error('pending: wp8');
  }
}
