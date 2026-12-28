import type { PageLoad } from './$types.js';
import { senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';
import { loadUpgrades } from './upgrades-load.js';

// The workspace list comes from appState's store (#115).
export const load: PageLoad = async () => {
  await appState.loadWorkspaces();
  return loadUpgrades(senseiApi(appState.port), appState.workspaces);
};
