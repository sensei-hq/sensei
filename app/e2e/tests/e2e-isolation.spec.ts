/**
 * #14: the harness must prove isolation BEFORE any test runs — the daemon
 * answering on the scratch port is the e2e instance (sensei_e2e DB), and
 * the resolved senseid is the workspace debug copy, never the brew-prefix
 * /opt/homebrew/bin/senseid. Runs as part of the suite (globalSetup spawns
 * the app before any spec), so the harness's own guard is exercised here
 * against the live run.
 */
import { execFileSync } from 'node:child_process';
import { test, expect } from '../fixtures';
import { daemonGet } from '../helpers';
import { E2E_DAEMON_URL } from '../helpers';

/** PATH-resolved senseid — same resolution the app performs (`which_binary`). */
function resolvedSenseid(): string {
  return execFileSync('which', ['senseid'], { encoding: 'utf8' }).trim();
}

test.describe('e2e isolation guard', () => {
  test.setTimeout(180_000);

  test('the scratch-port daemon reports the e2e database', async () => {
    const health = await daemonGet<{ dbName: string }>('/health');
    expect(health.dbName).toBe('sensei_e2e');
  });

  test('the resolved senseid is not the brew-prefix copy', () => {
    const bin = resolvedSenseid();
    expect(
      bin.startsWith('/opt/homebrew/bin/senseid'),
      `e2e-isolation: senseid resolves to the brew-prefix copy (${bin}) — the run would execute the prod binary`,
    ).toBe(false);
  });

  test('the e2e daemon URL is not the prod port', () => {
    expect(E2E_DAEMON_URL).not.toContain(':7744');
  });
});
