// Sessions digest — reactive view state, as one store + filtered views (#113).
//
// The store is the widest-range pull (90d rows + hourly activity), fetched
// lazily: once by the page load, and again only by `retry()`. The range window
// is a pure view filter over that store — switching it never refetches, so
// every view (list, totals, bands, turn charts) reads one consistent snapshot
// and the shared days of two ranges are identical by construction. The chart
// chip and mini-cycler are view state over the same store (spec wrong-gate:
// "chart flips and the totals row goes stale"). The pull goes through an
// injected `fetcher` so the class is testable without the daemon.
//
// Shared by the Observatory Sessions screen and the workspace-scoped Sessions
// screen — the workspace page injects a workspace-scoped fetcher, the observatory
// page a multi-workspace one. Pure math lives in ./sessions-digest.ts — this
// file only adds runes + the store pull on top of it.
import type { HourActivity, SessionRow, SessionsDigest } from '$lib/types.js';
import { failureReason, readOutcome, type ApiResult } from '$lib/api.js';
import {
  activityByDay,
  buildDays,
  computeTotals,
  enrich,
  nextMiniMode,
  recencyRange,
  sessionSpans,
  sessionsInWindow,
  turnsByDay,
  type ActivityDay,
  type ChartVariant,
  type DigestTotals,
  type EnrichedSession,
  type MiniMode,
  type SessionSpan,
  type TurnDay,
  type SessionRange,
} from './sessions-digest.js';

/** One range's read: the session rows, and the work by the hour it happened. */
export interface DigestRead {
  sessions: SessionRow[];
  activity: HourActivity[];
}

/** Fetches a range, or why it could not be read. Injected so the page binds the
 *  real api client and specs bind a fake — keeping this class free of transport
 *  concerns. */
export type SessionsFetcher = (range: SessionRange) => Promise<ApiResult<DigestRead>>;

/** The digest read for a range — scoped to one workspace when given (the
 *  endpoint takes `range` and `workspace` additively) — as its rows. One fetcher
 *  for the Observatory screen and the workspace tab. */
export function sessionsFetcher(
  api: { tryGetSessionsDigest: (range?: string, workspace?: string) => Promise<ApiResult<SessionsDigest>> },
  workspaceId?: string,
): SessionsFetcher {
  return async (range) => {
    const read = await api.tryGetSessionsDigest(range, workspaceId);
    return read.ok ? { ok: true, data: { sessions: read.data.sessions, activity: read.data.activity } } : read;
  };
}

/** A Sessions page's first load: the widest pull, or why it could not be read
 *  (#288) — never the empty digest that read as a quiet week. One pull only:
 *  the rows seed the store, and the range (the caller's, else the workspace's
 *  recency, `recencyRange`) is the initial view filtered from them. A narrower
 *  range is never fetched separately, so the page cannot open on one snapshot
 *  and switch on another (#113). */
export async function loadSessionsDigest(fetcher: SessionsFetcher, range?: SessionRange) {
  const widest: SessionRange = '90d';
  const { data, error } = readOutcome(await fetcher(widest));
  if (!data) return { sessions: null, activity: null, range: range ?? widest, error };
  return {
    sessions: data.sessions,
    activity: data.activity,
    range: range ?? recencyRange(data.sessions.map((s) => s.startedAt)),
    error: null,
  };
}

export class SessionsDigestState {
  /** The big chart selected by the 4-chip group. Default `trend`. */
  chart = $state<ChartVariant>('trend');
  /** The header mini-cycler mode. `pulse` is reachable ONLY here. */
  miniMode = $state<MiniMode>('numbers');
  /** Active time window — a view filter over the store. Changing it never
   *  fetches; the narrower views are slices of the widest pull (#113). */
  range = $state<SessionRange>('7d');
  /** The store: the widest pull's rows (newest-first from the daemon). Views
   *  filter these by `range`; only `retry()` replaces them. */
  storeSessions = $state<SessionRow[]>([]);
  /** The store's work by the hour it happened (turns, corrections, tokens).
   *  `turnsByDay` restricts it to the view's axis. */
  storeHours = $state<HourActivity[]>([]);
  /** In-flight flag for a store re-pull (`retry()`). */
  loading = $state(false);
  /** Why the rows for the active range could not be read, or null (#288). */
  error = $state<string | null>(null);

  #fetcher: SessionsFetcher;

  /** `initialSessions` is null when the first load failed; `initialError` says why. */
  constructor(
    fetcher: SessionsFetcher,
    initialSessions: SessionRow[] | null = [],
    initialRange: SessionRange = '7d',
    initialError: string | null = null,
    initialHours: HourActivity[] | null = [],
  ) {
    this.#fetcher = fetcher;
    this.storeSessions = initialSessions ?? [];
    this.storeHours = initialHours ?? [];
    this.range = initialRange;
    this.error = initialError;
  }

  /** Ordered day-axis keys for the active range. */
  get days(): string[] {
    return buildDays(this.range);
  }

  /** The store's rows belonging to the active range's axis. */
  get sessions(): SessionRow[] {
    return sessionsInWindow(this.storeSessions, this.days);
  }

  /** The store's hourly activity, unfiltered — the day aggregations restrict
   *  it to the active axis themselves. */
  get hours(): HourActivity[] {
    return this.storeHours;
  }

  /** Every visible row with its derived display fields. */
  get enriched(): EnrichedSession[] {
    return enrich(this.sessions);
  }

  /** Agent and your active time per local day (the bands chart), and how many
   *  sessions carry no hours yet. */
  get activity(): { days: ActivityDay[]; unmeasured: number; spans: SessionSpan[] } {
    return { ...activityByDay(this.sessions, this.days), spans: sessionSpans(this.sessions, this.days) };
  }

  /** Turns, corrections, first-try rate and tokens per local day — Trend, Stream and
   *  Tokens, so a session that ran for days counts on each of them. */
  get turnDays(): TurnDay[] {
    return turnsByDay(this.hours, this.days);
  }

  /** Header stat strip + quality tally over the whole visible slice. */
  get totals(): DigestTotals {
    return computeTotals(this.enriched);
  }

  setChart(chart: ChartVariant): void {
    this.chart = chart;
  }

  cycleMiniMode(): void {
    this.miniMode = nextMiniMode(this.miniMode);
  }

  /** Switch the active range view. Purely local — the store already holds
   *  the widest pull, and every narrower view is a slice of it (#113). */
  setRange(range: SessionRange): void {
    this.range = range;
  }

  /** Re-pull the widest store — the page's Retry. A failed pull drops the
   *  store's rows so they cannot pass as fresh. */
  async retry(): Promise<void> {
    this.loading = true;
    const read = await this.#fetcher('90d');
    this.storeSessions = read.ok ? read.data.sessions : [];
    this.storeHours = read.ok ? read.data.activity : [];
    this.error = read.ok ? null : failureReason(read.error);
    this.loading = false;
  }
}
