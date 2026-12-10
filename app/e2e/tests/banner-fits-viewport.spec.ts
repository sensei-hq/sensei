/**
 * #4: the daemon banner must not push full-height content below the fold.
 * With the banner visible, the wizard footer (Next) and the rail stay inside
 * the viewport, and the health page never scrolls at document level.
 *
 * The banner is forced through the dev-only state hook (`__sensei_state__`,
 * same injection style as settings-metrics.spec.ts): setting
 * `appState.configError` drives `daemonBanner` in the root layout.
 * No existing e2e precedent forces a banner — this is the first.
 * Assertions are relative to `window.innerHeight`: the Tauri page adapter
 * exposes no `setViewportSize`, and the invariant (footer inside the
 * viewport, page never scrolls) is size-agnostic. The forcing happens after
 * navigation, on a settled page — evaluating during beforeEach races the
 * webview and times out.
 */
import { test, expect, type TauriPageLike } from '../fixtures';
import { navigateTo, seedSetupComplete, startAtWelcome } from '../helpers';

async function forceBanner(page: TauriPageLike): Promise<void> {
  const info = await page.evaluate(
    `(function(){ var s = window.__sensei_state__; if (!s) return 'no-state'; var a = s.appState; if (!a) return 'no-appState'; try { a.configError = 'e2e forced banner'; return 'set-ok:' + String(a.configError); } catch (e) { return 'set-threw:' + String(e); } })()`,
  );
  if (info !== 'set-ok:e2e forced banner') {
    throw new Error(`forceBanner diagnostic: ${JSON.stringify(info)}`);
  }
}

test.beforeEach(async ({ tauriPage }) => {
  await seedSetupComplete(tauriPage);
});

test.describe('banner fits the viewport', () => {
  test.setTimeout(180_000);

  test('wizard: Next button and rail stay inside the viewport with the banner', async ({ tauriPage }) => {
    await startAtWelcome(tauriPage);
    await forceBanner(tauriPage);
    await expect(tauriPage.locator('[data-daemon-banner]')).toBeVisible();

    const viewport = (await tauriPage.evaluate(`window.innerHeight`)) as number;

    const next = tauriPage.locator('[data-component="stage-nav"] [data-action="next"]');
    await expect(next).toBeVisible();
    const nextBox = await next.boundingBox();
    expect(nextBox).not.toBeNull();
    expect(nextBox!.y + nextBox!.height).toBeLessThanOrEqual(viewport);

    const railBox = await tauriPage.locator('[data-testid="rail"]').boundingBox();
    expect(railBox).not.toBeNull();
    expect(railBox!.y + railBox!.height).toBeLessThanOrEqual(viewport);
  });

  test('health page: the scroll container stays inside the viewport with the banner', async ({ tauriPage }) => {
    // ?auto=false holds HealthView (it auto-leaves to / when healthy).
    await navigateTo(tauriPage, '/health?auto=false');
    await forceBanner(tauriPage);
    await expect(tauriPage.locator('[data-daemon-banner]')).toBeVisible();

    // `html, body { overflow: hidden }`, so document scrollHeight is vacuous;
    // the invariant is the page's own scroll container bottom inside the
    // viewport (it scrolls internally rather than pushing content out).
    const viewport = (await tauriPage.evaluate(`window.innerHeight`)) as number;
    const containerBottom = (await tauriPage.evaluate(
      `(function(){ var el = document.querySelector('.overflow-y-auto'); return el ? el.getBoundingClientRect().bottom : -1; })()`,
    )) as number;
    expect(containerBottom).toBeGreaterThan(0);
    expect(containerBottom).toBeLessThanOrEqual(viewport);
  });
});
