import type { PageLoad } from './$types.js';
import { appState } from '$lib/appstate.svelte.js';

// The workspace choices for the grounding picker, or why they could not
// be read (#288): the one workspace-list store (#115), read through
// appState — the same snapshot the badge and palette use. The pack itself
// is read by the screen state when a workspace is selected.
export const load: PageLoad = async () => {
  await appState.loadWorkspaces();
  return { workspaces: { data: appState.workspaces, error: appState.workspacesError } };
};
