// Release-toggle nav gating (#549). Pure: entries tagged with a module id
// drop when that module is off; untagged entries (core plumbing) always
// stay; groups left empty drop with their children; separators survive
// only between visible entries.
//
// Nav fails OPEN on unknown modules (fail open for display — the daemon
// 404s what must stay hidden), the deliberate inverse of the daemon's
// fail-closed reads. New modules therefore appear in nav until tagged.

/** Daemon config key holding the explicit local overrides (JSON
 *  `{"module": "on"|"off"}`) — mirrors the daemon's `LOCAL_OVERRIDES_KEY`.
 *  Named in the badge title so the power-user path is discoverable. */
export const LOCAL_OVERRIDES_KEY = 'toggles.local_overrides';

/** Structural subset the filter needs — each rail's own entry types are
 *  assignable to this (all have text/module/children/type). */
export type GatedNavEntry =
	| { text: string; module?: string }
	| { text: string; children: GatedNavEntry[]; module?: string }
	| { type: 'separator' };

const isSeparator = (e: GatedNavEntry): e is { type: 'separator' } =>
	'type' in e && e.type === 'separator';

const isGroup = (e: GatedNavEntry): e is { text: string; children: GatedNavEntry[]; module?: string } =>
	'children' in e && Array.isArray((e as { children?: unknown }).children);

export function filterNavByModule(
	entries: GatedNavEntry[],
	states: Record<string, boolean>
): GatedNavEntry[] {
	const visible = (module?: string): boolean =>
		module === undefined || states[module] !== false;
	const out: GatedNavEntry[] = [];
	for (const entry of entries) {
		if (isSeparator(entry)) {
			out.push(entry);
			continue;
		}
		if (isGroup(entry)) {
			if (!visible(entry.module)) continue;
			const children = filterNavByModule(entry.children, states);
			if (children.length === 0) continue;
			out.push({ ...entry, children });
			continue;
		}
		if (visible(entry.module)) out.push(entry);
	}
	// Drop separators left leading, trailing, or doubled by removals.
	return out.filter((entry, i) => {
		if (!isSeparator(entry)) return true;
		const prev = out[i - 1];
		const next = out[i + 1];
		return prev !== undefined && !isSeparator(prev) && next !== undefined && !isSeparator(next);
	});
}
