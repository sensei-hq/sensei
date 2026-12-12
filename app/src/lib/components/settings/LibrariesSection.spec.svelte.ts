// @vitest-environment jsdom
import { describe, it, expect, afterEach, vi } from 'vitest';
import { flushSync } from 'svelte';
import { mountComponent } from '$lib/test-mount.js';
import { wizardState } from '$lib/wizard-state.svelte.js';
import LibrariesSection from './LibrariesSection.svelte';

let cleanup: Array<() => void> = [];
afterEach(() => {
  cleanup.forEach((fn) => fn());
  cleanup = [];
  vi.unstubAllGlobals();
  wizardState.libraries = { libs: [] };
});

// #46: the summary reports what sensei HOLDS (pages/skills/agents from the
// payload), not what it will do later. The mount refresh reads libs AND
// workspaces; the seeded lib survives the wizard-state filter only if a
// registered folder matches one of its repos.
function stubDaemon() {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes('/api/libs')) {
        return new Response(
          JSON.stringify({
            total: 1,
            libs: [
              {
                id: 'lib1',
                name: 'demo',
                ecosystem: 'npm',
                version: '1.2.3',
                description: null,
                pageCount: 12,
                skillCount: 3,
                agentCount: 2,
                repos: ['repo-a'],
                repoCount: 1,
              },
            ],
          }),
          { status: 200 },
        );
      }
      if (url.includes('/api/workspaces')) {
        return new Response(
          JSON.stringify([{ id: 'w1', name: 'w1', folders: [{ name: 'repo-a' }] }]),
          { status: 200 },
        );
      }
      return new Response('{}', { status: 404 });
    }),
  );
}

describe('LibrariesSection — held summary (#46)', () => {
  it('reports held totals and promises nothing', async () => {
    stubDaemon();
    const m = mountComponent(LibrariesSection, {});
    cleanup.push(m.destroy);

    await vi.waitFor(() =>
      expect(
        m.container.querySelector('[data-testid="libraries-summary"]')?.textContent,
      ).toContain('held'),
    );
    flushSync();

    const text = m.container.textContent ?? '';
    expect(text).toContain('12 pages · 3 skills · 2 agents held');
    expect(text).not.toContain('will wrap');
    expect(text).not.toContain('will be wrapped');
    expect(
      Array.from(m.container.querySelectorAll('div')).some(
        (d) => d.textContent?.trim() === 'Detected',
      ),
    ).toBe(true);
  });
});
