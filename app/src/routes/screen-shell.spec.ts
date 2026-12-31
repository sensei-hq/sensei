import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';

// #293: every observatory and workspace screen lays out through a shared layout
// — one header that stays in place over one scroll body — instead of
// improvising its own header and scroll. `Screen` (@sensei/ui) is that layout
// today; D87 moves each screen onto rokkit's `ScreenShell` as its lane touches
// it, so a screen may render either, and neither one may be hand-rolled. The
// window layouts then own no scroll of their own.
const ROOT = 'src/routes';
const GROUPS = ['(observatory)', '(workspace)', '(preferences)'];

function pages(dir: string): string[] {
	return readdirSync(dir).flatMap((name) => {
		const path = join(dir, name);
		if (statSync(path).isDirectory()) return pages(path);
		return name === '+page.svelte' ? [relative(ROOT, path)] : [];
	});
}

const source = (page: string) => readFileSync(join(ROOT, page), 'utf8');
// The markup outside a component's <script> blocks: every block, any case,
// repeated until nothing is left to strip.
const withoutScripts = (text: string) => {
	let out = text;
	for (let prev = ''; prev !== out; ) {
		prev = out;
		out = out.replace(/<script\b[\s\S]*?<\/script[^>]*>/gi, '');
	}
	return out;
};
// A page with no markup only redirects (its `+page.ts` throws); it is not a screen.
const hasMarkup = (page: string) => withoutScripts(source(page)).trim() !== '';
const all = GROUPS.flatMap((g) => pages(join(ROOT, g))).filter(hasMarkup).sort();
// A page that renders a `…Screen.svelte` — co-located, or shared from
// `$lib/components/<dir>` — lays out through whatever that component renders,
// so the component is read too.
const usesSharedLayout = (page: string) => {
	const own = source(page);
	const local = own.match(/import \w+ from '\.\/(\w+Screen\.svelte)'/);
	const shared = own.match(/import \{[^}]*\b(\w+Screen)\b[^}]*\} from '\$lib\/components\/(\w+)'/);
	// A screen shared from a feature directory (`$lib/<feature>/FooScreen.svelte`), for a
	// screen two windows render.
	const feature = own.match(/import \w+ from '\$lib\/([\w-]+)\/(\w+\.svelte)'/);
	const delegate = local
		? source(join(dirname(page), local[1]))
		: shared
			? readFileSync(join('src/lib/components', shared[2], `${shared[1]}.svelte`), 'utf8')
			: feature
				? readFileSync(join('src/lib', feature[1], feature[2]), 'utf8') + featureShell(feature[1], feature[2])
				: '';
	const text = own + delegate;
	return /<Screen[\s>]/.test(text) || rendersRokkitShell(text) || rendersSharedShell(text);
};
// A feature screen may draw its shell through a sibling `…Shell.svelte`
// (`FooScreen` → `FooShell` → `ShellScreen`); that sibling is read too.
const featureShell = (dir: string, file: string) => {
	const shell = readFileSync(join('src/lib', dir, file), 'utf8').match(/import \w+ from '\.\/(\w+Shell\.svelte)'/);
	return shell ? readFileSync(join('src/lib', dir, shell[1]), 'utf8') : '';
};
// D87: a migrated screen renders rokkit's `ScreenShell` — imported from
// `@rokkit/app`, not a lookalike carrying the same name.
const rendersRokkitShell = (text: string) =>
	/<ScreenShell[\s>]/.test(text) &&
	/import\s*\{[^}]*\bScreenShell\b[^}]*\}\s*from\s*['"]@rokkit\/app['"]/.test(text);
// D87: `@sensei/ui`'s ShellScreen is rokkit's shell with the host's glyph mode and
// panel store wired in — the shared layout a screen renders instead of rokkit's own.
const rendersSharedShell = (text: string) =>
	/<ShellScreen[\s>]/.test(text) &&
	/import\s*\{[^}]*\bShellScreen\b[^}]*\}\s*from\s*['"]@sensei\/ui['"]/.test(text);

describe('screens use a shared screen layout (#293, D87)', () => {
	it('every screen uses Screen, or rokkit’s ScreenShell', () => {
		expect(all.filter((p) => !usesSharedLayout(p))).toEqual([]);
	});

	it('the window layouts do not scroll — each screen body is the one scroller', () => {
		const windows = [
			'(observatory)/+layout.svelte',
			'(workspace)/workspace/[id]/+layout.svelte',
			'(preferences)/settings/+layout.svelte',
		];
		const scrolling = windows.filter((layout) => {
			const markup = withoutScripts(source(layout));
			const main = markup.match(/<main\b[^>]*>/)?.[0];
			expect(main, layout).toBeDefined();
			return /overflow-(auto|scroll|y-auto|y-scroll)\b/.test(main!);
		});
		expect(scrolling).toEqual([]);
	});
});

// #118: a shell root is `height: 100%` (rokkit) / `h-full` (Screen), so it
// resolves against its parent — every layout link between the window and the
// screen must carry definite height: a flex item needs `min-h-0` to shrink
// below its content, a plain block needs `h-full`. One link without them and
// the shell grows with its content until the window clips it: no element in
// the chain is a scroller any more (the workspace window layout lost exactly
// these classes when the shell landed).
const classAttr = (tag: string) => tag.match(/\bclass="([^"]*)"/)?.[1] ?? '';
const tagsOf = (file: string) =>
	[...withoutScripts(source(file)).matchAll(/<[^>]+>/g)].map((m) => m[0]);
