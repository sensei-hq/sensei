import { untrack } from 'svelte';

/** One workspace row the palette needs: id for the command, name/client for
 *  its label and search keywords. Structural subset of the workspace list
 *  item (appState.workspaces) so loaders and the store both satisfy it. */
export type WorkspaceCommandSource = { id: string; name: string; client?: string | null };

type RegisterMany = (cmds: {
	id: string;
	label: string;
	group: string;
	keywords?: string[];
	run: () => void;
}[]) => () => void;

/**
 * Register one `workspace.open:<id>` command per workspace and return the
 * unregister. Called from the observatory layout's $effect, which reads the
 * workspace list: the map reads here stay TRACKED (the effect re-registers
 * when the list changes), but registerMany itself must run untracked — it
 * reads the registry's $state array (findIndex per id) while writing it, so
 * a tracked call makes the effect depend on its own writes and loops until
 * effect_update_depth_exceeded (#115 boot wedge).
 */
export function syncWorkspaceCommands(
	registerMany: RegisterMany,
	list: WorkspaceCommandSource[],
	open: (id: string, name: string) => void,
): () => void {
	const cmds = list.map((p) => ({
		id: `workspace.open:${p.id}`,
		label: `Open workspace · ${p.name}`,
		group: 'Workspaces',
		keywords: p.client ? [p.client] : undefined,
		run: () => open(p.id, p.name),
	}));
	return untrack(() => registerMany(cmds));
}
