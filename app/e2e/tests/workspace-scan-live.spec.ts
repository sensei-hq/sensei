/**
 * Scan-live E2E (#120) — the Settings add-root path must stream like the
 * startup wizard.
 *
 * Regression being pinned: remove a root in Settings, re-add it, and the
 * scan screen sat static — no live counts, no Next/progress, and the
 * sidebar mini read as a cut-off "Indexing…". Root causes were layered
 * (dead SSE transport in WKWebView, a reconnect hydrate zeroing live
 * counts, and `/api/workspaces` carrying neither `status` nor
 * `expected_files`); this spec asserts the user-visible end state on
 * BOTH entry paths (wizard scan stage and Settings re-add):
 *
 *   1. The full scan view shows real file totals (completed / total with
 *      total > 0) while indexing runs — never a static 0 / 0.
 *   2. The run reaches its done state (Continue enables / summary shows).
 *   3. No "Live updates paused" fault lingers once healthy.
 *   4. The sidebar mini → band → full-view expansion path works.
 *
 * Corpus: `LOCAL_FOLDER` env when set (manual run against a real tree,
 * e.g. `LOCAL_FOLDER=~/Code bunx playwright test workspace-scan-live`),
 * otherwise a small generated git repo under /tmp so CI stays fast.
 */

import { test, expect, type TauriPageLike } from '../fixtures';
import {
  navigateTo,
  DAEMON_URL,
  LOCAL_FOLDER,
  startAtWelcome,
  clickAndExpectNav,
  removeRootsUnder,
  daemonGet,
} from '../helpers';
import { execFileSync } from 'child_process';
import { mkdirSync, writeFileSync, existsSync } from 'fs';

const USING_ENV_ROOT = !!process.env.LOCAL_FOLDER;
const SCAN_ROOT = USING_ENV_ROOT ? LOCAL_FOLDER : '/tmp/sensei-e2e-scanlive/sample-app';

function createCorpus(): void {
  if (USING_ENV_ROOT) return;
  if (existsSync(`${SCAN_ROOT}/.git`)) return;
  mkdirSync(`${SCAN_ROOT}/src`, { recursive: true });
  writeFileSync(
    `${SCAN_ROOT}/package.json`,
    JSON.stringify({ name: 'scanlive-sample', version: '1.0.0' }, null, 2),
  );
  for (let i = 0; i < 24; i++) {
    writeFileSync(
      `${SCAN_ROOT}/src/mod${i}.ts`,
      `export const value${i}: number = ${i};\nexport function fn${i}(): number { return value${i}; }\n`,
    );
  }
  const opts = { cwd: SCAN_ROOT, stdio: 'ignore' as const };
  execFileSync('git', ['init'], opts);
  execFileSync('git', ['config', 'user.email', 'test@sensei.test'], opts);
  execFileSync('git', ['config', 'user.name', 'Sensei Test'], opts);
  execFileSync('git', ['add', '.'], opts);
  execFileSync('git', ['commit', '-m', 'Initial commit'], opts);
}

async function bodyText(tauriPage: TauriPageLike): Promise<string> {
  return (await tauriPage.evaluate(`document.body.textContent ?? ''`)) as string;
}

/** The full scan view's per-workspace count line: "completed / total". */
async function scanCounts(tauriPage: TauriPageLike): Promise<{ done: number; total: number } | null> {
  const text = await bodyText(tauriPage);
  const m = text.match(/(\d[\d,]*) \/ (\d[\d,]*)/);
  if (!m) return null;
  return { done: Number(m[1]!.replace(/,/g, '')), total: Number(m[2]!.replace(/,/g, '')) };
}

/**
 * Poll until the scan view shows a real total (total > 0). The pre-fix
 * hydrate zeroed every folder, so this line never appeared with a
 * non-zero total on the Settings path.
 */
async function expectLiveCounts(tauriPage: TauriPageLike, timeout: number): Promise<void> {
  await expect
    .poll(
      async () => {
        const c = await scanCounts(tauriPage);
        return c !== null && c.total > 0;
      },
      { timeout, message: 'scan view never showed a non-zero file total' },
    )
    .toBe(true);
}

/** Remove SCAN_ROOT via the Settings UI (panel: × → Remove), as a user does. */
async function removeScanRootViaSettings(tauriPage: TauriPageLike): Promise<void> {
  await navigateTo(tauriPage, '/settings/workspaces');
  await expect(tauriPage.locator('[data-testid="settings-workspaces"]')).toBeVisible({ timeout: 15_000 });
  const row = tauriPage.locator('[data-component="root-path"]').filter({ hasText: SCAN_ROOT });
  await expect(row).toBeVisible({ timeout: 15_000 });
  await tauriPage.locator('[data-testid="root-remove"]').first().click();
  await tauriPage.waitForSelector('[data-testid="root-removal-remove"]', 30_000);
  await tauriPage.locator('[data-testid="root-removal-remove"]').click();
  await expect(row).toHaveCount(0, { timeout: 20_000 });
}

