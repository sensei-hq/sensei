// @vitest-environment jsdom
import { describe, it, expect, afterEach } from 'vitest';
import { mountComponent } from '$lib/test-mount.js';
import AssistantCard from './AssistantCard.svelte';
import { assistantViewOf } from '$lib/wizard-state.svelte.js';
import type { AssistantPartStatus } from '$lib/types.js';

// The card renders the wizard state's view of a family (audit 2026-10-28, item
// 12); these build that view from raw facts with the same pure function the
// state uses, so every assertion below runs through the real derivation.
function mountCard(o: {
  id: string;
  name: string;
  found: boolean;
  enabled: boolean;
  parts: { id: string; label: string; status: AssistantPartStatus }[];
  error?: string;
  onRetry?: () => void;
  auth?: { mode: string; drift: boolean; shadowDetail?: string };
}) {
  const family = {
    id: o.id,
    name: o.name,
    selected: o.enabled,
    variants: [{ id: o.id, name: o.name, installed: o.found, configured: false }],
    parts: o.parts.map((p) => ({ id: p.id, label: p.label })),
  };
  const status = Object.fromEntries(o.parts.map((p) => [p.id, p.status]));
  const errors = o.error ? { [o.parts[0]!.id]: o.error } : {};
  const auth = o.auth ? {
    id: o.id, mode: o.auth.mode, drift: o.auth.drift, since: null, last_transition: null,
    checks: o.auth.shadowDetail
      ? [{ id: 'auth.shadow', label: 'subscription not shadowed by api key', status: 'fail' as const, detail: o.auth.shadowDetail }]
      : [],
  } : null;
  return mountComponent(AssistantCard, { view: assistantViewOf(family as never, status, errors, auth), onRetry: o.onRetry });
}

let cleanup: Array<() => void> = [];
afterEach(() => { cleanup.forEach((fn) => fn()); cleanup = []; });

const PARTS_CLAUDE = [
  { id: 'plugins',  label: 'plugins',  status: 'idle'   as const },
  { id: 'skills',   label: 'skills',   status: 'idle'   as const },
  { id: 'commands', label: 'commands', status: 'idle'   as const },
];

function card(m: { container: HTMLElement }, id: string): HTMLElement {
  return m.container.querySelector(`[data-testid="assistant-card-${id}"]`) as HTMLElement;
}

