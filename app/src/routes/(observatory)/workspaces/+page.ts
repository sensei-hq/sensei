import type { PageLoad } from './$types.js';
import { senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';
import { loadWorkspacesIndex } from './workspaces-load.js';

// The workspace list comes from appState's store (#115) — this page is the
// index over that same store, enriched per active workspace.
export const load: PageLoad = async () => {
  await appState.loadWorkspaces();
  return loadWorkspacesIndex(senseiApi(appState.port), appState.workspaces);
};
