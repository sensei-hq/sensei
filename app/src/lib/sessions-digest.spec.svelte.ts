// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { SessionsDigestState, sessionsFetcher, loadSessionsDigest } from './sessions-digest.svelte.js';
import type { HourActivity, SessionRow } from '$lib/types.js';

const ok = <T,>(data: T) => ({ ok: true as const, data });
const down = { ok: false as const, error: { status: 503, message: 'Service Unavailable' } };
/** A fetcher's read: the rows, and (by default no) hours of activity. */
const read = (sessions: SessionRow[], activity: HourActivity[] = []) => ok({ sessions, activity });
const none = async () => read([]);

const wire = (o: Partial<SessionRow> = {}): SessionRow => ({
  id: 's1',
  workspace: 'sensei',
  task: 'Fix auth',
  summary: null,
  outcome: 'completed',
  ftr: true,
  turns: 10,
  corrections: 0,
  startedAt: new Date().toISOString(),
  completedAt: null,
  agent: 'claude',
  ...o,
});

describe('SessionsDigestState — seeding + derivations', () => {
  it('seeds from the constructor and derives enriched / totals / turn days', () => {
    const s = new SessionsDigestState(none, [wire({ outcome: 'completed', ftr: true })], '7d');
    expect(s.range).toBe('7d');
    expect(s.enriched).toHaveLength(1);
    expect(s.totals.count).toBe(1);
    expect(s.totals.good).toBe(1);
    expect(s.turnDays).toHaveLength(7);
  });

  it('the day axis follows the active range', () => {
    const s = new SessionsDigestState(none, [], '30d');
    expect(s.days).toHaveLength(30);
    expect(s.turnDays).toHaveLength(30);
  });
});

describe('SessionsDigestState — chart + mini-cycler', () => {
  it('setChart switches the active chart', () => {
    const s = new SessionsDigestState(none);
    expect(s.chart).toBe('trend');
    s.setChart('bands');
    expect(s.chart).toBe('bands');
  });

  it('cycleMiniMode walks every mode including pulse, then wraps', () => {
    const s = new SessionsDigestState(none);
    expect(s.miniMode).toBe('numbers');
    s.cycleMiniMode();
    expect(s.miniMode).toBe('trend');
    s.miniMode = 'bands';
    s.cycleMiniMode();
    expect(s.miniMode).toBe('pulse');
    s.cycleMiniMode();
    expect(s.miniMode).toBe('numbers');
  });
});

describe('SessionsDigestState — range is a view filter over one store', () => {
  const dayHour = (daysAgo: number) => {
    const d = new Date();
    d.setHours(12, 0, 0, 0);
    d.setDate(d.getDate() - daysAgo);
    return Math.floor(d.getTime() / 3_600_000);
  };
  const isoDaysAgo = (n: number) => {
    const d = new Date();
    d.setHours(12, 0, 0, 0);
    d.setDate(d.getDate() - n);
    return d.toISOString();
  };

  it('switching range filters the seeded store locally — the fetcher is never called', async () => {
    const fetcher = vi.fn(none);
    const s = new SessionsDigestState(
      fetcher,
      [
        wire({ id: 'now', startedAt: isoDaysAgo(0) }),
        wire({ id: 'ten', startedAt: isoDaysAgo(10), completedAt: isoDaysAgo(9) }),
      ],
      '7d',
    );
    expect(s.sessions.map((x) => x.id)).toEqual(['now']);

    await s.setRange('30d');
    expect(s.range).toBe('30d');
    expect(s.days).toHaveLength(30);
    expect(s.sessions.map((x) => x.id)).toEqual(['now', 'ten']);
    expect(s.loading).toBe(false);
    expect(fetcher).not.toHaveBeenCalled();
  });

  it('setting the same range is a no-op', async () => {
    const fetcher = vi.fn(none);
    const s = new SessionsDigestState(fetcher, [], '7d');
    await s.setRange('7d');
    expect(fetcher).not.toHaveBeenCalled();
  });

  // The reported symptom (#113): 30d showed points inside the last 7 days
  // that the 7d window lacked, collapsing it to one dot. From one store the
  // shared days are identical in every view by construction.
  it('the last 7 days read identically in the 7d and 30d views', async () => {
    const hours: HourActivity[] = [
      [dayHour(2), 3, 0, null, null],
      [dayHour(0), 4, 1, 100, 10],
    ];
    const s = new SessionsDigestState(vi.fn(none), [], '7d', null, hours);
    const week = s.turnDays;
    expect(week.filter((d) => d.ftr != null)).toHaveLength(2);

    await s.setRange('30d');
    expect(s.turnDays.slice(-7)).toEqual(week);
  });

  it('files a session by its measured hours when it has them, else by when it ended', () => {
    const s = new SessionsDigestState(
      none,
      [
        wire({ id: 'measured-recent', startedAt: isoDaysAgo(20), completedAt: isoDaysAgo(0), activeByHour: [[dayHour(1), 30 * 60_000, 0]] }),
        wire({ id: 'measured-old', startedAt: isoDaysAgo(20), completedAt: isoDaysAgo(15), activeByHour: [[dayHour(15), 30 * 60_000, 0]] }),
        wire({ id: 'unmeasured-ended-recent', startedAt: isoDaysAgo(20), completedAt: isoDaysAgo(1), activeByHour: null }),
        wire({ id: 'unmeasured-ended-old', startedAt: isoDaysAgo(40), completedAt: isoDaysAgo(35), activeByHour: null }),
      ],
      '7d',
    );
    expect(s.enriched.map((x) => x.id)).toEqual(['measured-recent', 'unmeasured-ended-recent']);
    expect(s.totals.count).toBe(2);
  });
});

