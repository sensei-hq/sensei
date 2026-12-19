// The SDLC figure words shared by Tickets and Delivery Metrics
// (tracker-sdlc-metrics S8, tracker-delivery-metrics D2).
//
// What must never happen here: a real 0 shown as a reason or "—", a null shown as 0,
// or velocity formatted as a percent.
import { describe, it, expect } from 'vitest';
import { projectSdlcFigures, sprintSdlcFigures, sprintWindowReason, ticketSdlcRows } from './sdlc-figures.js';
import { WORDS, projectSdlc, sprintSdlc, ticketSdlc } from './tracker-fixtures.js';
import type { PhaseBoundary } from './types.js';

describe('sprintSdlcFigures', () => {
  it('shows all seven figures in order: six percents, then velocity in points', () => {
    const figures = sprintSdlcFigures(
      sprintSdlc({
        commitment_reliability: 80,
        total_completion: 90,
        scope_change: 40,
        carry_over_rate: 20,
        unplanned_work_ratio: 10,
        velocity: 21,
        points_commitment_reliability: 75,
        reasons: {},
      }),
      WORDS,
    );
    expect(figures.map((f) => [f.key, f.text])).toEqual([
      ['commitment_reliability', '80%'],
      ['total_completion', '90%'],
      ['scope_change', '40%'],
      ['carry_over_rate', '20%'],
      ['unplanned_work_ratio', '10%'],
      ['velocity', '21 pts'],
      ['points_commitment_reliability', '75%'],
    ]);
  });

  it("a null shows its reason's summary, marked as a reason", () => {
    const [first] = sprintSdlcFigures(sprintSdlc(), WORDS);
    expect(first).toMatchObject({ text: 'Ticket history not read yet', reason: true });
  });

  it('a real 0 renders as 0, never as a reason or —', () => {
    const figures = sprintSdlcFigures(
      sprintSdlc({ commitment_reliability: 0, velocity: 0, reasons: {} }),
      WORDS,
    );
    expect(figures.find((f) => f.key === 'commitment_reliability')!.text).toBe('0%');
    expect(figures.find((f) => f.key === 'velocity')!.text).toBe('0 pts');
  });
});

describe('projectSdlcFigures', () => {
  it('a real 0 renders as 0, never as a reason or —', () => {
    const figures = projectSdlcFigures(
      projectSdlc({ predictability: 0, tokens_per_ticket: 0, prompts_per_ticket: 0, reasons: {} }),
      WORDS,
    );
    expect(figures.map((f) => f.text)).toEqual(['0 pts', '0', '0.0']);
  });
});

describe('sprintWindowReason', () => {
  it("names a sprint with no window in Tickets' words, and an unknown code as itself", () => {
    expect(sprintWindowReason('not_started')).toBe('Not started. Usage counts from the sprint’s start.');
    expect(sprintWindowReason('no_dates')).toMatch(/no dates/);
  });
});

