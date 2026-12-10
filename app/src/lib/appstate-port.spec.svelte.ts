/**
 * #14: the frontend port follows the instance. `appState.port` is read from
 * the Tauri `get_daemon_port` invoke at load (the Rust side returns the
 * instance-derived port), not the hardcoded 7744 — otherwise the e2e UI
 * keeps talking to the prod daemon while the harness guards only its own
 * fetch.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import { AppState } from './appstate.svelte.js';
import { DEFAULT_PORT } from './daemon-port.js';

const apiMock = {
  tryGetConfig: vi.fn().mockResolvedValue({ ok: true, data: { setup_complete: '1' } }),
};
vi.mock('./api.js', async (importOriginal) => ({
  failureReason: (await importOriginal<typeof import('./api.js')>()).failureReason,
  senseiApi: () => apiMock,
}));

const win = (globalThis as unknown as { window?: Record<string, unknown> }).window
  ?? ((globalThis as unknown as { window: Record<string, unknown> }).window = {});
win.__TAURI__ = {};

beforeEach(() => {
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string) => (cmd === 'get_daemon_port' ? 7746 : undefined));
  apiMock.tryGetConfig.mockResolvedValue({ ok: true, data: { setup_complete: '1' } });
});

describe('AppState port follows the instance', () => {
  it('starts on the default port before the boot read', () => {
    expect(new AppState().port).toBe(DEFAULT_PORT);
  });

  it('takes the Tauri get_daemon_port value on load', async () => {
    const state = new AppState();
    await state.load();
    expect(invokeMock).toHaveBeenCalledWith('get_daemon_port');
    expect(state.port).toBe(7746);
  });

  it('surfaces a failed port read through configError (D83) and keeps the default port', async () => {
    invokeMock.mockRejectedValueOnce(new Error('command missing'));
    const state = new AppState();
    await state.load();
    expect(state.configError).toBeTruthy();
    expect(state.port).toBe(DEFAULT_PORT);
  });
});
