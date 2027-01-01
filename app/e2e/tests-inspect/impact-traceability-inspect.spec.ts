/**
 * #288 against the REAL daemon: Impact and Traceability, observatory-wide and
 * for this repository's workspace, show the daemon's totals — fanned out here
 * independently — with no error state and no workspace left unread.
 * Run: `bun run test:inspect -- impact-traceability`.
 */
import { expect, test } from '../fixtures';
import { DAEMON_URL, daemonToggleStates, navigateToScreen } from '../helpers';

// One retry on transport failure: the daemon resets ~1/200 concurrent
// connections (keep-alive reuse race, sensei#137) — assertions still run
// against real answers, only the socket flake is absorbed.
const json = async (path: string): Promise<any> => {
  try {
    return await (await fetch(`${DAEMON_URL}${path}`)).json();
  } catch (e) {
    if (e instanceof TypeError) return (await fetch(`${DAEMON_URL}${path}`)).json();
    throw e;
  }
};

test('impact and traceability show the daemon totals', async ({ tauriPage }) => {
  test.setTimeout(180_000);
  const metricsOn = (await daemonToggleStates(DAEMON_URL))['metrics-impact'] !== false;
  const workspaces: { id: string; name: string }[] = await json('/api/workspaces');
  const impact = metricsOn
    ? (await Promise.all(workspaces.map((p) => json(`/api/workspaces/${p.id}/impact`)))).flat().length
    : -1;
  const drift = (await Promise.all(workspaces.map((p) => json(`/api/workspaces/${p.id}/drift`))))
    .reduce((n, d) => n + d.items.length, 0);

  const read = async () =>
    (await tauriPage.evaluate(`({
      impact: document.querySelector('[data-impact-total]')?.getAttribute('data-impact-total') ?? null,
      trace: document.querySelector('[data-traceability-total]')?.getAttribute('data-traceability-total') ?? null,
      bad: document.querySelectorAll('[data-screen-state="error"], [data-unread-workspaces]').length,
    })`)) as { impact: string | null; trace: string | null; bad: number };

  let i = { impact: null, trace: null, bad: 0 } as { impact: string | null; trace: string | null; bad: number };
  if (metricsOn) {
    await navigateToScreen(tauriPage, '/impact', '[data-impact-total], [data-screen-state="error"]', 60_000);
    i = await read();
  }
  await navigateToScreen(tauriPage, '/traceability', '[data-traceability-total], [data-screen-state="error"]', 60_000);
  const t = await read();
  console.log(`\n[inspect] impact ${JSON.stringify(i)} (daemon ${impact}); traceability ${JSON.stringify(t)} (daemon ${drift})`);
  expect([i.bad, t.bad]).toEqual([0, 0]);
  if (metricsOn) expect(i.impact).toBe(String(impact));
  expect(t.trace).toBe(String(drift));

  const sensei = workspaces.find((p) => p.name === 'sensei');
  test.skip(!sensei, 'no sensei workspace on this daemon');
  const own = await json(`/api/workspaces/${sensei!.id}/drift`);
  await navigateToScreen(tauriPage, `/workspace/${sensei!.id}/traceability`, '[data-testid="drift-scan-button"]', 30_000);
  // Counts live in the shell stats band (StatCard label+value), not the
  // scan button's header — poll until the band renders the daemon totals.
  const readStats = () =>
    tauriPage.evaluate(`(() => {
      const valueFor = (label) => {
        const l = document.querySelector('[data-stat-card-label="' + label + '"]');
        return l?.parentElement?.parentElement?.querySelector('[data-stat-card-value]')?.textContent?.trim() ?? null;
      };
      return { tracked: valueFor('Tracked'), drifted: valueFor('Drifted'), broken: valueFor('Broken') };
    })()`) as Promise<{ tracked: string | null; drifted: string | null; broken: string | null }>;
  await expect.poll(async () => (await readStats()).tracked, { timeout: 30_000 }).toBe(String(own.total));
  const stats = await readStats();
  const errs = (await tauriPage.evaluate(`document.querySelectorAll('[data-screen-state="error"]').length`)) as number;
  console.log(`[inspect] sensei traceability stats ${JSON.stringify(stats)} (daemon ${own.total}/${own.drifted}/${own.broken})`);
  expect(errs).toBe(0);
  expect(stats).toEqual({ tracked: String(own.total), drifted: String(own.drifted), broken: String(own.broken) });

  // #293: the workspace Impact tab — its measured total and the impact log's
  // pending entries are the daemon's, and its log form is idle.
  if (!metricsOn) return;
  const measured = (await json(`/api/workspaces/${sensei!.id}/impact`)).length;
  const { verdicts } = await json(`/api/workspaces/${sensei!.id}/impact-verdicts`);
  const pending = verdicts.filter((v: { verdict: string }) => v.verdict === 'pending').length;
  await navigateToScreen(tauriPage, `/workspace/${sensei!.id}/impact`, '[data-impact-total], [data-screen-state="error"]', 30_000);
  const tab = (await tauriPage.evaluate(`({
    total: document.querySelector('[data-impact-total]')?.getAttribute('data-impact-total') ?? null,
    pending: document.querySelectorAll('[data-testid^="impact-pending-"]').length - (document.querySelector('[data-testid="impact-pending-list"]') ? 1 : 0),
    errors: document.querySelectorAll('[data-screen-state="error"], [data-testid="impact-log-error"]').length,
    button: !!document.querySelector('[data-testid="impact-log-button"]'),
  })`)) as { total: string | null; pending: number; errors: number; button: boolean };
  console.log(`[inspect] sensei impact ${JSON.stringify(tab)} (daemon ${measured} measured, ${pending} pending of ${verdicts.length})`);
  expect(tab).toEqual({ total: String(measured), pending, errors: 0, button: true });
});
