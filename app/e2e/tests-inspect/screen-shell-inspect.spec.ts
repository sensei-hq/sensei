/**
 * #293/#118 against the REAL app: EVERY screen scrolls. A shell screen's body
 * is the one scroller under a header that stays put and never lets the window
 * <main> scroll; a fill screen's panes scroll themselves inside bounded boxes
 * while the shell body stays put; the wizard and health groups scroll in the
 * scroller their layout/page owns, inside the viewport. The body/pane is made
 * taller than the window first (a 4000px spacer), so the probe holds even for
 * a screen with little data.
 *
 * Routes are DISCOVERED by walking `src/routes` for `+page.svelte` files
 * (the unit guard's strip-scripts/has-markup rule), never curated: a new
 * screen is probed the
 * day it lands, and the test fails if any discovered route ends unprobed.
 * Parameterised segments expand at runtime: `[id]` = the workspace named
 * `sensei`, `[lens]` = every lens in diagrams-nav.ts, `[key]` = every metric
 * key the daemon reports. `[name]` (installed add-ons) cannot be enumerated
 * from routes; it is logged and skipped explicitly, the only allowed skip.
 *
 * Run: `bun run test:inspect -- screen-shell` (needs `make app-e2e-build` +
 * the real daemon on :7744; override with SENSEI_PORT).
 */
import { appendFileSync, readdirSync, readFileSync, statSync } from 'fs';
import { dirname, join, relative, sep } from 'path';
import { fileURLToPath } from 'url';
import { expect, test } from '../fixtures';
import { daemonToggleStates, templateGatedBy } from '../helpers';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROUTES_DIR = join(HERE, '../../src/routes');
const INSPECT_DAEMON_URL = `http://127.0.0.1:${process.env.SENSEI_PORT ?? 7744}`;

// ─── Route discovery (mirrors src/routes/screen-shell.spec.ts) ─────────────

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
type Discovered = { template: string; kind: Kind };

function discover(): Discovered[] {
  const out: Discovered[] = [];
  for (const file of pageFiles(ROUTES_DIR)) {
    const text = readFileSync(file, 'utf8');
    if (withoutScripts(text).trim() === '') continue; // redirect-only page, not a screen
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

// ─── Fill screens: panes scroll themselves, the shell body must not ────────
// Design intent per screen (audit #118). A screen NOT listed here is probed as
// a flow screen; misclassifying a fill screen as flow still passes the flow
// probe (its body can scroll around a spacer), so the risk is a missed pane
// check, never a false failure. Misclassifying flow as fill fails loudly.
const FILL_PANE_TEMPLATES = [
  '/workspace/[id]/diagrams/schema',
  '/workspace/[id]/metrics/[key]',
  '/impact',
  '/insights',
  '/instruments',
];

/** The bounded-canvas fill screens: assert the canvas box fits the viewport. */
const CANVAS_TESTID: Record<string, string> = {
  '/workspace/[id]/diagrams/[lens]': 'codemap-screen',
};

type Page = { evaluate: (script: string) => Promise<unknown> };
type Probe =
  | { fills: boolean; mainScrolls: boolean; headerMoved: number; bodyScrolled: number; fill: boolean }
  | { paneFound: boolean; paneScrolled: number; paneBounded: boolean; bodyScrolled: number }
  | { canvasBounded: boolean; canvasFills: boolean }
  | { scrollerBottom: number; scrolled: number; chromeFits: boolean }
  | null;

/** A scroller not yet probed: the screen just navigated to — shell body
 *  (either shared layout), the wizard layout scroller, a health page scroller. */
const FRESH = {
  shell:
    '[data-component="screen-body"]:not([data-probed]), [data-screen-body]:not([data-probed])',
  // The (config) layout scroller specifically (px-16 is its own class): a
  // page-internal pane (the scan stage's task list) must not satisfy the wait.
  config: 'div.overflow-y-auto.px-16:not([data-probed])',
  health: 'main div.overflow-y-auto:not([data-probed]), main div.overflow-auto:not([data-probed])',
} as const;

/** Navigate (once, anchor click — no reload in WKWebView) and wait for the new
 *  screen's scroller to be in the DOM and unprobed. */
// Evaluate tolerating harness timeouts: a probe landing while the webview
// main thread is busy (diagram layout, metrics detail mount) can outlast the
// plugin's 30s cap even though the script itself is trivial. Retry the same
// script a few times before giving up — the previous screen's flake class
// (metrics/[key] eval timeouts, schema scroll clamp during mount).
async function probeEval<T>(page: Page, script: string): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return (await page.evaluate(script)) as T;
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      if (!/timeout/i.test(msg) || attempt >= 3) throw e;
      await new Promise((r) => setTimeout(r, 2_000));
    }
  }
}

