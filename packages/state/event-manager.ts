/**
 * Generic SSE event manager — subscriber/observer pattern.
 *
 * Streams an SSE endpoint over fetch + ReadableStream (not the browser's
 * EventSource: #120 — webview delivery of EventSource proved unreliable
 * enough to freeze the scan screen, and fetch streaming is testable
 * outside a browser). Parses `data:` blocks, dispatches to handlers,
 * auto-reconnects on failure resuming from the last event id, and
 * disconnects when the last handler unsubscribes.
 */

export type EventHandler<T> = (event: T) => void;

/** Called when a payload fails to parse; the payload is skipped and the stream keeps going. */
export type ParseErrorHandler = (error: unknown, data: string) => void;

type ReadyWaiter = { resolve: () => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> };

export class EventManager<T> {
  /** Fires on every socket open, initial and reconnects (F8: routes re-read
   *  on reconnect — broadcast has no replay). */
  onopen: (() => void) | null = null;
  /** Fires when the socket errors (before the scheduled reconnect), so
   *  states can hold the fault instead of freezing on stale data. */
  onerror: (() => void) | null = null;

  private handlers: EventHandler<T>[] = [];
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private abort: AbortController | null = null;
  /** 'connecting' while a fetch is in flight, 'open' once headers land. */
  private state: 'idle' | 'connecting' | 'open' = 'idle';
  /** Bumped per attempt and per teardown; stale loops exit on mismatch. */
  private generation = 0;
  private lastEventId: string | null = null;
  private readyWaiters: ReadyWaiter[] = [];

  constructor(
    private url: string,
    private parse: (data: string) => T,
    private reconnectMs = 3000,
    private onError: ParseErrorHandler = (error, data) =>
      console.warn(`[EventManager] ${url}: payload failed to parse, skipped`, error, data),
  ) {}

  /** Subscribe a handler. Returns an unsubscribe function. */
  subscribe(handler: EventHandler<T>): () => void {
    this.handlers.push(handler);
    if (this.state === 'idle' && this.reconnectTimer === null) this.connect();
    return () => this.unsubscribe(handler);
  }

  /**
   * Resolve once the stream is open (or immediately if already open).
   * Use after subscribe() and before triggering server-side work whose
   * broadcast events you need to capture — without this, the POST that
   * kicks the work can land before the SSE handshake completes, and the
   * first wave of events fans out to zero subscribers.
   */
  ready(timeoutMs = 5000): Promise<void> {
    if (this.state === 'open') return Promise.resolve();
    if (this.state === 'idle') return Promise.reject(new Error('not connected'));
    return new Promise((resolve, reject) => {
      const waiter: ReadyWaiter = {
        resolve,
        reject,
        timer: setTimeout(() => {
          this.readyWaiters = this.readyWaiters.filter((w) => w !== waiter);
          reject(new Error('sse open timeout'));
        }, timeoutMs),
      };
      this.readyWaiters.push(waiter);
    });
  }

  /** Number of active subscribers. */
  get subscriberCount(): number {
    return this.handlers.length;
  }

  /** Whether the stream is open. */
  get connected(): boolean {
    return this.state === 'open';
  }

  /** Tear down — remove all handlers and close connection. */
  destroy() {
    this.handlers = [];
    this.disconnect();
  }

  private unsubscribe(handler: EventHandler<T>) {
    this.handlers = this.handlers.filter((h) => h !== handler);
    if (this.handlers.length === 0) this.disconnect();
  }

  private connect() {
    this.clearReconnect();
    const gen = ++this.generation;
    this.state = 'connecting';
    const abort = new AbortController();
    this.abort = abort;
    void this.run(gen, abort.signal);
  }

  private async run(gen: number, signal: AbortSignal): Promise<void> {
    try {
      const headers: Record<string, string> = { Accept: 'text/event-stream' };
      if (this.lastEventId !== null) headers['Last-Event-ID'] = this.lastEventId;
      const res = await fetch(this.url, { headers, signal });
      if (gen !== this.generation) return;
      if (!res.ok || !res.body) throw new Error(`SSE open failed: ${res.status}`);

      this.state = 'open';
      const waiters = this.readyWaiters;
      this.readyWaiters = [];
      for (const w of waiters) {
        clearTimeout(w.timer);
        w.resolve();
      }
      this.onopen?.();

      const reader = res.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';
      for (;;) {
        const { done, value } = await reader.read();
        if (gen !== this.generation) return;
        if (done) break;
        buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, '\n');
        let idx: number;
        while ((idx = buffer.indexOf('\n\n')) >= 0) {
          const block = buffer.slice(0, idx);
          buffer = buffer.slice(idx + 2);
          this.dispatchBlock(block);
        }
      }
      // Clean end of stream: the peer went away — same handling as a drop.
      throw new Error('SSE stream ended');
    } catch {
      if (gen !== this.generation || signal.aborted) return;
      this.fail();
    }
  }

  /** One SSE block (`field: value` lines) → at most one dispatched event. */
  private dispatchBlock(block: string): void {
    const dataLines: string[] = [];
    for (const line of block.split('\n')) {
      if (line.startsWith(':')) continue; // heartbeat comment
      if (line.startsWith('data:')) dataLines.push(line.slice(5).replace(/^ /, ''));
      else if (line.startsWith('id:')) this.lastEventId = line.slice(3).trim();
    }
    if (dataLines.length === 0) return;

    const data = dataLines.join('\n');
    let parsed: T;
    try {
      parsed = this.parse(data);
    } catch (error) {
      this.onError(error, data);
      return;
    }
    for (const handler of [...this.handlers]) {
      try {
        handler(parsed);
      } catch (error) {
        // A handler bug must not kill the stream (or the remaining
        // handlers): log it and keep dispatching. Parse failures stay
        // on onError above; this is never reported there.
        console.error(`[EventManager] ${this.url}: handler threw`, error);
      }
    }
  }

  private fail() {
    this.state = 'idle';
    this.abort = null;
    this.onerror?.();
    if (this.handlers.length > 0) {
      this.reconnectTimer = setTimeout(() => this.connect(), this.reconnectMs);
    }
  }

  private disconnect() {
    this.clearReconnect();
    this.generation += 1;
    this.abort?.abort();
    this.abort = null;
    this.state = 'idle';
  }

  private clearReconnect() {
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }
}
