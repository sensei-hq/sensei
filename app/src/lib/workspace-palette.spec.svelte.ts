// @vitest-environment jsdom
import { commands } from '@rokkit/states';
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mountComponent } from './test-mount.js';
import Harness from './workspace-palette.harness.svelte';
import { syncWorkspaceCommands, type WorkspaceCommandSource } from './workspace-palette.js';

const base: WorkspaceCommandSource[] = [
	{ id: 'w1', name: 'One', client: 'web' },
	{ id: 'w2', name: 'Two' },
];
const open = vi.fn();
type Cmd = { id: string; label: string; run: () => void };
const mine = (): Cmd[] => commands.all.filter((c: Cmd) => c.id.startsWith('workspace.open:'));

afterEach(() => {
	for (const c of [...commands.all]) commands.unregister(c.id);
	open.mockClear();
});

describe('syncWorkspaceCommands', () => {
	it('registers one workspace.open command per workspace', () => {
		const off = syncWorkspaceCommands(commands.registerMany.bind(commands), base, open);
		expect(mine().map((c: Cmd) => c.id).sort()).toEqual(['workspace.open:w1', 'workspace.open:w2']);
		expect(mine().find((c: Cmd) => c.id === 'workspace.open:w1')?.label).toBe('Open workspace · One');
		off();
		expect(mine()).toEqual([]);
	});

	// The cycle this guards: an $effect that reads the workspace list AND calls
	// registerMany re-reads the registry inside register() (findIndex over the
	// $state array) — the registration writes then re-trigger the effect
	// forever (effect_update_depth_exceeded at boot, #115). Registration must
	// run untracked so the effect depends only on the list.
	it('does not loop when called from an effect reading the list', () => {
		const source = $state({ list: base });
		const { destroy } = mountComponent(Harness, { source, open });
		expect(mine().length).toBe(2);
		source.list = [...base, { id: 'w3', name: 'Three' }];
		flushSync();
		expect(mine().length).toBe(3);
		mine()
			.find((c: Cmd) => c.id === 'workspace.open:w3')
			?.run();
		expect(open).toHaveBeenCalledWith('w3', 'Three');
		destroy();
		flushSync();
		expect(mine()).toEqual([]);
	});
});
