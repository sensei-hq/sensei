/**
 * Tests for the generic EventManager over its fetch-stream transport (#120).
 *
 * The manager used to ride the browser's EventSource; the replacement
 * (fetch + ReadableStream) keeps the same subscribe/dispatch/reconnect
 * interface but needs no EventSource global — which WKWebView delivery
 * made suspect, and which made the manager untestable outside a browser.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { EventManager } from './event-manager.js';

// ── Fake fetch streaming ─────────────────────────────────────────────────────

class FakeStream {
  stream: ReadableStream<Uint8Array>;
  private controller: ReadableStreamDefaultController<Uint8Array> | null = null;
  private encoder = new TextEncoder();

  constructor() {
    this.stream = new ReadableStream<Uint8Array>({
      start: (controller) => {
        this.controller = controller;
      },
    });
  }

  push(text: string) {
    this.controller?.enqueue(this.encoder.encode(text));
  }

  end() {
    this.controller?.close();
  }

  fail(error: unknown) {
    this.controller?.error(error);
  }
}

type FetchCall = { url: string; init: RequestInit; stream: FakeStream };

let calls: FetchCall[] = [];

function fakeFetch(): typeof fetch {
  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const stream = new FakeStream();
    calls.push({ url: String(input), init: init ?? {}, stream });
    return { ok: true, status: 200, body: stream.stream } as Response;
  }) as typeof fetch;
}

const frame = (data: string, id?: number) =>
  `${id === undefined ? '' : `id: ${id}\n`}data: ${data}\n\n`;

async function flush(): Promise<void> {
  // Let the read loop drain queued chunks.
  await vi.waitFor(() => {});
  await new Promise((r) => setTimeout(r, 0));
}

beforeEach(() => {
  calls = [];
  vi.stubGlobal('fetch', fakeFetch());
});

afterEach(() => {
  vi.unstubAllGlobals();
});

// ── Tests ────────────────────────────────────────────────────────────────────

describe('EventManager', () => {
  it('connects with a fetch stream when the first subscriber arrives', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    expect(calls).toHaveLength(0);

    mgr.subscribe(() => {});
    expect(calls).toHaveLength(1);
    expect(calls[0]!.url).toBe('http://test/sse');
    const headers = calls[0]!.init.headers as Record<string, string>;
    expect(headers.Accept).toBe('text/event-stream');
    mgr.destroy();
  });

  it('dispatches parsed events to handlers, across chunk boundaries', async () => {
    const mgr = new EventManager<{ type: string }>('http://test/sse', (d) => JSON.parse(d));
    const received: { type: string }[] = [];
    mgr.subscribe((e) => received.push(e));

    // One frame split across two reads must still dispatch whole.
    calls[0]!.stream.push('data: {"type":"file_');
    calls[0]!.stream.push('indexed"}\n\n');
    await flush();
    calls[0]!.stream.push(frame('{"type":"repo_done"}'));
    await flush();

    expect(received).toEqual([{ type: 'file_indexed' }, { type: 'repo_done' }]);
    mgr.destroy();
  });

  it('joins multi-line data blocks and ignores heartbeat comments', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    const received: string[] = [];
    mgr.subscribe((e) => received.push(e));

    calls[0]!.stream.push(': stream-heartbeat\n\n');
    calls[0]!.stream.push('data: first\ndata: second\n\n');
    await flush();

    expect(received).toEqual(['first\nsecond']);
    mgr.destroy();
  });

  it('supports multiple subscribers over one connection', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    const a: string[] = [];
    const b: string[] = [];
    mgr.subscribe((e) => a.push(e));
    mgr.subscribe((e) => b.push(e));

    expect(calls).toHaveLength(1);
    calls[0]!.stream.push(frame('hello'));
    await flush();
    expect(a).toEqual(['hello']);
    expect(b).toEqual(['hello']);
    mgr.destroy();
  });

  it('unsubscribe stops receiving events; last unsubscribe aborts the fetch', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    const received: string[] = [];

    const unsub = mgr.subscribe((e) => received.push(e));
    calls[0]!.stream.push(frame('first'));
    await flush();
    unsub();

    expect(received).toEqual(['first']);
    expect((calls[0]!.init.signal as AbortSignal).aborted).toBe(true);
    expect(mgr.connected).toBe(false);
  });

  it('destroy removes all handlers and aborts', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    mgr.subscribe(() => {});
    mgr.subscribe(() => {});
    await flush();

    expect(mgr.subscriberCount).toBe(2);
    mgr.destroy();
    expect(mgr.subscriberCount).toBe(0);
    expect((calls[0]!.init.signal as AbortSignal).aborted).toBe(true);
  });

  it('skips a payload that fails to parse and still dispatches the next one', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const mgr = new EventManager<object>('http://test/sse', (d) => JSON.parse(d));
    const received: object[] = [];
    mgr.subscribe((e) => received.push(e));

    calls[0]!.stream.push(frame('not valid json'));
    calls[0]!.stream.push(frame('{"ok":true}'));
    await flush();

    expect(received).toEqual([{ ok: true }]);
    warn.mockRestore();
    mgr.destroy();
  });

  it('reports a parse failure to the injected onError with the raw payload', async () => {
    const errors: { error: unknown; data: string }[] = [];
    const mgr = new EventManager<object>(
      'http://test/sse',
      (d) => JSON.parse(d),
      3000,
      (error, data) => errors.push({ error, data }),
    );
    const received: object[] = [];
    mgr.subscribe((e) => received.push(e));

    calls[0]!.stream.push(frame('not valid json'));
    calls[0]!.stream.push(frame('{"ok":true}'));
    await flush();

    expect(errors).toHaveLength(1);
    expect(errors[0]!.data).toBe('not valid json');
    expect(errors[0]!.error).toBeInstanceOf(SyntaxError);
    expect(received).toEqual([{ ok: true }]);
    mgr.destroy();
  });

  it('a throwing handler is not a parse failure and does not stop other handlers', async () => {
    const errors: unknown[] = [];
    const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
    const mgr = new EventManager<object>(
      'http://test/sse',
      (d) => JSON.parse(d),
      3000,
      (error) => errors.push(error),
    );
    const received: object[] = [];
    mgr.subscribe(() => {
      throw new Error('handler bug');
    });
    mgr.subscribe((e) => received.push(e));

    calls[0]!.stream.push(frame('{"ok":true}'));
    calls[0]!.stream.push(frame('{"ok":false}'));
    await flush();

    expect(received).toEqual([{ ok: true }, { ok: false }]);
    expect(errors).toEqual([]);
    expect(logged).toHaveBeenCalledTimes(2);
    logged.mockRestore();
    mgr.destroy();
  });

  it('reconnects after the stream ends, resuming from the last event id', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d, 10);
    mgr.subscribe(() => {});
    calls[0]!.stream.push(frame('one', 41));
    await flush();
    calls[0]!.stream.end();

    await vi.waitFor(() => expect(calls).toHaveLength(2));
    const headers = calls[1]!.init.headers as Record<string, string>;
    expect(headers['Last-Event-ID']).toBe('41');
    mgr.destroy();
  });

  it('reports connection failures outward so states can hold the fault', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        throw new Error('refused');
      }),
    );
    const seen: string[] = [];
    const mgr = new EventManager<string>('http://test/sse', (d) => d, 10);
    mgr.onerror = () => seen.push('dropped');
    try {
      mgr.subscribe(() => {});
      // Every failed attempt reports (states hold the fault idempotently);
      // at least one must land.
      await vi.waitFor(() => expect(seen.length).toBeGreaterThan(0));
      expect(seen.every((s) => s === 'dropped')).toBe(true);
    } finally {
      mgr.destroy();
    }
  });

  it('does not reconnect after destroy', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d, 10);
    mgr.subscribe(() => {});
    mgr.destroy();
    calls[0]!.stream.end();

    await new Promise((r) => setTimeout(r, 60));
    expect(calls).toHaveLength(1);
  });

  it('fires onopen on every (re)connect', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d, 10);
    const opened: number[] = [];
    mgr.onopen = () => opened.push(calls.length);
    mgr.subscribe(() => {});
    await flush();
    expect(opened).toEqual([1]);

    calls[0]!.stream.end();
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    await flush();
    expect(opened).toEqual([1, 2]);
    mgr.destroy();
  });

  it('ready() resolves once open and rejects when never connected', async () => {
    const mgr = new EventManager<string>('http://test/sse', (d) => d);
    await expect(mgr.ready(50)).rejects.toThrow('not connected');

    mgr.subscribe(() => {});
    await expect(mgr.ready(1000)).resolves.toBeUndefined();
    expect(mgr.connected).toBe(true);
    mgr.destroy();
  });
});
