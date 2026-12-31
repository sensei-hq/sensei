import { describe, it, expect } from 'vitest';
import { needsUpgradeRoute, updaterNotice, type UpdaterHandlers } from './updater-notice';

// The self-update prompt (#83): what the Notice under the daemon banner says
// for each answer the Rust check can give. The brew gate and throttle are
// Rust policy; here only the words and buttons are pinned.

const handlers: UpdaterHandlers = { onInstall: () => {}, onDismiss: () => {} };

describe('needsUpgradeRoute', () => {
  it('routes only when a staged version is flagged and differs from the running binary', () => {
    expect(needsUpgradeRoute(null, '0.31.0')).toBe(false);
    expect(needsUpgradeRoute('', '0.31.0')).toBe(false);
    expect(needsUpgradeRoute('0.31.0', '0.31.0')).toBe(false);
    expect(needsUpgradeRoute('0.31.0', '0.30.0')).toBe(true);
  });
});

describe('updaterNotice', () => {
  it('says nothing while idle', () => {
    expect(updaterNotice({ kind: 'idle' }, handlers)).toBeNull();
  });

  it('an available update: action tone, install primary, later secondary', () => {
    const notice = updaterNotice(
      { kind: 'available', current: '0.30.0', available: '0.31.0', notes: 'Faster indexer.', installing: false, downloaded: 0, total: null },
      handlers,
    );
    expect(notice).toEqual({
      tone: 'action',
      title: 'Sensei 0.31.0 is available',
      detail: 'Faster indexer.',
      primary: { label: 'Install & restart', onclick: handlers.onInstall, busy: false, name: 'install-update' },
      secondary: { label: 'Later', onclick: handlers.onDismiss, name: 'dismiss-update' },
    });
  });

  it('falls back to the current version when there are no notes', () => {
    const notice = updaterNotice(
      { kind: 'available', current: '0.30.0', available: '0.31.0', notes: null, installing: false, downloaded: 0, total: null },
      handlers,
    );
    expect(notice?.detail).toContain("You're on 0.30.0");
  });

  it('while installing, the detail is download progress and Later disappears', () => {
    const notice = updaterNotice(
      { kind: 'available', current: '0.30.0', available: '0.31.0', notes: null, installing: true, downloaded: 50, total: 200 },
      handlers,
    );
    expect(notice?.detail).toContain('25%');
    expect(notice?.primary).toMatchObject({ label: 'Installing…', busy: true });
    expect(notice?.secondary).toBeUndefined();
  });

  it('brew-managed: a normal notice pointing at brew, no install button', () => {
    const notice = updaterNotice({ kind: 'brew' }, handlers);
    expect(notice?.tone).toBe('normal');
    expect(notice?.title).toBe('Managed by Homebrew');
    expect(notice?.script).toBe('brew upgrade sensei');
    expect(notice?.primary).toBeUndefined();
  });

  it('up to date and failed carry their tones', () => {
    expect(updaterNotice({ kind: 'uptodate', current: '0.31.0' }, handlers)).toMatchObject({
      tone: 'normal',
      title: 'Sensei is up to date',
    });
    expect(updaterNotice({ kind: 'failed', message: 'network down' }, handlers)).toMatchObject({
      tone: 'fault',
      title: "Couldn't check for updates",
      detail: 'network down',
    });
  });
});