const classOfTag = (file: string, tagStart: RegExp, needle: string) =>
	classAttr(tagsOf(file).find((t) => tagStart.test(t) && t.includes(needle)) ?? '');
// The class on the element immediately wrapping `{@render children()}`.
const classWrappingChildren = (file: string) => {
	const cls = withoutScripts(source(file)).match(
		/class="([^"]*)"[^>]*>\s*\{@render children\(\)\}/,
	)?.[1];
	if (cls === undefined) throw new Error(`${file}: no element wraps {@render children()}`);
	return cls;
};
const hasTokens = (cls: string, ...tokens: string[]) =>
	tokens.every((t) => cls.split(/\s+/).includes(t));

describe('the height chain above every screen is definite (#118)', () => {
	it('the root layout bounds the window content', () => {
		expect(classWrappingChildren('+layout.svelte'), '+layout.svelte children wrapper').toSatisfy(
			(c: string) => hasTokens(c, 'min-h-0', 'flex-1', 'overflow-hidden'),
		);
	});

	it('the (workspace) group layout fills the height it is given', () => {
		expect(classWrappingChildren('(workspace)/+layout.svelte'), '(workspace)/+layout.svelte').toSatisfy(
			(c: string) => hasTokens(c, 'h-full', 'min-h-0'),
		);
	});

	it('the workspace [id] row and main shrink below their content', () => {
		const layout = '(workspace)/workspace/[id]/+layout.svelte';
		const row = withoutScripts(source(layout)).match(/<div class="([^"]*)">\s*<WorkspaceSidebar/)?.[1];
		expect(row, `${layout} sidebar row`).toBeDefined();
		expect(hasTokens(row!, 'flex-1', 'min-h-0', 'overflow-hidden')).toBe(true);
		expect(classOfTag(layout, /^<main/, 'data-component="workspace-main"'), `${layout} main`).toSatisfy(
			(c: string) => hasTokens(c, 'flex-1', 'min-w-0', 'min-h-0', 'overflow-hidden'),
		);
	});

	it('the diagrams layout passes a definite height to its screens', () => {
		const layout = '(workspace)/workspace/[id]/diagrams/+layout.svelte';
		expect(classWrappingChildren(layout), layout).toSatisfy((c: string) =>
			hasTokens(c, 'h-full', 'min-h-0'),
		);
	});

	it('the observatory row and main shrink below their content', () => {
		const layout = '(observatory)/+layout.svelte';
		const row = withoutScripts(source(layout)).match(/<div class="([^"]*)">\s*<ObservatorySidebar/)?.[1];
		expect(row, `${layout} sidebar row`).toBeDefined();
		expect(hasTokens(row!, 'flex-1', 'min-h-0')).toBe(true);
		expect(classOfTag(layout, /^<main/, 'data-component="observatory-main"'), `${layout} main`).toSatisfy(
			(c: string) => hasTokens(c, 'flex-1', 'min-w-0', 'min-h-0', 'overflow-hidden'),
		);
	});

	it('the preferences layouts pass a definite height to the settings main', () => {
		expect(classWrappingChildren('(preferences)/+layout.svelte'), '(preferences)/+layout.svelte').toSatisfy(
			(c: string) => hasTokens(c, 'flex-1', 'min-h-0'),
		);
		const layout = '(preferences)/settings/+layout.svelte';
		expect(classOfTag(layout, /^<div/, 'data-component="settings-shell"'), `${layout} shell`).toSatisfy(
			(c: string) => hasTokens(c, 'h-full', 'min-h-0'),
		);
		expect(classOfTag(layout, /^<main/, 'data-component="settings-main"'), `${layout} main`).toSatisfy(
			(c: string) => hasTokens(c, 'flex-1', 'min-w-0', 'min-h-0', 'overflow-hidden'),
		);
	});

	it('the (config) layout owns the wizard scroll in a bounded flex item', () => {
		const layout = '(config)/+layout.svelte';
		expect(classOfTag(layout, /^<div/, 'overflow-y-auto'), `${layout} scroller`).toSatisfy(
			(c: string) => hasTokens(c, 'flex-1', 'overflow-y-auto'),
		);
	});

	it('the (health) layout main is a bounded flex column', () => {
		const layout = '(health)/+layout.svelte';
		expect(classOfTag(layout, /^<main/, 'flex-col'), `${layout} main`).toSatisfy((c: string) =>
			hasTokens(c, 'flex-1', 'min-h-0', 'flex', 'flex-col'),
		);
	});
});

