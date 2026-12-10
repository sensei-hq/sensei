// @vitest-environment jsdom
import { describe, it, expect, afterEach } from 'vitest';
import { mountComponent } from '$lib/test-mount.js';
import { healthState } from '$lib/health-state.svelte.js';
import Page from './+page.svelte';

let cleanup: Array<() => void> = [];
afterEach(() => { cleanup.forEach((fn) => fn()); cleanup = []; });

// #288: a list that could not be read is an error with retry — not the
// "no workspaces" an empty fallback list rendered.
describe('Workspaces /+page — a failed list read', () => {
  it('shows the error, and no workspace counts', () => {
    const m = mountComponent(Page, { data: { buckets: null, error: 'Service Unavailable' } });
    cleanup.push(m.destroy);
    const state = m.container.querySelector('[data-screen-state="error"]');
    expect(state?.textContent).toContain('Service Unavailable');
    expect(m.container.querySelector('[data-workspace-card], [data-workspace-row]')).toBeNull();
  });
});

// #11 minor: the jump hint names the platform's chord (healthState.platform).
describe('Workspaces /+page — the jump hint per platform', () => {
  const data = { buckets: { active: [], dormant: [], archived: [] }, error: null };
  afterEach(() => { healthState.platform = 'macos'; });

  it('reads Ctrl+K on linux', () => {
    healthState.platform = 'linux';
    const m = mountComponent(Page, { data });
    cleanup.push(m.destroy);
    expect(m.container.textContent).toContain('Ctrl+K to jump');
  });

  it('reads Ctrl+K on windows', () => {
    healthState.platform = 'windows';
    const m = mountComponent(Page, { data });
    cleanup.push(m.destroy);
    expect(m.container.textContent).toContain('Ctrl+K to jump');
  });

  it('reads ⌘K on macos', () => {
    healthState.platform = 'macos';
    const m = mountComponent(Page, { data });
    cleanup.push(m.destroy);
    expect(m.container.textContent).toContain('⌘K to jump');
  });
});
