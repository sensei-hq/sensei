// What the self-update prompt says (pure). The root layout renders the result
// through the shared Notice (@sensei/ui) under the daemon banner; the policy
// (brew gate, daily throttle, reconcile) lives in the Rust commands, this
// module only maps their answers to words and buttons.

export interface UpdaterNoticeAction {
  label: string;
  onclick?: () => void;
  busy?: boolean;
  name?: string;
}

export interface UpdaterNoticeProps {
  tone: 'fault' | 'refusal' | 'action' | 'normal';
  title: string;
  detail?: string;
  remedy?: string;
  remedyTitle?: string;
  script?: string;
  primary?: UpdaterNoticeAction;
  secondary?: UpdaterNoticeAction;
}

/** Wire shape of the Rust `updater_check` command's answer. */
export interface UpdateCheck {
  state: 'brew_managed' | 'up_to_date' | 'update_available' | 'throttled';
  current_version: string;
  available_version: string | null;
  notes: string | null;
}

/** Progress payloads on the `updater-progress` event. */
export interface UpdaterProgress {
  downloaded?: number;
  total?: number | null;
  finished?: boolean;
}

export type UpdaterView =
  | { kind: 'idle' }
  | { kind: 'available'; current: string; available: string; notes: string | null; installing: boolean; downloaded: number; total: number | null }
  | { kind: 'brew' }
  | { kind: 'uptodate'; current: string }
  | { kind: 'failed'; message: string };

export interface UpdaterHandlers {
  onInstall: () => void;
  onDismiss: () => void;
}

/**
 * Whether a staged-version flag means this launch must run the post-update
 * steps: the flag is set, and the binary now running is the staged one (or
 * newer — anything but an exact match routes through /upgrade once, which
 * clears the flag).
 */
export function needsUpgradeRoute(staged: string | null, running: string): boolean {
  return staged !== null && staged !== '' && staged !== running;
}

function progressText(view: Extract<UpdaterView, { kind: 'available' }>): string | undefined {
  if (!view.installing) return undefined;
  if (view.total !== null && view.total > 0) {
    const pct = Math.min(100, Math.round((view.downloaded / view.total) * 100));
    return `Downloading Sensei ${view.available}… ${pct}%`;
  }
  return `Downloading Sensei ${view.available}…`;
}

/** The Notice to show for a view, or null when there is nothing to say. */
export function updaterNotice(view: UpdaterView, handlers: UpdaterHandlers): UpdaterNoticeProps | null {
  switch (view.kind) {
    case 'idle':
      return null;
    case 'available': {
      const dismiss: UpdaterNoticeAction = {
        label: 'Later',
        onclick: handlers.onDismiss,
        name: 'dismiss-update',
      };
      return {
        tone: 'action',
        title: `Sensei ${view.available} is available`,
        detail: progressText(view) ?? view.notes ?? `You're on ${view.current}. The app restarts into the new version.`,
        primary: {
          label: view.installing ? 'Installing…' : 'Install & restart',
          onclick: handlers.onInstall,
          busy: view.installing,
          name: 'install-update',
        },
        secondary: view.installing ? undefined : dismiss,
      };
    }
    case 'brew':
      return {
        tone: 'normal',
        title: 'Managed by Homebrew',
        detail: 'This copy of Sensei is installed with Homebrew, so it updates with brew — the built-in updater stays off.',
        script: 'brew upgrade sensei',
        remedyTitle: 'Update with',
        secondary: { label: 'Got it', onclick: handlers.onDismiss, name: 'dismiss-update' },
      };
    case 'uptodate':
      return {
        tone: 'normal',
        title: 'Sensei is up to date',
        detail: `Version ${view.current} is the latest.`,
        secondary: { label: 'Got it', onclick: handlers.onDismiss, name: 'dismiss-update' },
      };
    case 'failed':
      return {
        tone: 'fault',
        title: "Couldn't check for updates",
        detail: view.message,
        secondary: { label: 'Got it', onclick: handlers.onDismiss, name: 'dismiss-update' },
      };
  }
}
