// @vitest-environment jsdom
import { describe, it, expect, afterEach, vi } from 'vitest';
import { mountComponent } from '$lib/test-mount.js';
import Page from './+page.svelte';
import type { PageData } from './$types.js';
import { page } from '$app/state';

let cleanup: Array<() => void> = [];
afterEach(() => { cleanup.forEach((fn) => fn()); cleanup = []; });

// #288: a read that failed is shown as a failure — not an empty screen.
describe('Workspace impact /+page — a failed read', () => {
  it('shows the error with retry, and no counts', () => {
    const m = mountComponent(Page, { data: { workspace: { id: 'p1', name: 'p' }, buckets: { positive: [], neutral: [], negative: [], pending: [] }, total: 0, impactLog: [], error: 'Service Unavailable' } as unknown as PageData });
    cleanup.push(m.destroy);
    expect(m.container.querySelector('[data-screen-state="error"]')?.textContent).toContain('Service Unavailable');
    expect(m.container.textContent).not.toMatch(/\b0 tracked|no measurements yet|no drift detected/);
  });
});

// #569 (D74): a mixed verdict linked to a memory offers Retire; anything
// else shows no offer. The offer archives through the daemon.
describe('Workspace impact /+page — the retire offer', () => {
  const log = [
    { id: 'v1', sessionId: null, memoryId: 'm1', title: 'mixed call', note: null, verdict: 'mixed', createdAt: '2026-11-01', decidedAt: '2026-11-02', suggestedAction: 'retire' },
    { id: 'v2', sessionId: null, memoryId: null, title: 'clean win', note: null, verdict: 'success', createdAt: '2026-11-01', decidedAt: '2026-11-02', suggestedAction: null },
  ];
  const mountLog = () => {
    page.params.id = 'p1';
    const m = mountComponent(Page, { data: { workspace: { id: 'p1', name: 'p' }, buckets: { positive: [], neutral: [], negative: [], pending: [] }, total: 0, impactLog: log, error: null } as unknown as PageData });
    cleanup.push(m.destroy);
    return m;
  };

  it('offers Retire exactly on the suggested entry', () => {
    const m = mountLog();
    const offers = [...m.container.querySelectorAll('[data-testid="impact-retire-button"]')];
    expect(offers).toHaveLength(1);
  });

  it('retiring archives the linked memory through the daemon', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, status: 200, json: async () => ({ id: 'm1', status: 'archived' }) });
    vi.stubGlobal('fetch', fetchMock);
    const m = mountLog();
    (m.container.querySelector('[data-testid="impact-retire-button"]') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(fetchMock).toHaveBeenCalled());
    expect(fetchMock.mock.calls[0][0]).toContain('/api/knowledge/memories/m1/archive');
    vi.unstubAllGlobals();
  });
});

// #304: a failed log keeps what was typed and says why — it was a console
// warning, and the form cleared as if the impact had been logged.
describe('Workspace impact /+page — a failed log', () => {
  it('keeps the title and shows the reason', async () => {
    page.params.id = 'p1';
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 500, statusText: 'Internal Server Error' }));
    const m = mountComponent(Page, { data: { workspace: { id: 'p1', name: 'p' }, buckets: { positive: [], neutral: [], negative: [], pending: [] }, total: 0, impactLog: [], error: null } as unknown as PageData });
    cleanup.push(m.destroy);
    const title = m.container.querySelector('input') as HTMLInputElement;
    title.value = 'faster reviews';
    title.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.waitFor(() => expect((m.container.querySelector('[data-testid="impact-log-button"]') as HTMLButtonElement).disabled).toBe(false));
    (m.container.querySelector('[data-testid="impact-log-button"]') as HTMLButtonElement).click();
    await vi.waitFor(() =>
      expect(m.container.querySelector('[data-testid="impact-log-error"]')?.textContent).toContain('Internal Server Error'),
    );
    expect(title.value).toBe('faster reviews');
    vi.unstubAllGlobals();
  });
});
