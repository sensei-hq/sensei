/**
 * Observatory rail data — pure, no runes.
 *
 * Shapes the entries for the rokkit `List` (see ObservatorySidebar.svelte) and
 * resolves which entry the current route should highlight. Kept separate from
 * the component so the structure + active-matching are unit-testable without
 * mounting the List or the SvelteKit `page` store.
 *
 * Rail layout mirrors docs/mockups/Sensei/lib/observatory.jsx (~L247-323).
 */

import { resolveActiveHref as resolveRailHref } from "$lib/rail";
import { filterNavByModule } from "$lib/toggles";
import { iconForKanji } from "$lib/glyph-vocabulary";
import type { AddonNav } from "$lib/api";
import { WORKSPACE_ICON } from "./workspaces/buckets";

/** A navigable rail entry. `value` mirrors `href` so List's value-match
 * (`proxy.value === value`) highlights the active route. `module` names the
 * release-toggle module that owns the entry (#549); untagged entries are
 * core plumbing and always stay. */
export interface NavLink {
  kanji: string;
  /** The Solar Bold Duotone class shown in icon mode (#133). */
  icon: string;
  text: string;
  href: string;
  value: string;
  snippet?: string;
  badge?: string | number;
  alert?: boolean;
  module?: string;
}

/** A static cluster label with its children (List `collapsible={false}`). */
export interface NavGroup {
  text: string;
  children: NavLink[];
}

/** Thin divider rendered by List as `<hr data-list-separator>`. */
export interface NavSeparator {
  type: "separator";
}

export type NavEntry = NavLink | NavGroup | NavSeparator;

export interface NavOptions {
  /** Focus mode collapses the rail to anchors + "Needs you". */
  /** Live workspace count for the Workspaces badge (from `appState.workspaceCount`). */
  workspaceCount?: number;
  /** Installed add-ons with a UI (relay spec E3); none → no Add-ons group. */
  addons?: AddonNav[];
}

/** The icon-mode glyph for an add-on whose kanji the vocabulary does not know. */
export const ADDON_ICON = "i-solar-widget-add-bold-duotone";

const link = (
  kanji: string,
  icon: string,
  text: string,
  href: string,
  extra: Partial<Pick<NavLink, "badge" | "alert" | "module">> = {},
): NavLink => ({ kanji, icon, text, href, value: href, ...extra });

// Badge counts and the Impact alert were hardcoded MOCK placeholders — a
// fabricated "6 insights / 3 impact / alert" that lied about pending work when
// nothing was pending (the #109 fabrication audit). Removed until wired to real
// daemon counts. The only live badge is Workspaces (`workspaceCount` from app state);
// each other rail entry shows its count on its own screen, honestly.

/**
 * Build the rail entries. In Focus mode the Review group, the separator and
 * Preferences are dropped — leaving anchors + "Needs you" (just what needs a
 * decision). Dōjō connections sit in Review (reached periodically) — the entry
 * point for pairing with an employer/client/community Dōjō.
 *
 * There was an All|Focus toggle that hid Review and Settings. It is gone: the
 * rail is short enough that hiding half of it bought little, and the rokkit
 * Toggle it used has a dark-mode contrast bug in the `zen-sumi` style (the
 * hover/focus rule is not guarded against `[data-selected]`, and is more
 * specific, so focusing the chosen segment erases its own highlight).
 */
