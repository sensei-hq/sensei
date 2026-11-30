import { describe, it, expect, vi } from 'vitest';
import { RepoElections, type ElectionsApi } from './repo-elections-state.svelte.js';
import type { DojoRepositoryRow } from '$lib/types.js';

// WP8 (D46): the switch reads the dōjō's ruling and asks it to record a change; a
// refused change is a refusal Notice with the dōjō's reason, and a failed read is
// an error — never "nothing to change". Failures are the daemon's wire shape:
// `{ error: <code>, repo_key?, reason? }`.

const ok = <T>(data: T) => Promise.resolve({ ok: true as const, data });
const fail = (status: number, message: string, body?: Record<string, unknown>) =>
  Promise.resolve({ ok: false as const, error: { status, message, body } });

const NOTES: DojoRepositoryRow = { repo_key: 'github.com/me/notes', elected: true, sync_enabled: true, configurable_by_me: true };
const WEB: DojoRepositoryRow = { repo_key: 'github.com/acme/web', elected: true, sync_enabled: true, configurable_by_me: false };

function setup(over: Partial<Record<keyof ElectionsApi, unknown>> = {}, persona: () => string | null = () => 'slot-1') {
  const api = {
    tryGetDojoRepositories: vi.fn(() => ok({ repositories: [NOTES, WEB] })),
    tryPatchRepositoryElection: vi.fn(() => ok({ repo_key: NOTES.repo_key, elected: false, sync_enabled: false })),
    ...over,
  } as unknown as ElectionsApi & Record<string, ReturnType<typeof vi.fn>>;
  return { api, s: new RepoElections(api, persona) };
}

describe('RepoElections · reading the rulings', () => {
  it('reads the identity’s rulings by repo key', async () => {
    const { api, s } = setup();
    await s.load();
    expect(api.tryGetDojoRepositories).toHaveBeenCalledWith('slot-1');
    expect(s.rows?.get(NOTES.repo_key)).toEqual(NOTES);
    expect(s.rows?.get(WEB.repo_key)?.configurable_by_me).toBe(false);
    expect(s.error).toBeNull();
  });

  it('a failed read is an error in the dōjō’s words, never an empty ruling', async () => {
    const { s } = setup({
      tryGetDojoRepositories: vi.fn(() => fail(502, 'dojo_unavailable', { error: 'dojo_unavailable', reason: 'dōjō returned 500' })),
    });
    await s.load();
    expect(s.rows).toBeNull();
    expect(s.error).toBe('dōjō returned 500');
  });

  it('a failure with no reason says what the daemon said', async () => {
    const { s } = setup({ tryGetDojoRepositories: vi.fn(() => fail(0, 'Failed to fetch')) });
    await s.load();
    expect(s.rows).toBeNull();
    expect(s.error).toBe('Failed to fetch');
  });

  it('an answer with no list is an error, not an empty list', async () => {
    const { s } = setup({ tryGetDojoRepositories: vi.fn(() => ok({})) });
    await s.load();
    expect(s.rows).toBeNull();
    expect(s.error).not.toBeNull();
  });

  it('no identity selected: nothing is read and nothing is ruled', async () => {
    const { api, s } = setup({}, () => null);
    await s.load();
    expect(api.tryGetDojoRepositories).not.toHaveBeenCalled();
    expect(s.rows).toBeNull();
    expect(s.error).toBeNull();
  });

  it('an answer for an identity no longer selected is dropped', async () => {
    let persona = 'slot-1';
    const { s } = setup({}, () => persona);
    const pending = s.load();
    persona = 'slot-2';
    await pending;
    expect(s.rows).toBeNull();
  });
});