// #288: sessions that could not be read are an error — not an empty digest
// that reads as a quiet week.
describe('SessionsDigestState — a failed read', () => {
  it('starts in error when the first load failed', () => {
    const s = new SessionsDigestState(none, null, '7d', 'Service Unavailable');
    expect([s.error, s.sessions]).toEqual(['Service Unavailable', []]);
  });

  it('a failed retry is an error, and drops the store\'s rows', async () => {
    const s = new SessionsDigestState(async () => down, [wire({ id: 'a' })], '7d');
    await s.retry();
    expect([s.error, s.sessions, s.loading, s.range]).toEqual(['Service Unavailable', [], false, '7d']);
  });

  it('retry() re-pulls the widest store and clears the error', async () => {
    const fetcher = vi.fn(async () => read([wire({ id: 'b' })]));
    const s = new SessionsDigestState(fetcher, null, '30d', 'Service Unavailable');
    await s.retry();
    expect(fetcher).toHaveBeenCalledWith('90d');
    // The 30d view filters the fresh store; the new row started today.
    expect([s.error, s.sessions.map((x) => x.id)]).toEqual([null, ['b']]);
  });
});

describe('sessionsFetcher', () => {
  it('reads the digest for a range — and, given one, a workspace — as its rows', async () => {
    const activity: HourActivity[] = [[490000, 3, 1, 100, 10]];
    const tryGetSessionsDigest = vi.fn(async () => ok({ sessions: [wire({ id: 'a' })], activity }));
    const got = await sessionsFetcher({ tryGetSessionsDigest }, 'proj-42')('30d');
    expect(tryGetSessionsDigest).toHaveBeenCalledWith('30d', 'proj-42');
    expect(got.ok && got.data.sessions.map((x) => x.id)).toEqual(['a']);
    expect(got.ok && got.data.activity).toEqual(activity);
  });

  it('passes a failed read through', async () => {
    const read = await sessionsFetcher({ tryGetSessionsDigest: async () => down })('7d');
    expect(read).toEqual(down);
  });
});

// A Sessions page opens on the workspace's recency (user, 2026-10-28): the widest pull
// finds the newest session and seeds the store; the chosen range is the initial view.
describe('loadSessionsDigest — the range follows recency', () => {
  const daysAgo = (n: number) => new Date(Date.now() - n * 86_400_000).toISOString();

  it('opens on 30 days when the newest session is ten days old — one widest pull, no second fetch', async () => {
    const asked: string[] = [];
    const rows = [wire({ id: 'old', startedAt: daysAgo(10) })];
    const fetcher = vi.fn(async (range: string) => { asked.push(range); return read(rows); });
    const d = await loadSessionsDigest(fetcher);
    expect(asked).toEqual(['90d']);
    expect(d.range).toBe('30d');
    expect(d.sessions).toEqual(rows);
    expect(d.error).toBeNull();
  });

  it('reads once when the workspace is quiet: 90 days', async () => {
    const fetcher = vi.fn(async () => read([]));
    const d = await loadSessionsDigest(fetcher);
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(d.range).toBe('90d');
  });

  it('says why when the read fails, rather than choosing a range from nothing', async () => {
    const d = await loadSessionsDigest(async () => down);
    expect(d.sessions).toBeNull();
    expect(d.error).toMatch(/Service Unavailable/);
  });
});

// Bands is agent vs your time per day (user, 2026-10-28): the state derives it from the
// rows' hours, beside the count of sessions it could not place.
describe('SessionsDigestState — activity', () => {
  it('sums the rows\' hours into the day axis and counts the unanalysed apart', () => {
    const hour = Math.floor(Date.now() / 3_600_000);
    const s = new SessionsDigestState(none, [
      wire({ id: 'a', activeByHour: [[hour, 40 * 60_000, 20 * 60_000]] }),
      wire({ id: 'b', activeByHour: null }),
    ], '7d');
    expect(s.activity.days).toHaveLength(7);
    expect(s.activity.days.at(-1)).toMatchObject({ agentMins: 40, userMins: 20 });
    expect(s.activity.unmeasured).toBe(1);
  });
});

describe('SessionsDigestState — turn days', () => {
  it('derives each day\'s turns from the store\'s hours, unchanged by a range switch', async () => {
    const hour = Math.floor(Date.now() / 3_600_000);
    const fetcher = vi.fn(async () => read([], [[hour, 9, 0, null, null]]));
    const s = new SessionsDigestState(fetcher, [], '7d', null, [[hour, 4, 1, 100, 10]]);
    expect(s.turnDays.at(-1)).toMatchObject({ turns: 4, corrections: 1, ftr: 0.75, tokens: 110 });
    await s.setRange('30d');
    expect(s.turnDays).toHaveLength(30);
    // Same store, wider axis — the day still reads 4 turns, not a refetch's 9.
    expect(s.turnDays.at(-1)).toMatchObject({ turns: 4, corrections: 1, ftr: 0.75, tokens: 110 });
    expect(fetcher).not.toHaveBeenCalled();
  });
});