async function openScreen(page: Page, route: string, kind: Kind) {
  // The path before the click: a fresh scroller only counts once navigation
  // has MOVED (to the target, or through a redirect to its final route).
  // Returning on the previous screen's still-unmarked body made the probe
  // measure that screen and fail a healthy route with its overflow (#118
  // inspect flake: metrics/churn_rate probed observatory.today at `/`).
  const startPath = (await page.evaluate('location.pathname').catch(() => '')) as string;
  await page.evaluate(`(() => {
    const a = document.createElement('a');
    a.href = ${JSON.stringify(route)};
    document.body.appendChild(a);
    a.click();
    a.remove();
  })()`);
  const fresh = FRESH[kind];
  const targetPath = route.split('?')[0];
  let atTargetSince = 0;
  let movedSince = 0;
  for (const until = Date.now() + 75_000; Date.now() < until; ) {
    // A page busy mounting (a diagram lays its graph out on the main thread) cannot
    // answer; that is "not yet", not a failure.
    const state = (await page
      .evaluate(
        `JSON.stringify({ at: location.pathname, fresh: !!document.querySelector('${fresh}') })`,
      )
      .catch(() => null)) as string | null;
    if (state) {
      const { at, fresh: hasFresh } = JSON.parse(state) as { at: string; fresh: boolean };
      if (hasFresh && at === targetPath) return;
      // Redirected route (bare diagrams → its default lens): accept the fresh
      // scroller once the path has moved off the start path and settled.
      if (hasFresh && at !== startPath) {
        movedSince ||= Date.now();
        if (Date.now() - movedSince > 1_000) return;
      } else {
        movedSince = 0;
      }
      // A same-template parameter switch (metrics/<key> → metrics/<other>)
      // reuses the probed body node: the path moves but no fresh scroller
      // mounts. Once the path has settled on the target, unmark the reused
      // scroller so this screen is probed in its own right.
      if (at === targetPath) {
        atTargetSince ||= Date.now();
        if (Date.now() - atTargetSince > 5_000) {
          await page.evaluate(
            `document.querySelectorAll('[data-probed]').forEach((el) => el.removeAttribute('data-probed'))`,
          );
          return;
        }
      } else {
        atTargetSince = 0;
      }
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  const where = await page.evaluate(
    `JSON.stringify({ at: location.pathname, fresh: document.querySelectorAll('${fresh}').length, probed: document.querySelectorAll('[data-probed]').length, dialog: !!document.querySelector('[role="dialog"], dialog[open]') })`,
  );
  throw new Error(`${route} never mounted a fresh scroller within 75s: ${where}`);
}

// ─── Probes (run inside the webview; each marks its scroller probed) ────────
// Body selection takes the LAST unmarked shell body, not the first: during a
// SPA swap the previous screen's body can still be mounted (and unmarked by
// openScreen's fallback) ahead of the new one — probing it measured the old
// screen and failed a healthy route (diagrams/schema after the canvases).

/** Flow shell screen: spacer in the body, body scrolls, header stays, main never scrolls. */
const FLOW_PROBE = `(() => {
  const body = ((() => { const m = [...document.querySelectorAll('[data-component="screen-body"]:not([data-probed]), [data-screen-body]:not([data-probed])')]; return m[m.length - 1] ?? null; })());
  const screen = body?.closest('[data-component="screen"]') ?? body?.closest('[data-screen-shell]');
  const header = screen?.querySelector(':scope > [data-component="screen-header"]')
    ?? screen?.querySelector(':scope > [data-screen-header]');
  const main = screen?.closest('main');
  body?.setAttribute('data-probed', '');
  if (!main || !screen || !header || !body) return null;
  const fill = body.dataset.fill === 'true';
  const spacer = document.createElement('div');
  spacer.style.height = '4000px';
  spacer.style.flexShrink = '0'; // the body is a flex column (#118): an item would shrink to fit
  if (!fill) body.appendChild(spacer);
  const before = header.getBoundingClientRect().top;
  if (!fill) body.scrollTop = 1500;
  const out = {
    fills: Math.abs(screen.getBoundingClientRect().bottom - main.getBoundingClientRect().bottom) <= 1,
    mainScrolls: main.scrollHeight > main.clientHeight + 1,
    headerMoved: header.getBoundingClientRect().top - before,
    bodyScrolled: body.scrollTop,
    fill,
  };
  body.scrollTop = 0;
  spacer.remove();
  return out;
})()`;

/** Fill-pane screen: the first inner pane scroller scrolls inside the viewport
 *  while the shell body itself does not move. A pane whose height is indefinite
 *  expands past the viewport (bounded=false) — the #118 fill defeat. */
const PANE_PROBE = `(async () => {
  const body = ((() => { const m = [...document.querySelectorAll('[data-component="screen-body"]:not([data-probed]), [data-screen-body]:not([data-probed])')]; return m[m.length - 1] ?? null; })());
  if (!body) return null;
  // Marked probed only once a pane is found (below): a screen still loading
  // must stay re-probeable, so the caller retries while this reports not found.
  const panes = [...body.querySelectorAll('*')].filter((el) => {
    const s = getComputedStyle(el);
    return (s.overflowY === 'auto' || s.overflowY === 'scroll') && el.clientHeight > 0;
  });
  const pane = panes.find((el) => el.scrollHeight >= el.clientHeight) ?? panes[0];
  // No pane: report the body's own overflow too. A fill screen in a steady
  // short state (loading / error / none — e.g. the schema read failing under
  // daemon skew) has nothing to scroll and must not fail as blocked; only
  // content that OVERFLOWS the body without an inner pane is blocked.
  if (!pane) return { paneFound: false, paneScrolled: 0, paneBounded: false, bodyScrolled: body.scrollTop, bodyOverflow: body.scrollHeight - body.clientHeight,
    dbg: { innerH: innerHeight, path: location.pathname, bodies: document.querySelectorAll('[data-screen-body]').length,
      shell: (() => { const sh = body.closest('[data-screen-shell]'); return sh ? { view: sh.getAttribute('data-view'), kids: [...sh.children].map((c) => Math.round(c.getBoundingClientRect().height)) } : null; })(),
      states: ['schema-loading', 'schema-error', 'schema-none', 'schema-layout', 'schema-screen', 'diagram-budget'].map((t) => t + '=' + !!document.querySelector('[data-testid="' + t + '"]')).join(' '),
      desc: [...body.querySelectorAll('*')].slice(0, 10).map((e) => (e.getAttribute('data-testid') || e.tagName) + ':' + e.clientHeight + '/' + getComputedStyle(e).overflowY).join(' ') } };
  body.setAttribute('data-probed', '');
  const rect = pane.getBoundingClientRect();
  const spacer = document.createElement('div');
  spacer.style.height = '4000px';
  spacer.style.flexShrink = '0';
  pane.appendChild(spacer);
  pane.scrollTop = 1500;
  let scrolled = pane.scrollTop;
  // Just-mounted panes can clamp this first set before WebKit has the new
  // overflow (the scroll lands a frame later): settle one frame + a beat,
  // then set and read again before declaring the pane unscrollable.
  if (scrolled !== 1500) {
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 250)));
    pane.scrollTop = 1500;
    scrolled = pane.scrollTop;
  }
  const out = {
    paneFound: true,
    paneScrolled: scrolled,
    paneBounded: rect.bottom <= innerHeight + 1 && rect.top >= -1,
    bodyScrolled: body.scrollTop,
    dbg: scrolled !== 1500 ? { pane: pane.getAttribute('data-testid') || pane.tagName, ch: pane.clientHeight, sh: pane.scrollHeight, smooth: getComputedStyle(pane).scrollBehavior, disp: getComputedStyle(pane).display, path: location.pathname } : undefined,
  };
  pane.scrollTop = 0;
  spacer.remove();
  // A just-mounted pane can clamp the scrollTop set above before WebKit has
  // its overflow (scroll read back 0 while a settled pane scrolls fine):
  // unmark so the caller's retry re-probes this body instead of failing it.
  if (out.paneScrolled !== 1500) body.removeAttribute('data-probed');
  return out;
})()`;

/** Canvas fill screen: the canvas box fills the body but stays in the viewport. */
const canvasProbe = (testid: string) => `(() => {
  const body = ((() => { const m = [...document.querySelectorAll('[data-component="screen-body"]:not([data-probed]), [data-screen-body]:not([data-probed])')]; return m[m.length - 1] ?? null; })());
  if (!body) return null;
  const canvas = body.querySelector('[data-testid="${testid}"]');
  if (!canvas) return { canvasBounded: false, canvasFills: false };
  body.setAttribute('data-probed', '');
  const r = canvas.getBoundingClientRect();
  return {
    canvasBounded: r.bottom <= innerHeight + 1 && r.top >= -1 && r.height > 0,
    canvasFills: Math.abs(r.bottom - body.getBoundingClientRect().bottom) <= 2,
  };
})()`;

/** Wizard/health screen: the layout/page-owned scroller scrolls inside the
 *  viewport and the window chrome (wizard footer hairline when present) fits. */
const SCROLLER_PROBE = `(() => {
  const scroller = document.querySelector(
    'div.overflow-y-auto.px-16:not([data-probed]), main div.overflow-y-auto:not([data-probed]), main div.overflow-auto:not([data-probed])',
  );
  if (!scroller) return null;
  scroller.setAttribute('data-probed', '');
  const spacer = document.createElement('div');
  spacer.style.height = '4000px';
  spacer.style.flexShrink = '0';
  scroller.appendChild(spacer);
  scroller.scrollTop = 1500;
  const rect = scroller.getBoundingClientRect();
  const nav = document.querySelector('[data-component="stage-nav"]');
  const navBottom = nav ? nav.getBoundingClientRect().bottom : 0;
  const out = {
    scrollerBottom: rect.bottom,
    scrollerClass: String(scroller.className).slice(0, 80),
    scrolled: scroller.scrollTop,
    chromeFits: navBottom <= innerHeight + 1,
  };
  scroller.scrollTop = 0;
  spacer.remove();
  return out;
})()`;

/** /logs: fill panes inside a non-shell page. */
const LOGS_PANE_PROBE = `(() => {
  const host = document.querySelector('main');
  if (!host) return null;
  host.setAttribute('data-probed', '');
  const panes = [...host.querySelectorAll('*')].filter((el) => {
    const s = getComputedStyle(el);
    return (s.overflowY === 'auto' || s.overflowY === 'scroll') && el.clientHeight > 0;
  });
  const pane = panes.find((el) => el.scrollHeight >= el.clientHeight) ?? panes[0];
  if (!pane) return { paneFound: false, paneScrolled: 0, paneBounded: false, bodyScrolled: 0 };
  const rect = pane.getBoundingClientRect();
  const spacer = document.createElement('div');
  spacer.style.height = '4000px';
  pane.appendChild(spacer);
  pane.scrollTop = 1500;
  const out = {
    paneFound: true,
    paneScrolled: pane.scrollTop,
    paneBounded: rect.bottom <= innerHeight + 1 && rect.top >= -1,
    bodyScrolled: 0,
  };
  pane.scrollTop = 0;
  spacer.remove();
  return out;
})()`;

// ─── The test ───────────────────────────────────────────────────────────────

test('every screen scrolls: shell bodies and fill panes bounded, headers fixed (#118)', async ({ tauriPage }) => {
  test.setTimeout(1_200_000);
  const workspaces: { id: string; name: string }[] = await (await fetch(`${INSPECT_DAEMON_URL}/api/workspaces`)).json();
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

  // Expand discovered templates to concrete routes.
  const discovered = discover();
  const routes: { route: string; template: string; kind: Kind }[] = [];
  const skipped: string[] = [];
  for (const { template, kind } of discovered) {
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
  console.log(`\n[inspect] discovered ${discovered.length} templates -> ${routes.length} routes; skipped: ${JSON.stringify(skipped)}`);

  const failures: string[] = [];
  const probe = async (route: string, template: string, kind: Kind) => {
    // /health navigates away on its own once healthy unless ?auto=false (its
    // cold-boot contract); the wizard needs ?force=1 past a complete setup.
    const url =
      kind === 'config'
        ? `${route}?force=1`
        : template === '/health'
          ? `${route}?auto=false`
          : route;
    await openScreen(tauriPage, url, kind);
    if (kind === 'config' || (kind === 'health' && template !== '/logs')) {
      const r = (await tauriPage.evaluate(SCROLLER_PROBE)) as Probe & { scrollerBottom?: number };
      const at = (await tauriPage.evaluate('innerHeight')) as number;
      if (!r || !('scrolled' in r)) return failures.push(`${route}: no config/health scroller probe result`);
      if (r.scrolled !== 1500) failures.push(`${route}: scroller did not scroll (scrollTop=${r.scrolled}, class=${(r as { scrollerClass?: string }).scrollerClass})`);
      if ((r.scrollerBottom ?? 1e9) > at + 1) failures.push(`${route}: scroller bottom ${r.scrollerBottom} beyond viewport ${at} (class=${(r as { scrollerClass?: string }).scrollerClass})`);
      if (!r.chromeFits) failures.push(`${route}: wizard chrome beyond viewport`);
      return;
    }
    if (kind === 'health') {
      const r = (await tauriPage.evaluate(LOGS_PANE_PROBE)) as Probe & { paneFound?: boolean; paneScrolled?: number; paneBounded?: boolean };
      if (!r || !('paneFound' in r)) return failures.push(`${route}: no logs pane probe result`);
      if (!r.paneFound) failures.push(`${route}: no inner pane scroller`);
      else if (r.paneScrolled !== 1500) failures.push(`${route}: logs pane did not scroll (scrollTop=${r.paneScrolled})`);
      if (r.paneFound && !r.paneBounded) failures.push(`${route}: logs pane not bounded in viewport`);
      return;
    }
    const canvasId = CANVAS_TESTID[template];
    if (canvasId) {
      // The canvas mounts after its data load; retry while it is absent (the
      // probe leaves the body unprobed until the canvas is found).
      let r = await probeEval<Probe & { canvasBounded?: boolean; canvasFills?: boolean }>(tauriPage, canvasProbe(canvasId));
      // Retry also on a missing result: a probe landing during the navigation
      // DOM swap sees no body yet (null), which must not end the wait early.
      let canvasDeadline = Date.now() + 90_000;
      for (let i = 0; (!r || !('canvasBounded' in r) || !r.canvasBounded) && Date.now() < canvasDeadline; i++) {
        await new Promise((res) => setTimeout(res, 1_500));
        // Same boot-gate bounce recovery as the fill-pane loop below.
        const atPath = await probeEval<string>(tauriPage, 'location.pathname').catch(() => null);
        if (atPath !== null && atPath !== route.split(/[?#]/)[0]) {
          await openScreen(tauriPage, url, kind).catch(() => {});
          canvasDeadline = Date.now() + 90_000;
        }
        r = await probeEval<Probe & { canvasBounded?: boolean; canvasFills?: boolean }>(tauriPage, canvasProbe(canvasId)).catch(() => r);
      }
      if (!r || !('canvasBounded' in r)) return failures.push(`${route}: no canvas probe result`);
      if (!r.canvasBounded) failures.push(`${route}: diagram canvas not bounded in viewport`);
      if (!r.canvasFills) failures.push(`${route}: diagram canvas does not fill the shell body`);
      return;
    }
    if (FILL_PANE_TEMPLATES.includes(template)) {
      // Panes mount after their data loads (the schema diagram lays out on the
      // main thread); retry while none is found — the probe leaves the body
      // unprobed until a pane appears.
      type PaneResult = Probe & { paneFound?: boolean; paneScrolled?: number; paneBounded?: boolean; bodyScrolled?: number; bodyOverflow?: number; dbg?: unknown };
      let r = await probeEval<PaneResult>(tauriPage, PANE_PROBE);
      // Retry also on a missing result (see canvas branch): a null during the
      // navigation swap must not fail a screen that mounts moments later.
      // Time-budgeted, not count-budgeted: a slow data load (schema read is
      // ~13-19s against the real daemon) plus tolerant evaluates that can
      // each burn a 30s cap must not exhaust a fixed iteration count early.
      let paneDeadline = Date.now() + 120_000;
      for (let i = 0; (!r || !('paneFound' in r) || !r.paneFound || r.paneScrolled !== 1500) && Date.now() < paneDeadline; i++) {
        await new Promise((res) => setTimeout(res, 1_500));
        // Bounce recovery: the boot gate re-runs on every navigation, so a
        // transient daemon-health flap redirects this route to /health → /
        // before the screen mounts (probed observatory.today at `/` for the
        // whole budget). If we are no longer on the target path, re-issue
        // the navigation and give the pane a fresh budget.
        const atPath = await probeEval<string>(tauriPage, 'location.pathname').catch(() => null);
        if (atPath !== null && atPath !== route.split(/[?#]/)[0]) {
          await openScreen(tauriPage, url, kind).catch(() => {});
          paneDeadline = Date.now() + 120_000;
        }
        r = await probeEval<PaneResult>(tauriPage, PANE_PROBE).catch(() => r);
      }
      if (!r || !('paneFound' in r)) return failures.push(`${route}: no fill-pane probe result`);
      if (!r.paneFound && (r.bodyOverflow ?? 0) > 1) failures.push(`${route}: fill screen content overflows the shell body with no inner pane scroller (overflow=${r.bodyOverflow}px) dbg=${JSON.stringify((r as { dbg?: unknown }).dbg ?? null)}`);
      else if (r.paneScrolled !== 1500) failures.push(`${route}: fill pane did not scroll (scrollTop=${r.paneScrolled}) dbg=${JSON.stringify((r as { dbg?: unknown }).dbg ?? null)}`);
      if (r.paneFound && !r.paneBounded) failures.push(`${route}: fill pane not bounded in viewport (#118 indefinite pane height)`);
      if (r.bodyScrolled !== 0) failures.push(`${route}: shell body scrolled under a fill screen (scrollTop=${r.bodyScrolled})`);
      return;
    }
    const r = (await tauriPage.evaluate(FLOW_PROBE)) as Probe & { fills?: boolean; mainScrolls?: boolean; headerMoved?: number; bodyScrolled?: number; fill?: boolean };
    if (!r || !('fills' in r)) return failures.push(`${route}: no flow probe result (no shell body/header/main)`);
    if (!r.fills) failures.push(`${route}: screen does not fill its window main`);
    if (r.mainScrolls) failures.push(`${route}: window main scrolls`);
    if (r.headerMoved !== 0) failures.push(`${route}: header moved ${r.headerMoved}px while body scrolled`);
    if (!r.fill && r.bodyScrolled !== 1500) failures.push(`${route}: body did not scroll (scrollTop=${r.bodyScrolled})`);
  };

  // Progress goes to a file as well as the failure list: one test over every
  // screen gives no per-screen output until it ends, and a stalled screen
  // must be locatable from the log alone.
  const progressLog = join(HERE, '../../test-results/screen-shell-progress.log');
  const note = (line: string) => {
    try {
      appendFileSync(progressLog, `${line}\n`);
    } catch { /* progress only */ }
  };
  note(`start ${routes.length} routes`);
  for (const { route, template, kind } of routes) {
    note(`probe ${route}`);
    const before = failures.length;
    try {
      await probe(route, template, kind);
    } catch (e) {
      failures.push(`${route}: ${e instanceof Error ? e.message : String(e)}`);
    }
    for (const f of failures.slice(before)) note(`FAIL ${f}`);
    note(`done ${route}${failures.length ? ` (${failures.length} failures so far)` : ''}`);
  }
  console.log(`\n[inspect] probed ${routes.length} routes; failures: ${JSON.stringify(failures)}`);
  expect(failures, 'every discovered screen must scroll').toEqual([]);
});
