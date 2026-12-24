import { hasTauri } from './bootstrap.js';
import { STORAGE_KEYS } from './storage-keys.js';
import {
  needsUpgradeRoute,
  updaterNotice,
  type UpdateCheck,
  type UpdaterNoticeProps,
  type UpdaterProgress,
  type UpdaterView,
} from './updater-notice.js';

/**
 * Self-update state (#83): the launch check, the menu's manual check, and the
 * install. The prompt itself is `updaterNotice` rendered by the root layout;
 * the policy (brew gate, daily throttle, pre-update reconcile) is the Rust
 * side's (`commands::updater`). Main window only — the layout gates every
 * entry point here on that duty.
 */
class UpdaterState {
  view: UpdaterView = $state({ kind: 'idle' });
  /** The version dismissed this session; not re-prompted until next launch. */
  private dismissedAvailable: string | null = null;

  get notice(): UpdaterNoticeProps | null {
    return updaterNotice(this.view, {
      onInstall: () => void this.install(),
      onDismiss: () => this.dismiss(),
    });
  }

  /**
   * Boot: if a previous install staged a version flag and this binary is not
   * it, the post-update steps must run — the layout routes to /upgrade.
   * Returns true when that routing is needed (the caller then skips the
   * launch check: an update is already in flight).
   */
  async boot(): Promise<boolean> {
    if (!hasTauri()) return false;
    try {
      const { getVersion } = await import('@tauri-apps/api/app');
      const running = await getVersion();
      const staged = localStorage.getItem(STORAGE_KEYS.appVersion);
      return needsUpgradeRoute(staged, running);
    } catch (e) {
      // No version verdict this launch: skip the upgrade route rather than
      // guess one. The staged flag is untouched, so the next launch retries;
      // the caller then runs the ordinary launch check.
      console.error('[updater] boot version check failed; skipping upgrade route', e);
      return false;
    }
  }

  /** Run a check. Automatic ones stay silent unless an update is available. */
  async checkNow(manual: boolean): Promise<void> {
    if (!hasTauri()) return;
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      const check = await invoke<UpdateCheck>('updater_check', { manual });
      this.apply(check, manual);
    } catch (e) {
      // A manual check owes the user an explanation; an automatic one is
      // logged by its absence (the next launch retries, throttled).
      if (manual) {
        this.view = { kind: 'failed', message: e instanceof Error ? e.message : String(e) };
      }
    }
  }

  private apply(check: UpdateCheck, manual: boolean): void {
    switch (check.state) {
      case 'brew_managed':
        // Only the manual menu check explains the brew gate; at launch it
        // would repeat every day for a copy that can never self-update.
        this.view = manual ? { kind: 'brew' } : { kind: 'idle' };
        break;
      case 'up_to_date':
        this.view = manual ? { kind: 'uptodate', current: check.current_version } : { kind: 'idle' };
        break;
      case 'update_available':
        if (check.available_version && check.available_version !== this.dismissedAvailable) {
          this.view = {
            kind: 'available',
            current: check.current_version,
            available: check.available_version,
            notes: check.notes,
            installing: false,
            downloaded: 0,
            total: null,
          };
        }
        break;
      case 'throttled':
        if (this.view.kind !== 'available') this.view = { kind: 'idle' };
        break;
    }
  }

  applyProgress(progress: UpdaterProgress): void {
    if (this.view.kind !== 'available') return;
    if (progress.finished) {
      // Restart is imminent (the Rust side relaunches); keep the prompt.
      this.view = { ...this.view, installing: true };
    } else if (typeof progress.downloaded === 'number') {
      this.view = { ...this.view, installing: true, downloaded: progress.downloaded, total: progress.total ?? null };
    }
  }

  /** Stage the flag, then hand over to Rust: reconcile, download, install, relaunch. */
  async install(): Promise<void> {
    if (this.view.kind !== 'available' || this.view.installing) return;
    const staged = this.view.available;
    this.view = { ...this.view, installing: true };
    // The flag is what routes the NEXT launch to /upgrade (see boot()).
    // Set before invoking: if the app dies mid-install, the flag stays an
    // honest record that an install was attempted.
    localStorage.setItem(STORAGE_KEYS.appVersion, staged);
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      await invoke('updater_install');
      // macOS/Linux relaunch inside the command; Windows' installer exits
      // the app. Reaching here means nothing is coming back — reset so a
      // surviving webview does not sit on a busy prompt forever.
      localStorage.removeItem(STORAGE_KEYS.appVersion);
      this.view = { kind: 'idle' };
    } catch (e) {
      localStorage.removeItem(STORAGE_KEYS.appVersion);
      this.view = { kind: 'failed', message: e instanceof Error ? e.message : String(e) };
    }
  }

  dismiss(): void {
    if (this.view.kind === 'available') {
      this.dismissedAvailable = this.view.available;
    }
    this.view = { kind: 'idle' };
  }
}

export const updater = new UpdaterState();
