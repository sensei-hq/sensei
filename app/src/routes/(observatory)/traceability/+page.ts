import type { PageLoad } from './$types.js';
import { senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';
import { loadDriftAcross } from './traceability-load.js';

// The workspace list comes from appState's store (#115).
export const load: PageLoad = async () => {
  await appState.loadWorkspaces();
  return loadDriftAcross(senseiApi(appState.port), appState.workspaces);
};
