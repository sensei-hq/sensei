/**
 * Console errors, screen by screen, against the REAL daemon (user, 2026-10-27:
 * keep track of console errors; zero-error goal 2026-12-31). Visits EVERY
 * discovered screen with the console watched and reports what each one logged;
 * any error — console.error, uncaught exception, failed fetch, failed resource
 * (404 icon/image loads included) — fails it.
 *
 * Routes are DISCOVERED from `src/routes` (same walk as the screen-shell
 * probe), never curated: a new screen is watched the day it lands.
 * Parameterised segments expand at runtime: `[id]` = the workspace named
 * `sensei`, `[lens]` = every diagram lens, `[key]` = every metric key.
 * `[name]` (installed add-ons) is the one logged skip.
 *
 * Run: `bun run test:inspect -- console-errors` (needs `make app-e2e-build` +
 * the real daemon on :7744; override with SENSEI_PORT).
 */
import { readdirSync, readFileSync, statSync } from 'fs';
import { dirname, join, relative, sep } from 'path';
import { fileURLToPath } from 'url';
import { expect, test } from '../fixtures';
import { daemonToggleStates, navigateTo, takeConsoleErrors, templateGatedBy, watchConsole } from '../helpers';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROUTES_DIR = join(HERE, '../../src/routes');
const INSPECT_DAEMON_URL = `http://127.0.0.1:${process.env.SENSEI_PORT ?? 7744}`;

// ─── Route discovery (mirrors screen-shell-inspect.spec.ts) ────────────────

const withoutScripts = (text: string) => {
  let out = text;
  for (let prev = ''; prev !== out; ) {
    prev = out;
    out = out.replace(/<script\b[\s\S]*?<\/script[^>]*>/gi, '');
  }
  return out;
};

function pageFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return pageFiles(path);
    return name === '+page.svelte' ? [path] : [];
  });
}

type Kind = 'shell' | 'config' | 'health';

function discover(): { template: string; kind: Kind }[] {
  const out: { template: string; kind: Kind }[] = [];
  for (const file of pageFiles(ROUTES_DIR)) {
    if (withoutScripts(readFileSync(file, 'utf8')).trim() === '') continue;
    const rel = relative(ROUTES_DIR, file).split(sep).join('/');
    const kind: Kind = rel.startsWith('(config)/')
      ? 'config'
      : rel.startsWith('(health)/')
        ? 'health'
        : 'shell';
    const segments = rel
      .replace(/\/\+page\.svelte$/, '')
      .split('/')
      .filter((s) => !(s.startsWith('(') && s.endsWith(')')));
    out.push({ template: `/${segments.join('/')}`.replace(/\/$/, '') || '/', kind });
  }
  return out.sort((a, b) => a.template.localeCompare(b.template));
}

function diagramLenses(): string[] {
  const nav = readFileSync(
    join(ROUTES_DIR, '(workspace)/workspace/[id]/diagrams/diagrams-nav.ts'),
    'utf8',
  );
  return [...nav.matchAll(/lens:\s*'([a-z]+)'/g)].map((m) => m[1]);
}

// ─── The test ───────────────────────────────────────────────────────────────

test('no screen logs a console error', async ({ tauriPage }) => {
  test.setTimeout(1_200_000);
  const workspaces: { id: string; name: string }[] = await (
    await fetch(`${INSPECT_DAEMON_URL}/api/workspaces`)
  ).json();
  const sensei = workspaces.find((p) => p.name === 'sensei');
  test.skip(!sensei, 'no sensei workspace on this daemon');
  const toggleStates = await daemonToggleStates(INSPECT_DAEMON_URL);
  const metricKeys: string[] =
    toggleStates['metrics-impact'] === false
      ? []
      : (
          await (
            await fetch(`${INSPECT_DAEMON_URL}/api/workspaces/${sensei!.id}/metrics`)
          ).json()
        ).metrics.map((m: { metric: string }) => m.metric);
  const lenses = diagramLenses();
  expect(lenses.length, 'diagram lenses discovered').toBeGreaterThan(0);

  const routes: { route: string; template: string; kind: Kind }[] = [];
  const skipped: string[] = [];
  for (const { template, kind } of discover()) {
    if (template.includes('[name]')) {
      skipped.push(`${template} (installed add-on instance not enumerable from routes)`);
      continue;
    }
    const gatedBy = templateGatedBy(template, toggleStates);
    if (gatedBy) {
      skipped.push(`${template} (module ${gatedBy} off)`);
      continue;
    }
    if (template.includes('[key]') && metricKeys.length === 0) {
      skipped.push(`${template} (daemon reports no metric keys)`);
      continue;
    }
    const expansions: string[] = [template];
    const expand = (segment: string, values: string[]) => {
      for (let i = expansions.length - 1; i >= 0; i--) {
        if (!expansions[i].includes(segment)) continue;
        const base = expansions[i];
        expansions.splice(i, 1, ...values.map((v) => base.replace(segment, v)));
      }
    };
    expand('[id]', [sensei!.id]);
    expand('[lens]', lenses);
    expand('[key]', metricKeys);
    for (const route of expansions) routes.push({ route, template, kind });
  }
  console.log(`\n[inspect] discovered routes: ${routes.length}; skipped: ${JSON.stringify(skipped)}`);

  await watchConsole(tauriPage);
  await takeConsoleErrors(tauriPage); // what the boot logged is its own row
  const report: Record<string, string[]> = {};
  for (const { route, template, kind } of routes) {
    const url =
      kind === 'config' ? `${route}?force=1` : template === '/health' ? `${route}?auto=false` : route;
    await navigateTo(tauriPage, url);
    // Dwell so slow loads (diagrams lay out on the main thread) log what they log.
    await new Promise((r) => setTimeout(r, 2_500));
    const errs = await takeConsoleErrors(tauriPage);
    if (errs.length) report[route] = [...new Set(errs.map((e) => `${e.kind}: ${e.text}`))];
  }
  console.log(`\n[inspect] console errors ${JSON.stringify(report, null, 1)}`);
  expect(report).toEqual({});
});
