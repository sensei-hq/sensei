// Where a frontend's specs read the core's files from (sensei-core: the schema, its seeds).
// The repo that holds `database/` is the core itself; any other repo (the public
// sensei, the dōjō) keeps the core checked out at its pinned tag in a gitignored
// `.core/` — fetched by scripts/fetch-core.sh, or by CI with the deploy key. The
// vitest configs set SENSEI_CORE_DIR from this before the workers start.
import { existsSync } from 'node:fs';
import { join } from 'node:path';

/** The core's directory for the repository at `root`. */
export function coreDirFor(root) {
	return existsSync(join(root, 'database')) ? root : join(root, '.core');
}
