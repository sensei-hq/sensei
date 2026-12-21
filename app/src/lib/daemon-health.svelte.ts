// app/src/lib/daemon-health.svelte.ts
//
// Polls the daemon's HTTP /health for its own DB-connection mode and exposes it
// for a global status banner. This is distinct from health-state.svelte.ts: that
// one drives the setup/bootstrap screen off the in-app sidecar check (blind to
// the daemon's pool). Only the daemon's /health reports `daemonDbMode`, so a
// short "degraded → recovering" window (daemon lost the cold-boot race and is
// self-healing) is visible to the running app without a restart.
//
// This store is also the ONE banner-facing state: it owns `configError`
// (AppState delegates its accessor here), so mode + down + settings-error
// — every banner input — live in one place and clear together when the
// pool recovers (poll reloads settings on the transition to full).

import type { DaemonDbMode } from './health-types.js';

export class DaemonHealth {
  /** Latest daemon-reported mode. `undefined` = unknown (a payload that
   *  didn't carry the field) → no banner. An unreadable /health is DOWN,
   *  not unknown — see `down`. */
  dbMode = $state<DaemonDbMode | undefined>(undefined);

  /** True when the last /health poll could not be read at all — the banner's
   *  outage state, distinct from an unknown mode, which stays silent. */
  down = $state(false);

  /** Why the last settings read failed, or null. The single banner-facing
   *  settings-error slot: AppState's `configError` accessor delegates here,
   *  so writes from the config loader and reads from the banner share one
   *  storage instead of drifting across two states. */
  configError = $state<string | null>(null);

  #timer: ReturnType<typeof setInterval> | null = null;

  get isDegraded(): boolean {
    return this.dbMode === 'degraded';
  }

  /** The database is still being created — a first install in progress.
   *  Deliberately NOT `isDegraded`: that banner says something broke and
   *  offers recovery, which is the wrong thing to show someone whose install
   *  is simply still working. A surface can render "setting up" from this. */
  get isProvisioning(): boolean {
    return this.dbMode === 'provisioning';
  }

  /** Update from a daemon /health payload. Pure — the poll and tests share it. */
  apply(payload: { daemonDbMode?: DaemonDbMode }): void {
    this.dbMode = payload.daemonDbMode;
  }

  /** One poll of the daemon's /health. Lazy-imports the API + app state so this
   *  module stays cheap to import (e.g. from unit tests) and only loads the
   *  daemon client when a poll actually runs. */
  async poll(): Promise<void> {
    const [{ senseiApi }, { appState }] = await Promise.all([
      import('./api.js'),
      import('./appstate.svelte.js'),
    ]);
    // A /health that cannot be read leaves the mode unknown (no banner) — never
    // a mode read from a default (#288) — and marks the daemon down, which IS
    // a banner (8.4): silence about a dead daemon is the outage the spec closes.
    const previousMode = this.dbMode;
    const read = await senseiApi(appState.port).tryGetHealth();
    this.down = !read.ok;
    this.apply(read.ok ? (read.data as { daemonDbMode?: DaemonDbMode }) : {});
    // The pool just came back: settings reads were failing against the
    // dead pool (configError + its 2s retry), and the health ledger —
    // fresh psql probes, a different state source — already reads ready.
    // Reload settings now so the banner clears with the pool instead of
    // lingering until the retry timer happens to fire.
    if (previousMode !== 'full' && this.dbMode === 'full') {
      void appState.load();
    }
    // Degraded is a transient cold-boot recovery window. Once the daemon reports
    // a working pool there's nothing left to watch, so stop — /health runs a full
    // component probe (spawns psql/pg_isready/brew), too heavy to poll forever.
    // A daemon that's down returns {} cheaply (connection refused), so we keep
    // polling harmlessly until it comes up and reports full.
    if (this.dbMode === 'full') this.stop();
  }

  /** Begin polling. Idempotent. Polls immediately, then every `intervalMs`. */
  start(intervalMs = 5000): void {
    if (this.#timer) return;
    void this.poll();
    this.#timer = setInterval(() => {
      void this.poll();
    }, intervalMs);
  }

  stop(): void {
    if (this.#timer) {
      clearInterval(this.#timer);
      this.#timer = null;
    }
  }
}

export const daemonHealth = new DaemonHealth();
