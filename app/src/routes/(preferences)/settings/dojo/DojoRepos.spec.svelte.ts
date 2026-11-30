// @vitest-environment jsdom
import { describe, it, expect, afterEach, vi } from 'vitest';
import { flushSync } from 'svelte';
import { mountComponent } from '$lib/test-mount.js';
import Harness from './DojoRepos.harness.svelte';
import type { DojoGroup, RepoView } from './dojo-connection.js';
import type { ScreenNoticeProps } from './dojo-connection-state.svelte.js';

// WP8 (D46): the switch shows only on a row its dōjō lets this person change, and
// a refused change shows its refusal Notice.

let cleanup: Array<() => void> = [];
afterEach(() => {
  cleanup.forEach((f) => f());
  cleanup = [];
});

const row = (key: string, toggle: RepoView['toggle']): RepoView => ({
  key, name: key.split('/').slice(1).join('/'), state: 'synced', status: 'Syncing', category: 'syncing', notice: null, toggle,
});
const group = (repos: RepoView[]): DojoGroup => ({
  id: 'p', name: 'jerrythomas', kind: 'personal', kanji: '己', isOrg: false, repos, empty: false, count: '1 of 1 syncing',
});

type Props = {
  dojos: DojoGroup[];
  ontoggle?: (key: string, elected: boolean) => void;
  electionNotice?: ScreenNoticeProps | null;
  electionsError?: string | null;
};

function mount(props: Props) {
  const m = mountComponent(Harness, props);
  cleanup.push(m.destroy);
  return m.container;
}

describe('DojoRepos · the sync switch', () => {
  it('shows on a row the person may change, and is absent on one they may not', () => {
    const root = mount({
      dojos: [group([row('github.com/me/notes', { on: true }), row('github.com/acme/web', null)])],
    });
    const notes = root.querySelector('[data-repository="github.com/me/notes"] [data-repo-toggle] [role="switch"]');
    expect(notes?.getAttribute('aria-checked')).toBe('true');
    expect(root.querySelector('[data-repository="github.com/acme/web"] [data-repo-toggle]')).toBeNull();
  });

  it('an off switch reads as off', () => {
    const root = mount({ dojos: [group([row('github.com/me/notes', { on: false })])] });
    expect(root.querySelector('[data-repo-toggle] [role="switch"]')?.getAttribute('aria-checked')).toBe('false');
  });

  it('switching hands the opposite choice back', () => {
    const ontoggle = vi.fn();
    const root = mount({ dojos: [group([row('github.com/me/notes', { on: true })])], ontoggle });
    (root.querySelector('[data-repo-toggle] [role="switch"]') as HTMLElement).click();
    flushSync();
    expect(ontoggle).toHaveBeenCalledWith('github.com/me/notes', false);
  });

  it('a refused change shows its refusal Notice', () => {
    const root = mount({
      dojos: [group([row('github.com/acme/web', null)])],
      electionNotice: {
        tone: 'refusal',
        title: 'Only this organisation’s admin can change this repository’s sync',
        detail: 'only an admin may change this',
        code: 'not_yours_to_change',
      },
    });
    const notice = root.querySelector('[data-election-notice]');
    expect(notice?.textContent).toContain('Only this organisation’s admin can change this repository’s sync');
    expect(notice?.textContent).toContain('only an admin may change this');
  });

  // Review r2 MED-4: with no rulings every switch is absent, which alone would read
  // as "nothing here is yours to change". The failure is said instead. No retry is
  // offered: the rulings are read again when the identity is reselected.
  it('rulings that could not be read show a fault, not an empty choice', () => {
    const root = mount({ dojos: [group([row('github.com/me/notes', null)])], electionsError: 'dōjō returned 500' });
    const err = root.querySelector('[data-elections-error]');
    expect(err?.textContent).toContain('Couldn’t read which repositories you can change');
    expect(err?.textContent).toContain('dōjō returned 500');
    expect(root.querySelector('[data-repo-toggle]')).toBeNull();
  });

  it('shows no rulings fault and no Notice when none was reported', () => {
    const root = mount({ dojos: [group([row('github.com/me/notes', { on: true })])] });
    expect(root.querySelector('[data-elections-error]')).toBeNull();
    expect(root.querySelector('[data-election-notice]')).toBeNull();
  });
});
