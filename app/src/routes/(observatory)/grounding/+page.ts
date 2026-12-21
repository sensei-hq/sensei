import type { PageLoad } from './$types.js';
import { readOutcome, senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';

// The workspace choices for the grounding picker, or why they could not
// be read (#288): one list read in the loader; the pack itself is read
// by the screen state when a workspace is selected.
export const load: PageLoad = async () => ({
  workspaces: readOutcome(await senseiApi(appState.port).tryListWorkspaces()),
});