// ticket-phase-inference P8. Times are local (vitest pins TZ to America/Chicago, UTC-6).
describe('ticketSdlcRows: the Phases row', () => {
  const b = (phase: PhaseBoundary['phase'], at: string, source: PhaseBoundary['source'], evidence: string): PhaseBoundary =>
    ({ phase, at, source, evidence });
  const phases = (over: Parameters<typeof ticketSdlc>[0], links: Record<string, number> = {}) =>
    ticketSdlcRows(ticketSdlc(over), WORDS, links).find((r) => r.id === 'phases')!;

  it('sits after timing: the rows are cost, defects, timing, phases, rework', () => {
    expect(ticketSdlcRows(ticketSdlc(), WORDS, {}).map((r) => r.id)).toEqual(['cost', 'defects', 'timing', 'phases', 'rework']);
  });

  it("names execution hours as wall time, apart from the worked execute phase", () => {
    const timing = ticketSdlcRows(ticketSdlc(), WORDS, {}).find((r) => r.id === 'timing')!;
    expect(timing.figures.find((f) => f.key === 'execution_hours')!.label).toBe('execution time (wall)');
  });

  it('shows four labelled values in minutes, a real 0 as 0', () => {
    const row = phases({ analyze_minutes: 3, plan_minutes: 0, execute_minutes: 95, review_minutes: 12, reasons: {} });
    expect(row.label).toBe('Phases');
    expect(row.figures.map((f) => [f.key, f.label, f.text])).toEqual([
      ['analyze_minutes', 'analyze', '3m'],
      ['plan_minutes', 'plan', '0m'],
      ['execute_minutes', 'execute (worked)', '1h 35m'],
      ['review_minutes', 'review (after submission)', '12m'],
    ]);
  });

  it("a phase not reached shows its reason's words, never 0", () => {
    const row = phases({ analyze_minutes: 4, reasons: { plan_minutes: 'phase_not_reached', execute_minutes: 'phase_not_reached', review_minutes: 'phase_not_reached' } });
    expect(row.figures.slice(1).map((f) => [f.text, f.reason])).toEqual([
      ['Not reached yet', true],
      ['Not reached yet', true],
      ['Not reached yet', true],
    ]);
  });

  it('the note names each boundary from its marker, then the links', () => {
    const row = phases(
      {
        phase_boundaries: [
          b('analyze', '2026-12-14T15:00:00Z', 'inferred', 'slice'),
          b('plan', '2026-12-14T18:34:00Z', 'marker', 'openspec-ff-change'),
          b('execute', '2026-12-14T22:22:00Z', 'marker', '/openspec-apply-change'),
        ],
      },
      { prompt: 1 },
    );
    expect(row.note).toBe('plan from openspec-ff-change 12:34 · execute from /openspec-apply-change 16:22 · links: 1 prompt');
  });

  it('a clamped plan is skipped; an inferred boundary names its signal; another day gets its date', () => {
    const row = phases(
      {
        phase_boundaries: [
          b('analyze', '2026-12-14T15:00:00Z', 'inferred', 'slice'),
          b('plan', '2026-12-15T16:05:00Z', 'clamped', 'spec_edit'),
          b('execute', '2026-12-15T16:05:00Z', 'inferred', 'code_edit'),
          b('review', '2026-12-15T20:00:00Z', 'inferred', 'pr_created'),
        ],
      },
      { commit: 0, prompt: 2, branch: 1 },
    );
    expect(row.note).toBe(
      'plan skipped (first spec edit came after execute began) · execute from first code edit 15 Dec 10:05 · review from the PR 15 Dec 14:00 · links: 1 branch, 2 prompt',
    );
  });

  it('a clamped marker names its entry; a push names the first push; links keep branch, prompt, fetch, commit order', () => {
    const row = phases(
      {
        phase_boundaries: [
          b('analyze', '2026-12-14T15:00:00Z', 'inferred', 'slice'),
          b('plan', '2026-12-14T16:00:00Z', 'clamped', 'openspec-ff-change'),
          b('execute', '2026-12-14T16:00:00Z', 'inferred', 'code_edit'),
          b('review', '2026-12-14T17:30:00Z', 'inferred', 'pushed'),
        ],
      },
      { commit: 1, fetch: 3, prompt: 1, branch: 2 },
    );
    expect(row.note).toBe(
      'plan skipped (openspec-ff-change came after execute began) · execute from first code edit 10:00 · review from the first push 11:30 · links: 2 branch, 1 prompt, 3 fetch, 1 commit',
    );
  });

  it('a clamped execute came after review began', () => {
    const row = phases({
      phase_boundaries: [
        b('analyze', '2026-12-14T15:00:00Z', 'inferred', 'slice'),
        b('plan', '2026-12-14T15:30:00Z', 'marker', 'openspec-ff-change'),
        b('execute', '2026-12-14T16:00:00Z', 'clamped', 'code_edit'),
        b('review', '2026-12-14T16:00:00Z', 'inferred', 'pr_created'),
      ],
    });
    expect(row.note).toBe(
      'plan from openspec-ff-change 09:30 · execute skipped (first code edit came after review began) · review from the PR 10:00',
    );
  });

  it('the date shows by the local day, not the UTC day', () => {
    // 03:00Z on the 15th is 21:00 on the 14th in Chicago: same local day as the start.
    // 06:30Z on the 15th is 00:30 on the 15th: the same UTC day as 03:00Z, another local day.
    const row = phases({
      phase_boundaries: [
        b('analyze', '2026-12-14T15:00:00Z', 'inferred', 'slice'),
        b('plan', '2026-12-15T03:00:00Z', 'marker', 'openspec-ff-change'),
        b('execute', '2026-12-15T06:30:00Z', 'inferred', 'code_edit'),
      ],
    });
    expect(row.note).toBe('plan from openspec-ff-change 21:00 · execute from first code edit 15 Dec 00:30');
  });

  it('has no note while there are no boundaries', () => {
    expect(phases({ phase_boundaries: [] }, { branch: 1 }).note).toBe(null);
  });
});
