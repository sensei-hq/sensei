import type { PageLoad } from './$types.js';
import { senseiApi } from '$lib/api.js';
import { appState } from '$lib/appstate.svelte.js';
import { loadSessionsDigest, sessionsFetcher } from '$lib/sessions-digest.svelte.js';

// One widest pull seeds the store; the range chips then filter it locally
// (#113), opening on the recency range. A failed read is carried as its error.
export const load: PageLoad = () => loadSessionsDigest(sessionsFetcher(senseiApi(appState.port)));
