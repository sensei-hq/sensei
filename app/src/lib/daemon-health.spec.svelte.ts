// @vitest-environment jsdom
import { describe, it, expect, vi, afterEach, beforeAll } from 'vitest';
import { DaemonHealth } from './daemon-health.svelte.js';

describe('DaemonHealth', () => {
  it('defaults to unknown mode (no banner)', () => {
    const d = new DaemonHealth();
    expect(d.dbMode).toBeUndefined();
    expect(d.isDegraded).toBe(false);
  });

  it('apply() reflects a degraded daemon payload', () => {
    const d = new DaemonHealth();
    d.apply({ daemonDbMode: 'degraded' });
    expect(d.dbMode).toBe('degraded');
    expect(d.isDegraded).toBe(true);
  });

  // A first install has no database yet. That is a WAIT, not a fault, so it
  // must NOT raise the degraded banner — which says something has broken and
  // offers recovery. It gets its own flag so a surface can say "setting up".
  it('apply() treats provisioning as setting-up, never as degraded', () => {
    const d = new DaemonHealth();
    d.apply({ daemonDbMode: 'provisioning' });
    expect(d.dbMode).toBe('provisioning');
    expect(d.isProvisioning).toBe(true);
    expect(d.isDegraded).toBe(false);
  });

  it('apply() clears provisioning once the daemon reports full', () => {
    const d = new DaemonHealth();
    d.apply({ daemonDbMode: 'provisioning' });
    d.apply({ daemonDbMode: 'full' });
    expect(d.isProvisioning).toBe(false);
    expect(d.isDegraded).toBe(false);
  });

  it('apply() clears degraded when the daemon reports full', () => {
    const d = new DaemonHealth();
    d.apply({ daemonDbMode: 'degraded' });
    d.apply({ daemonDbMode: 'full' });
    expect(d.isDegraded).toBe(false);
  });

  it('apply() treats a payload without the field as unknown (no banner)', () => {
    const d = new DaemonHealth();
    d.apply({ daemonDbMode: 'degraded' });
    d.apply({});
    expect(d.dbMode).toBeUndefined();
    expect(d.isDegraded).toBe(false);
  });
});

// #288: a poll reads the daemon's mode, or — when /health cannot be read —
// leaves it unknown (no banner) rather than reading a mode from a default.
describe('DaemonHealth.poll', () => {
  // poll() lazy-imports the API and the app state. Load them once, outside any
  // test's time limit: under a full parallel run the first import alone can pass
  // the 5s a test gets, and the first poll test failed on the import, not the poll.
  beforeAll(async () => {
    await Promise.all([import('./api.js'), import('./appstate.svelte.js')]);
  }, 60_000);
  afterEach(() => vi.unstubAllGlobals());

  it('takes the mode the daemon reports', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ daemonDbMode: 'degraded' }), { status: 200 })));
    const h = new DaemonHealth();
    await h.poll();
    expect(h.dbMode).toBe('degraded');
  });

  it('is unknown when /health cannot be read, even after a known mode', async () => {
    const h = new DaemonHealth();
    h.apply({ daemonDbMode: 'degraded' });
    vi.stubGlobal('fetch', vi.fn(async () => new Response('boom', { status: 503 })));
    await h.poll();
    expect(h.dbMode).toBeUndefined();
  });

  // 8.4: an unreadable /health is also DOWN — the banner's outage state —
  // distinct from an unknown mode, which stays silent.
  it('marks down when /health cannot be read, and clears it on recovery', async () => {
    const h = new DaemonHealth();
    expect(h.down).toBe(false);
    vi.stubGlobal('fetch', vi.fn(async () => new Response('boom', { status: 503 })));
    await h.poll();
    expect(h.down).toBe(true);
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify({ daemonDbMode: 'full' }), { status: 200 })),
    );
    await h.poll();
    expect(h.down).toBe(false);
    expect(h.dbMode).toBe('full');
  });

  // The settings banner reads appState.configError, a different state
  // source from this pool mode. When the pool recovers, settings must
  // reload at that moment — not whenever the config retry timer fires.
  it('reloads settings on the transition to full, not on steady full', async () => {
    const { appState } = await import('./appstate.svelte.js');
    const load = vi.spyOn(appState, 'load').mockResolvedValue(undefined);
    try {
      vi.stubGlobal(
        'fetch',
        vi.fn(async () => new Response(JSON.stringify({ daemonDbMode: 'degraded' }), { status: 200 })),
      );
      const h = new DaemonHealth();
      await h.poll();
      expect(load).not.toHaveBeenCalled();
      vi.stubGlobal(
        'fetch',
        vi.fn(async () => new Response(JSON.stringify({ daemonDbMode: 'full' }), { status: 200 })),
      );
      await h.poll();
      expect(load).toHaveBeenCalledTimes(1);
      await h.poll();
      expect(load).toHaveBeenCalledTimes(1);
    } finally {
      load.mockRestore();
    }
  });

  // One shared banner state: AppState.configError is an accessor over
  // this store's slot, so the config loader's writes and the banner's
  // reads can never drift into two states (the lag this closes).
  it('shares configError storage with AppState', async () => {
    const { AppState } = await import('./appstate.svelte.js');
    const { daemonHealth } = await import('./daemon-health.svelte.js');
    try {
      const s = new AppState(); // constructor resets the shared slot
      expect(daemonHealth.configError).toBeNull();
      s.configError = 'boom';
      expect(daemonHealth.configError).toBe('boom');
      expect(s.configError).toBe('boom');
      daemonHealth.configError = null;
      expect(s.configError).toBeNull();
    } finally {
      daemonHealth.configError = null;
    }
  });
});
