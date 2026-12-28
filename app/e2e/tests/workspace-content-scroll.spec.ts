/**
 * Workspace content scrolls inside its own scroller — independent of the
 * sidebar, titlebar and window (regression guard).
 *
 * The workspace height chain must be definite at every link (root
 * overflow-hidden wrapper → (workspace) group layout → [id] layout →
 * <main>): an auto-height link lets the screen shell grow with its
 * content until the window clips the bottom and NO scroller exists —
 * metrics/sessions content below the fold was unreachable. The unit
 * guard in src/routes/screen-shell.spec.ts pins the classes; this spec
 * proves the behavior in the real webview: the screen body's own
 * scroller ([data-screen-body] on ShellScreen pages, [data-component=
 * "screen-body"] on legacy Screen pages) stays inside the viewport,
 * scrolls to a deterministic tall spacer at its end, and scrolling it
 * does not move the sidebar or titlebar.
 *
 * Assertions are relative to `window.innerHeight` (the Tauri adapter
 * exposes no setViewportSize); the spacer makes the content taller
 * than any viewport, so the assertions hold at any window size and
 * regardless of how much real data the seeded workspace has.
 */
import { test, expect, type TauriPageLike } from '../fixtures';
import { navigateTo, navigateToScreen, DAEMON_URL } from '../helpers';

type Workspace = { id: string; name: string };

async function safeJson<T>(url: string, fallback: T): Promise<T> {
  try {
    const res = await fetch(url);
    if (!res.ok) return fallback;
    const text = await res.text();
    return text ? (JSON.parse(text) as T) : fallback;
  } catch {
    return fallback;
  }
}

async function pickTestWorkspace(): Promise<Workspace | null> {
  const body = await safeJson<Workspace[] | { workspaces: Workspace[] }>(
    `${DAEMON_URL}/api/workspaces`,
    [],
  );
  const list: Workspace[] = Array.isArray(body) ? body : (body.workspaces ?? []);
  for (const name of ['sensei', 'rokkit']) {
    const p = list.find((x) => x.name === name);
    if (p) return p;
  }
  return list[0] ?? null;
}

type ScrollProbe = {
  found: boolean;
  canScroll: boolean;
  scrollTop: number;
  viewport: number;
  scrollerBottom: number;
  spacerBottom: number;
  sideMoved: boolean | null;
  titleMoved: boolean | null;
};

async function probeContentScroll(page: TauriPageLike): Promise<ScrollProbe> {
  return (await page.evaluate(
    `(function () {
      var scroller =
        document.querySelector('[data-screen-body]') ||
        document.querySelector('[data-component="screen-body"]');
      if (!scroller) return { found: false };
      var sidebar = document.querySelector('[data-component="workspace-sidebar"]');
      var titlebar = document.querySelector('[data-component="workspace-titlebar"]');
      var sideBefore = sidebar ? sidebar.getBoundingClientRect() : null;
      var titleBefore = titlebar ? titlebar.getBoundingClientRect() : null;
      var spacer = document.createElement('div');
      spacer.setAttribute('data-e2e-scroll-spacer', '1');
      spacer.style.height = '3000px';
      (scroller.firstElementChild || scroller).appendChild(spacer);
      var canScroll = scroller.scrollHeight > scroller.clientHeight;
      scroller.scrollTop = scroller.scrollHeight;
      var scrollerRect = scroller.getBoundingClientRect();
      var spacerRect = spacer.getBoundingClientRect();
      var sideAfter = sidebar ? sidebar.getBoundingClientRect() : null;
      var titleAfter = titlebar ? titlebar.getBoundingClientRect() : null;
      return {
        found: true,
        canScroll: canScroll,
        scrollTop: scroller.scrollTop,
        viewport: window.innerHeight,
        scrollerBottom: scrollerRect.bottom,
        spacerBottom: spacerRect.bottom,
        sideMoved:
          sideBefore && sideAfter
            ? sideAfter.top !== sideBefore.top || sideAfter.height !== sideBefore.height
            : null,
        titleMoved:
          titleBefore && titleAfter ? titleAfter.top !== titleBefore.top : null,
      };
    })()`,
  )) as ScrollProbe;
}

function expectScrollableContent(result: ScrollProbe): void {
  expect(result.found, 'screen body scroller exists').toBe(true);
  // The discriminating pair: with a broken (auto-height) chain the
  // scroller grows to fit the spacer — it cannot scroll and its bottom
  // lands below the viewport, clipped by the root overflow-hidden shell.
  expect(result.canScroll, 'content taller than the viewport scrolls').toBe(true);
  expect(result.scrollerBottom).toBeLessThanOrEqual(result.viewport + 1);
  expect(result.scrollTop).toBeGreaterThan(0);
  // The end of the content is reachable: scrolled to the bottom, the
  // spacer's end sits inside the scroller's own viewport.
  expect(result.spacerBottom).toBeLessThanOrEqual(result.scrollerBottom + 1);
  // Independence: scrolling content never moves sidebar or titlebar.
  expect(result.sideMoved).toBe(false);
  expect(result.titleMoved).toBe(false);
}

test.describe('workspace content scrolls independently of sidebar/navigation', () => {
  test.setTimeout(180_000);

  test('metrics (ShellScreen): body scroller stays in viewport and scrolls', async ({
    tauriPage,
  }) => {
    const workspace = await pickTestWorkspace();
    if (!workspace) {
      test.skip(true, 'no workspaces registered');
      return;
    }
    await navigateToScreen(
      tauriPage,
      `/workspace/${workspace.id}/metrics`,
      '[data-component="workspace-shell"]',
    );
    expectScrollableContent(await probeContentScroll(tauriPage));
  });

  test('sessions (legacy Screen): body scroller stays in viewport and scrolls', async ({
    tauriPage,
  }) => {
    const workspace = await pickTestWorkspace();
    if (!workspace) {
      test.skip(true, 'no workspaces registered');
      return;
    }
    await navigateTo(tauriPage, `/workspace/${workspace.id}/sessions`);
    await tauriPage.waitForSelector('[data-testid="workspace-sessions"]', 15_000);
    expectScrollableContent(await probeContentScroll(tauriPage));
  });
});
