/** Span for a shell-band stat card. Rokkit sizes a card from its content,
 *  but its title threshold (11 chars) assumes no mark: beside a kanji mark a
 *  span-1 column fits about four tracked capitals at the default 1280 window,
 *  and five or more wrap — likewise six digits exactly fill the card. Longer
 *  labels take two columns, the longest three; anything else defers to rokkit
 *  (undefined), which keeps sizing values and descriptions.
 *
 *  Temporary company for the app.css size override: both go away when rokkit
 *  ships the StatCard size prop (sensei-hq/rokkit#228) and bands pass spans
 *  plus sizes per card. */
export function statSpan(title: string, value: string | number): 2 | 3 | undefined {
  if (title.length > 12) return 3;
  if (title.length > 4 || String(value).length > 5) return 2;
  return undefined;
}