/** Re-add SCAN_ROOT via the Settings UI, exactly like the reported repro. */
async function addScanRootViaSettings(tauriPage: TauriPageLike): Promise<void> {
  await tauriPage.locator('.folder-input').fill(SCAN_ROOT);
  await tauriPage.click('[data-testid="root-add"]');
  const row = tauriPage.locator('[data-component="root-path"]').filter({ hasText: SCAN_ROOT });
  await expect(row).toBeVisible({ timeout: 30_000 });
}

test.describe.configure({ timeout: 900_000 });

test.afterAll(async () => {
  if (!USING_ENV_ROOT) await removeRootsUnder('/tmp/sensei-e2e-scanlive');
});

test.describe('Scan live — wizard and Settings add-root agree (#120)', () => {
  test.beforeAll(() => createCorpus());

  test.beforeEach(async ({ tauriPage }) => {
    try {
      await fetch(`${DAEMON_URL}/api/reset`, { method: 'POST' });
    } catch {
      /* ok */
    }
    await startAtWelcome(tauriPage);
  });

  test('wizard scan streams counts, then Settings remove + re-add streams again', async ({ tauriPage }) => {
    // ── Startup wizard path ──────────────────────────────────────────────
    await clickAndExpectNav(tauriPage, '[data-action="next"]', '/setup/assistants');
    await clickAndExpectNav(tauriPage, '[data-action="next"]', '/setup/roots');
    await tauriPage.locator('.folder-input').fill(SCAN_ROOT);
    await tauriPage.click('[data-testid="root-add"]');
    await expect(tauriPage.locator('[data-action="next"]')).toBeEnabled({ timeout: 30_000 });
    await clickAndExpectNav(tauriPage, '[data-action="next"]', '/setup/scan');

    await expect(tauriPage.locator('[data-testid="scan-tasks-panel"]')).toBeVisible({ timeout: 15_000 });
    await expectLiveCounts(tauriPage, 120_000);
    await expect(tauriPage.locator('[data-action="next"]')).toBeEnabled({ timeout: 600_000 });

    // ── Settings remove + re-add (the reported repro) ────────────────────
    await removeScanRootViaSettings(tauriPage);
    await addScanRootViaSettings(tauriPage);

    // The re-added root indexes live on the same scan screen the wizard
    // used (?force=1 re-entry, the View → Setup path the band links to).
    await navigateTo(tauriPage, '/setup/scan?force=1');
    await expect(tauriPage.locator('[data-testid="scan-tasks-panel"]')).toBeVisible({ timeout: 15_000 });
    await expectLiveCounts(tauriPage, 120_000);

    // Sidebar mini → band → full view expansion works while the run is
    // live (or already done, in which case the summary is the proof).
    await navigateTo(tauriPage, '/');
    const mini = tauriPage.locator('[data-component="scan-mini"]');
    const sawLiveMini = await expect
      .poll(async () => (await mini.count()) > 0, { timeout: 30_000 })
      .toBe(true)
      .then(() => true)
      .catch(() => false);
    if (sawLiveMini) {
      await mini.locator('[aria-label="Expand indexing progress"]').click();
      await expect(tauriPage.locator('[data-component="scan-band"]')).toBeVisible({ timeout: 10_000 });
      await tauriPage.locator('[data-component="scan-band"]').getByText('Full view').click();
      await expect(tauriPage.locator('[data-testid="scan-tasks-panel"]')).toBeVisible({ timeout: 15_000 });
    }

    // Done state: summary on the scan screen, no lingering stream fault.
    await navigateTo(tauriPage, '/setup/scan?force=1');
    await expect(tauriPage.locator('[data-testid="scan-summary"]')).toBeVisible({ timeout: 600_000 });
    expect(await bodyText(tauriPage)).not.toContain('Live updates paused');

    // REST/daemon contract the hydrate depends on: folders carry status
    // and discovered totals (core list_folders, pinned with this fix).
    const workspaces = await daemonGet<Array<{ folders?: Array<Record<string, unknown>> }>>(
      '/api/workspaces',
    );
    const folders = workspaces.flatMap((w) => w.folders ?? []);
    expect(folders.length).toBeGreaterThan(0);
    expect(folders.some((f) => typeof f.status === 'string')).toBe(true);
    expect(folders.some((f) => typeof f.expected_files === 'number')).toBe(true);
  });
});
