/**
 * What an add-on's page shows (relay spec E3) — pure, so each state is pinned
 * without mounting. The add-on serves its own UI on its loopback URL; the page
 * frames it. A failed read is said as one, never as "not installed".
 */
import type { AddonNav } from "$lib/api";
import { iconForKanji } from "$lib/glyph-vocabulary";
import { ADDON_ICON } from "../../observatory-nav";

export interface AddonMark {
  kanji: string;
  icon: string;
}

/** The mark of the add-on page when no add-on's own glyph applies: 拡, extend. */
export const ADDONS_MARK: AddonMark = { kanji: "拡", icon: iconForKanji("拡") ?? ADDON_ICON };

export type AddonView =
  | { kind: "frame"; title: string; url: string; mark: AddonMark }
  | { kind: "error"; message: string; mark: AddonMark }
  | { kind: "absent"; name: string; mark: AddonMark };

export function addonView(name: string, addons: AddonNav[], error: string | null): AddonView {
  if (error) return { kind: "error", message: error, mark: ADDONS_MARK };
  const addon = addons.find((a) => a.name === name);
  if (!addon) return { kind: "absent", name, mark: ADDONS_MARK };
  return {
    kind: "frame",
    title: addon.title,
    url: addon.url,
    mark: { kanji: addon.glyph, icon: iconForKanji(addon.glyph) ?? ADDON_ICON },
  };
}
