import type { PageLoad } from './$types.js';
import { senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';
import { readBinding, readRepos } from './about-reads-state.svelte.js';
import { readWorkflowConfig } from './about-workflow-state.svelte.js';

export const load: PageLoad = async ({ params, parent }) => {
  const { workspace } = await parent();
  const api = senseiApi(appState.port);
  // R3 workspace→Dōjō auto-bind: the inferred binding for the chip + the
  // membership list so a confirmed binding can be resolved from
  // `bound_workspaces`. A failed read is an error the section shows, never the
  // empty list or "no suggestion" a broken daemon would otherwise look like
  // (#262). The same two reads back each section's Retry.
  const [repos, binding, workflow] = await Promise.all([
    readRepos(api, params.id),
    readBinding(api, params.id),
    readWorkflowConfig(api, params.id),
  ]);
  return { workspace, ...repos, ...binding, workflow };
};
