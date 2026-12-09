// Where a frontend's specs read the core's files from (sensei-core: the schema, its seeds).
// The repo that holds `database/design.yaml` is the core itself; any other repo (the public
// sensei, the dōjō) keeps the core checked out at its pinned tag in a gitignored
// `.core/` — fetched by scripts/fetch-core.sh. A stray `database/` (backups, assets)
// without the marker is not the core, so detection requires the marker file.
// The vitest configs set SENSEI_CORE_DIR from this before the workers start; the e2e
// harness hands the app `schemaDirFor` as SENSEI_DDL_DIR.
import { existsSync } from 'node:fs';
import { join } from 'node:path';

/**
 * The core's directory for the repository at `root`.
 * @param {string} root
 * @returns {string}
 */
export function coreDirFor(root) {
	return existsSync(join(root, 'database', 'design.yaml')) ? root : join(root, '.core');
}

/**
 * The core's schema directory for the repository at `root`. A core that is not
 * checked out is an error naming the fix, never a path the caller passes on.
 * @param {string} root
 * @returns {string}
 */
export function schemaDirFor(root) {
	const dir = join(coreDirFor(root), 'database');
	const marker = join(dir, 'design.yaml');
	if (!existsSync(marker)) {
		throw new Error(`no core schema at ${dir}: run scripts/fetch-core.sh to check the core out at its pinned tag`);
	}
	return dir;
}