// #118 root cause 2: rokkit's [data-screen-body] is a block scroller, so a
// fill screen's `flex-1 min-h-0` body child gets indefinite height — its panes
// expand and the outer body scrolls instead of the panes. The shell's own CSS
// makes the body a flex column, so `flex-1`/`min-h-0` children are bounded
// wherever the shell is used: sensei's wrapper (@sensei/ui ShellScreen) and
// this app's stylesheet (which also covers a raw rokkit ScreenShell).
const bodyRule = (css: string) => css.match(/\[data-screen-body\]\s*\{([^}]*)\}/)?.[1] ?? '';
const readOrEmpty = (path: string) => {
	try {
		return readFileSync(path, 'utf8');
	} catch {
		return '';
	}
};

describe('the shell body is a flex column, so fill panes are bounded (#118)', () => {
	it('@sensei/ui ShellScreen ships the flex-column body rule', () => {
		expect(bodyRule(readOrEmpty('../packages/ui/screen-shell.css'))).toMatch(/display\s*:\s*flex/);
		expect(bodyRule(readOrEmpty('../packages/ui/screen-shell.css'))).toMatch(
			/flex-direction\s*:\s*column/,
		);
		expect(bodyRule(readOrEmpty('../packages/ui/screen-shell.css'))).toMatch(
			/scrollbar-gutter\s*:\s*stable/,
		);
	});

	it('the app stylesheet carries the same rule for a raw rokkit shell', () => {
		expect(bodyRule(readOrEmpty('src/app.css'))).toMatch(/display\s*:\s*flex/);
		expect(bodyRule(readOrEmpty('src/app.css'))).toMatch(/flex-direction\s*:\s*column/);
		expect(bodyRule(readOrEmpty('src/app.css'))).toMatch(/scrollbar-gutter\s*:\s*stable/);
	});
});