describe('RepoElections · changing a repository’s sync', () => {
  it('a change asks the dōjō, then shows what it recorded', async () => {
    const { api, s } = setup();
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(api.tryPatchRepositoryElection).toHaveBeenCalledWith(NOTES.repo_key, 'slot-1', false);
    expect(s.rows?.get(NOTES.repo_key)).toEqual({ ...NOTES, elected: false, sync_enabled: false });
    expect(s.notice).toBeNull();
  });

  it('a refused change (409) is a refusal Notice with the dōjō’s reason; nothing flips', async () => {
    const { s } = setup({
      tryPatchRepositoryElection: vi.fn(() =>
        fail(409, 'not_yours_to_change', { error: 'not_yours_to_change', repo_key: WEB.repo_key, reason: 'only an admin may change this' })),
    });
    await s.load();
    await s.toggle(WEB.repo_key, false);
    expect(s.notice).toEqual({
      tone: 'refusal',
      title: 'Only this organisation’s admin can change this repository’s sync',
      detail: 'only an admin may change this',
      code: 'not_yours_to_change',
    });
    expect(s.rows?.get(WEB.repo_key)).toEqual(WEB);
  });

  it('a change that failed (502) is a fault Notice; nothing flips', async () => {
    const { s } = setup({
      tryPatchRepositoryElection: vi.fn(() =>
        fail(502, 'dojo_unavailable', { error: 'dojo_unavailable', repo_key: NOTES.repo_key, reason: 'dōjō returned 500' })),
    });
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice).toEqual({
      tone: 'fault',
      title: 'Couldn’t change this repository’s sync',
      detail: 'dōjō returned 500',
      code: 'election_failed',
    });
    expect(s.rows?.get(NOTES.repo_key)).toEqual(NOTES);
  });

  it('a repository the dōjō hasn’t registered says so, not that an admin decides', async () => {
    const { s } = setup({
      tryPatchRepositoryElection: vi.fn(() => fail(409, 'not_registered', { error: 'not_registered', repo_key: NOTES.repo_key })),
    });
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice).toEqual({
      tone: 'refusal',
      title: 'The dōjō hasn’t registered this repository yet',
      code: 'not_registered',
    });
    expect(s.rows?.get(NOTES.repo_key)).toEqual(NOTES);
  });

  it('a repository the dōjō can’t decide yet carries the dōjō’s reason', async () => {
    const reason = 'github.com/me/notes has no authority yet: forge visibility not captured';
    const { s } = setup({
      tryPatchRepositoryElection: vi.fn(() =>
        fail(409, 'not_decidable_yet', { error: 'not_decidable_yet', repo_key: NOTES.repo_key, reason })),
    });
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice).toEqual({
      tone: 'refusal',
      title: 'The dōjō can’t decide this repository’s sync yet',
      detail: reason,
      code: 'not_decidable_yet',
    });
    expect(s.rows?.get(NOTES.repo_key)).toEqual(NOTES);
  });

  it('a session the dōjō rejected (401) asks for a fresh sign-in', async () => {
    const { s } = setup({
      tryPatchRepositoryElection: vi.fn(() =>
        fail(401, 'session_rejected', { error: 'session_rejected', repo_key: NOTES.repo_key, reason: 'token expired' })),
    });
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice).toEqual({
      tone: 'action',
      title: 'Sign in again to change this repository’s sync',
      detail: 'token expired',
      remedy: 'Use Sign in again on the identity above.',
      code: 'session_rejected',
    });
    expect(s.rows?.get(NOTES.repo_key)).toEqual(NOTES);
  });

  it('the next change clears the last Notice once it lands', async () => {
    const patch = vi.fn()
      .mockImplementationOnce(() => fail(502, 'dojo_unavailable', { error: 'dojo_unavailable', reason: 'x' }))
      .mockImplementationOnce(() => ok({ repo_key: NOTES.repo_key, elected: false, sync_enabled: false }));
    const { s } = setup({ tryPatchRepositoryElection: patch });
    await s.load();
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice?.code).toBe('election_failed');
    await s.toggle(NOTES.repo_key, false);
    expect(s.notice).toBeNull();
  });

  it('the repository being changed is busy until the dōjō answers; every answer bumps the revision', async () => {
    let release: (v: unknown) => void = () => {};
    const patch = vi.fn(() => new Promise((r) => { release = r; }));
    const { s } = setup({ tryPatchRepositoryElection: patch });
    await s.load();
    const before = s.revision;
    const pending = s.toggle(NOTES.repo_key, false);
    expect(s.busy).toBe(NOTES.repo_key);
    release({ ok: false, error: { status: 502, message: 'dojo_unavailable', body: { error: 'dojo_unavailable', reason: 'x' } } });
    await pending;
    expect(s.busy).toBeNull();
    expect(s.revision).toBe(before + 1);
  });

  it('no identity selected: nothing is asked', async () => {
    const { api, s } = setup({}, () => null);
    await s.toggle(NOTES.repo_key, false);
    expect(api.tryPatchRepositoryElection).not.toHaveBeenCalled();
  });
});
