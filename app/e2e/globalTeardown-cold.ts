/**
 * Cold-start E2E globalTeardown — process cleanup only.
 *
 * Service restoration (brew services start postgres + ollama) is owned by
 * the Makefile's `_e2e-cold-post` target so the dev box always returns to
 * a working state, regardless of whether the test passed or threw. The
 * prod sensei daemon is never stopped (it runs on 7744; the e2e daemon on
 * the instance-derived 7746).
 */
import { existsSync, readFileSync, unlinkSync } from 'fs';

const PID_FILE = '/tmp/sensei-e2e-cold-pid';
const SOCKET   = '/tmp/tauri-playwright.sock';
// The e2e daemon's stop endpoint — called BEFORE killing the app (the PID
// file holds the app pid; the daemon self-daemonises and would otherwise
// leak across runs).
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
      console.error(`[cold-globalTeardown] invalid PID file contents: ${JSON.stringify(raw)}`);
    }
    unlinkSync(PID_FILE);
  }

  try { unlinkSync(SOCKET); } catch { /* already gone */ }
}
