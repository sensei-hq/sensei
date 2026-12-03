// packages/ui/stat-span.js — span for a stat card, decided once.
//
// Rokkit sizes a card from its content, but its title threshold (11 chars)
// assumes no mark: beside a kanji mark a span-1 column (~65px content) fits
// about four tracked capitals at the default 1280 window, and five or more
// wrap — likewise six digits exactly fill the card. Longer labels take two
// columns, the longest three; anything else defers to rokkit (undefined),
// which keeps sizing values and descriptions.
//
// Temporary company for stat-card-sizing.css: both go away when rokkit ships
// the StatCard size prop (sensei-hq/rokkit#228) and bands pass spans plus
// sizes per card.

/**
 * Columns of 12 the card needs for its label and value, or undefined to
 * let rokkit decide.
 *
 * @param {string} title
 * @param {string | number} value
 * @returns {2 | 3 | undefined}
 */
export function statSpan(title, value) {
  if (title.length > 12) return 3;
  if (title.length > 4 || String(value).length > 5) return 2;
  return undefined;
}
