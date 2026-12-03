import { describe, it, expect } from 'vitest';
import { statSpan } from './stat-span.js';

describe('statSpan', () => {
  it('leaves short labels and values to rokkit', () => {
    expect(statSpan('Now', 2)).toBeUndefined();
    expect(statSpan('Soon', 4)).toBeUndefined();
    expect(statSpan('Down', 31)).toBeUndefined();
  });

  it('spans two columns past four label characters', () => {
    // A span-1 column (~55px content at the default 1280 window) fits about
    // four tracked capitals beside a kanji mark; five or more wrap.
    expect(statSpan('Repos', 6)).toBe(2);
    expect(statSpan('Edges', 876)).toBe(2);
    expect(statSpan('Upward', 5)).toBe(2);
    expect(statSpan('Modules', 81)).toBe(2);
  });

  it('spans three columns past twelve label characters', () => {
    expect(statSpan('Same layer · down', '13 · 31')).toBe(3);
    expect(statSpan('Completed today', 4)).toBe(3);
  });

  it('spans two columns past five value characters', () => {
    expect(statSpan('Calls', '12,136')).toBe(2);
    expect(statSpan('Symbols', 1234567)).toBe(2);
  });

  it('counts value text, not the raw number', () => {
    expect(statSpan('Now', 20)).toBeUndefined();
    expect(statSpan('Now', 123456)).toBe(2);
    expect(statSpan('FTR · 14d', '75%')).toBe(2);
  });
});
