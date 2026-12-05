// The e2e harness hands the app the schema to deploy into a fresh `sensei_e2e`
// (SENSEI_DDL_DIR). The schema is the core's, so the directory comes from the same
// rule the unit specs use to find the core: a path that does not exist must stop
// the run by name, never reach the app as a deploy that silently cannot happen.
import { describe, expect, it } from 'vitest';
import { existsSync, mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { schemaDirFor } from '../../../packages/testing/core-dir.js';

const repoRoot = fileURLToPath(new URL('../../..', import.meta.url));

describe('schemaDirFor', () => {
	it("is this checkout's core schema, which exists", () => {
		const dir = schemaDirFor(repoRoot);
		expect(existsSync(join(dir, 'design.yaml'))).toBe(true);
	});

	it('is the checkout itself when it is the core', () => {
		const root = mkdtempSync(join(tmpdir(), 'core-'));
		mkdirSync(join(root, 'database'));
		expect(schemaDirFor(root)).toBe(join(root, 'database'));
	});

	it('names the fix when the core is not checked out', () => {
		const root = mkdtempSync(join(tmpdir(), 'shell-'));
		expect(() => schemaDirFor(root)).toThrow(/fetch-core/);
	});
});