export function buildNavItems(
  { workspaceCount, addons = [] }: NavOptions = {},
  states: Record<string, boolean> = {},
): NavEntry[] {
  const entries: NavEntry[] = [
    // Anchors — where every day starts (top-level).
    link("家", "i-solar-home-smile-bold-duotone", "Today", "/", { module: "observatory-home" }),
    link("場", WORKSPACE_ICON, "Workspaces", "/workspaces", {
      badge: workspaceCount,
      module: "observatory-home",
    }),
    // Needs you — the daily payoff: everything with a pending decision.
    {
      text: "Needs you",
      children: [
        // Relay (D90): the daily hand-off, and it reads every crew — 67 of 157
        // repositories belong to no workspace, so a workspace window alone could not
        // reach them. The workspace window shows the same screen, pre-filtered.
        link("継", "i-solar-arrow-right-up-bold-duotone", "Relay", "/relay", {
          module: "relay",
        }),
        link("今", "i-solar-lightbulb-bolt-bold-duotone", "Insights", "/insights", {
          module: "learnings-knowledge",
        }),
        link("覚", "i-solar-notebook-bookmark-bold-duotone", "Memories", "/learnings", {
          module: "learnings-knowledge",
        }),
        link("果", "i-solar-graph-up-bold-duotone", "Impact", "/impact", {
          module: "metrics-impact",
        }),
        link("巻", "i-solar-routing-2-bold-duotone", "Traceability", "/traceability", {
          module: "code-intelligence",
        }),
        link("贈", "i-solar-gift-bold-duotone", "Upgrades", "/upgrades", { module: "health-ops" }),
      ],
    },
  ];

  // Add-ons — each installed add-on's own screen, in the order the daemon lists
  // them. The host names none: no add-on installed, no group.
  if (addons.length > 0) {
    entries.push({
      text: "Add-ons",
      children: addons.map((a) =>
        link(a.glyph, iconForKanji(a.glyph) ?? ADDON_ICON, a.title, `/addons/${a.name}`, {
          module: a.module,
        }),
      ),
    });
  }

  {
    // Review & diagnostics — reached periodically.
    entries.push({
      text: "Review",
      children: [
        link("録", "i-solar-history-bold-duotone", "Sessions", "/sessions", {
          module: "sessions-analysis",
        }),
        link("庫", "i-solar-library-bold-duotone", "Libraries", "/libraries", {
          module: "libraries-docs",
        }),
        link("統", "i-solar-layers-bold-duotone", "Consolidation", "/consolidation", {
          module: "learnings-knowledge",
        }),
        link("運", "i-solar-server-bold-duotone", "Operations", "/operations", {
          module: "health-ops",
        }),
        link("具", "i-solar-ruler-pen-bold-duotone", "Instruments", "/instruments", {
          module: "instruments-marketplace",
        }),
        link("診", "i-solar-clipboard-list-bold-duotone", "Logs", "/activity-logs", {
          module: "health-ops",
        }),
        link("結", "i-solar-link-circle-bold-duotone", "Dōjō", "/dojo/connections", {
          module: "dojo-collab",
        }),
        link("群", "i-solar-share-circle-bold-duotone", "Sharing", "/dojo/sharing", {
          module: "dojo-collab",
        }),
        link("源", "i-solar-database-bold-duotone", "Sources", "/knowledge-sources", {
          module: "learnings-knowledge",
        }),
        link("送", "i-solar-inbox-out-bold-duotone", "Share review", "/share-review", {
          module: "learnings-knowledge",
        }),
      ],
    });
    // Settings — visited when something needs changing.
    entries.push({ type: "separator" });
    entries.push(link("調", "i-solar-settings-bold-duotone", "Settings", "/settings"));
  }

  return filterNavByModule(entries, states) as NavEntry[];
}

/** Flatten every link from the rail. */
function allLinks(): NavLink[] {
  const out: NavLink[] = [];
  for (const e of buildNavItems()) {
    if ("href" in e) out.push(e);
    else if ("children" in e) out.push(...e.children);
  }
  return out;
}

/** Flatten every link href from the rail. */
function allHrefs(): string[] {
  return allLinks().map((l) => l.href);
}

/**
 * Which rail href should be highlighted for `pathname`. Exact match wins;
 * otherwise the longest non-root href that is a path prefix (so `/workspaces/123`
 * highlights Workspaces). `/` (Today) only matches exactly. Empty string when
 * nothing matches.
 */
export function resolveActiveHref(pathname: string): string {
  return resolveRailHref(pathname, allHrefs(), ["/"]);
}

/** The icon of the rail entry at `href` (#133), for that screen's header. */
export function railIcon(href: string): string | undefined {
  return allLinks().find((l) => l.href === href)?.icon;
}