describe('AssistantCard', () => {
  it('renders the family name and a chip per part', () => {
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true, parts: PARTS_CLAUDE,
    });
    cleanup.push(m.destroy);
    const root = card(m, 'claude');
    expect(root).toBeTruthy();
    expect(root.textContent).toContain('Claude');
    const chips = root.querySelectorAll('.chip');
    expect(chips).toHaveLength(PARTS_CLAUDE.length);
    expect(chips[0].textContent).toContain('plugins');
  });

  // openspec assistant-auth-modes: the card shows the credential mode
  // and names a shadowed subscription on the card itself.
  it('shows the auth mode and shadow warning when auth standing is present', () => {
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true, parts: PARTS_CLAUDE,
      auth: { mode: 'subscription', drift: true, shadowDetail: 'ANTHROPIC_API_KEY is set and shadows the subscription login' },
    });
    cleanup.push(m.destroy);
    const root = card(m, 'claude');
    expect(root.textContent).toContain('subscription');
    expect(root.textContent).toContain('ANTHROPIC_API_KEY');
  });

  it('renders "not found" header label when found=false', () => {
    // The wizard greys these cards down — we lock the data-found attr so a
    // styling refactor that drops the class still leaves the e2e selector
    // working, and the label text so the user-visible signal is asserted.
    const m = mountCard({
      id: 'kiro', name: 'Kiro', found: false, enabled: false,
      parts: [{ id: 'mcp', label: 'mcp server', status: 'idle' }],
    });
    cleanup.push(m.destroy);
    const root = card(m, 'kiro');
    expect(root.getAttribute('data-found')).toBe('false');
    expect(root.textContent).toContain('not found');
  });

  it('renders "off" header label when enabled=false but found', () => {
    const m = mountCard({
      id: 'cursor', name: 'Cursor', found: true, enabled: false,
      parts: [{ id: 'mcp', label: 'mcp server', status: 'idle' }],
    });
    cleanup.push(m.destroy);
    expect(card(m, 'cursor').textContent).toContain('off');
  });

  it('renders "configuring…" header label when any part is configuring', () => {
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [
        { id: 'plugins', label: 'plugins', status: 'configuring' },
        { id: 'skills',  label: 'skills',  status: 'idle' },
      ],
    });
    cleanup.push(m.destroy);
    expect(card(m, 'claude').textContent).toMatch(/configuring/);
  });

  it('renders "configured" header label only when every part is done', () => {
    // The mockup is explicit: a mix of done + idle still reads as
    // "not yet finished". Pin this so a refactor doesn't accidentally
    // flip the card to "configured" while a part is still pending.
    const m1 = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [
        { id: 'plugins', label: 'plugins', status: 'done' },
        { id: 'skills',  label: 'skills',  status: 'idle' },
      ],
    });
    cleanup.push(m1.destroy);
    expect(card(m1, 'claude').textContent).not.toMatch(/configured/);

    const m2 = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [
        { id: 'plugins', label: 'plugins', status: 'done' },
        { id: 'skills',  label: 'skills',  status: 'done' },
      ],
    });
    cleanup.push(m2.destroy);
    expect(card(m2, 'claude').textContent).toMatch(/configured/);
    // The label carries a stable hook — e2e selected a `.mono` class that a
    // restyle renamed, and the re-entry test went red with the label on screen.
    const label = card(m2, 'claude').querySelector('[data-component="assistant-status"]');
    expect(label?.textContent?.trim()).toBe('configured');
  });

  it('renders consolidated error block + retry when error and any part failed', () => {
    // Retry button is rendered only when an onRetry handler is supplied —
    // pass a noop so the assertion exercises both the error block and the
    // retry affordance.
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [{ id: 'plugins', label: 'plugins', status: 'error' }],
      error: '~/.claude/agents — permission denied',
      onRetry: () => {},
    });
    cleanup.push(m.destroy);
    const root = card(m, 'claude');
    expect(root.querySelector('[role="alert"]')).toBeTruthy();
    expect(root.textContent).toContain('permission denied');
    // Through the shared Notice: what failed, the reason, and Retry as its action.
    const n = root.querySelector('[data-component="notice"]') as HTMLElement;
    expect(n.dataset.tone).toBe('fault');
    expect(n.textContent).toContain("Couldn't configure Claude");
    expect(root.querySelector('[data-action="retry"]')?.textContent).toMatch(/Retry/);
  });

  it('omits retry button when onRetry is not provided', () => {
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [{ id: 'plugins', label: 'plugins', status: 'error' }],
      error: 'no callback supplied',
    });
    cleanup.push(m.destroy);
    expect(card(m, 'claude').querySelector('[data-action="retry"]')).toBeFalsy();
  });

  it('hides error block while configuring (busy state suppresses it)', () => {
    // If configure() relaunched but the previous failure message is still
    // hanging around, we shouldn't display it under the chip strip — the
    // chip's own spinner is the active signal. Lock the suppression.
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: true,
      parts: [{ id: 'plugins', label: 'plugins', status: 'configuring' }],
      error: 'prior failure that should not show during a retry',
    });
    cleanup.push(m.destroy);
    expect(card(m, 'claude').querySelector('[role="alert"]')).toBeFalsy();
  });

  it('chips reflect actual part status even when enabled=false', () => {
    // Why this is intentional: during a remove operation the slice flips
    // selected=false the same tick it sets partStatus to 'configuring'.
    // If the chip clamped to idle on enabled=false, the user would see
    // no spinner during removal. Trust partStatus directly — the slice
    // is responsible for setting it to idle when truly idle.
    const m = mountCard({
      id: 'claude', name: 'Claude', found: true, enabled: false,
      parts: [{ id: 'plugins', label: 'plugins', status: 'configuring' }],
    });
    cleanup.push(m.destroy);
    const chip = card(m, 'claude').querySelector('.chip') as HTMLElement;
    expect(chip.getAttribute('data-status')).toBe('configuring');
  });
});
