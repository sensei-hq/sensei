// A spec that holds a frontend to the core's contract (a DB enum, a table list) reads
// the core's own file, at the tag the repo pins — never a copy that agrees with itself.
// A missing core is an error naming the fix, never a skipped check.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

function coreDir(): string {
	const dir = process.env.SENSEI_CORE_DIR;
	if (!dir || !existsSync(join(dir, 'database', 'design.yaml'))) {
		throw new Error(
			`the core is not at SENSEI_CORE_DIR=${dir ?? '(unset)'}: run scripts/fetch-core.sh to check it out at the pinned tag`
		);
	}
	return dir;
}

/** The text of a file in the core, by its path from the core's root. */
export function readCoreFile(rel: string): string {
	return readFileSync(join(coreDir(), rel), 'utf8');
}

/** The entries of a directory in the core, by its path from the core's root. */
export function listCoreDir(rel: string): string[] {
	return readdirSync(join(coreDir(), rel));
}
