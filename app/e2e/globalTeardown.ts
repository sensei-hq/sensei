/**
 * Playwright global teardown — stop the e2e daemon and kill the e2e
 * Sensei.app. The prod daemon is never touched (it runs on 7744, the e2e
 * daemon on the instance-derived 7746 — nothing to restore).
 */
import { existsSync, readFileSync, unlinkSync } from 'fs';

const PID_FILE = '/tmp/sensei-e2e-pid';
const SOCKET   = '/tmp/tauri-playwright.sock';
// The e2e daemon's stop endpoint (instance-derived scratch port). Called
// BEFORE killing the app: the PID file holds the app pid the harness
// spawned, while the daemon self-daemonises — killing only the app would
// leak a 7746 daemon across runs.
const E2E_DAEMON_STOP_URL = `http://127.0.0.1:${parseInt(process.env.SENSEI_PORT ?? '7746', 10)}/stop`;

export default async function globalTeardown(): Promise<void> {
  try {
    await fetch(E2E_DAEMON_STOP_URL, { method: 'POST' });
  } catch { /* e2e daemon already gone */ }

  if (existsSync(PID_FILE)) {
    const raw = readFileSync(PID_FILE, 'utf8').trim();
    const pid = Number(raw);
    if (Number.isInteger(pid) && pid > 0) {
      try { process.kill(pid, 'SIGTERM'); } catch { /* already exited */ }
    } else {
      console.error(`[globalTeardown] invalid PID file contents: ${JSON.stringify(raw)}`);
    }
    unlinkSync(PID_FILE);
  }

  try { unlinkSync(SOCKET); } catch { /* already gone */ }
}
