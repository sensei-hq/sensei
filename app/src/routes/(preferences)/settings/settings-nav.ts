import { resolveActiveHref as resolveRailHref } from "$lib/rail";
import { filterNavByModule } from "$lib/toggles";
/**
 * Settings rail data — pure, no runes.
 *
 * Mirrors observatory-nav.ts in shape (grouped rokkit List with a leaf-with-
 * separator tail) so ObservatorySidebar's rail interaction rules apply here
 * unchanged. Kept module-local so the structure + active-matching are
 * unit-testable without mounting the List or the SvelteKit page store.
 *
 * Sub-routes land in Slice B; this module only names them.
 */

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
  badge?: string | number;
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

const link = (
  kanji: string,
  icon: string,
  text: string,
  href: string,
  module?: string,
): NavLink => ({
  kanji,
  icon,
  text,
  href,
  value: href,
  ...(module === undefined ? {} : { module }),
});

/**
 * Build the Settings rail. Three grouped clusters + a trailing Extensions leaf
 * after a separator. No badges yet — hooks in the shape so counts can land
 * later without a rail restructure.
 */
export function buildNavItems(states: Record<string, boolean> = {}): NavEntry[] {
  const entries: NavEntry[] = [
    // You — identity and the assistants sensei talks to.
    {
      text: "You",
      children: [
        link("名", "i-solar-user-id-bold-duotone", "General", "/settings/general"),
        link("連", "i-solar-chat-round-dots-bold-duotone", "Assistants", "/settings/assistants", "setup-assistants"),
      ],
    },
    // Sources — where code + docs come from.
    {
      text: "Sources",
      children: [
        link("庵", "i-solar-folder-2-bold-duotone", "Roots", "/settings/roots", "setup-assistants"),
        link("組", "i-solar-folder-open-bold-duotone", "Workspaces", "/settings/workspaces", "setup-assistants"),
        link("書", "i-solar-book-bookmark-bold-duotone", "Libraries", "/settings/libraries", "libraries-docs"),
      ],
    },
    // Reasoning — models, chains, providers, and role assignments. Inference
    // already covers the role → chain wiring (InferenceAssignmentsPanel is a
    // live editor), so there is no separate Assignments entry. Providers is
    // the API-key surface for cloud routers (Keychain-backed).
    {
      text: "Reasoning",
      children: [
        link("器", "i-solar-tuning-2-bold-duotone", "Instruments", "/settings/instruments", "instruments-marketplace"),
        link("鍵", "i-solar-key-bold-duotone", "Providers", "/settings/providers", "inference-gateway"),
        link("想", "i-solar-cpu-bolt-bold-duotone", "Inference", "/settings/inference", "inference-gateway"),
      ],
    },
    // Measurement — what sensei measures, and why a metric is not current.
    // Deliberately not folded into Reasoning: that cluster is models, chains and
    // providers, i.e. how sensei THINKS. Metric activation is a cost decision
    // recorded by the dōjō that owns the repository, which is a different
    // question and would be buried next to Inference.
    {
      text: "Measurement",
      children: [link("測", "i-solar-chart-2-bold-duotone", "Metrics", "/settings/metrics", "metrics-impact")],
    },
    // Dōjō — the credential that reaches it, and what has been agreed. NOT the
    // connections editor: `/dojo/connections` already owns choosing WHICH dōjōs,
    // and rebuilding that list here would be a second copy to keep in step. These
    // two are what had no surface at all — a forge token could only be seen after
    // it died (the sign-in overlay) or from a terminal.
    {
      text: "Dōjō",
      children: [link("結", "i-solar-link-round-bold-duotone", "Connection", "/settings/dojo", "dojo-collab")],
    },
    { type: "separator" },
    link("拡", "i-solar-widget-add-bold-duotone", "Extensions", "/settings/extensions", "instruments-marketplace"),
  ];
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
 * otherwise the longest href that is a path prefix. Empty string when nothing
 * matches — the caller decides whether to fall back to a default.
 */
export function resolveActiveHref(pathname: string): string {
  return resolveRailHref(pathname, allHrefs(), []);
}

/** The icon of the rail entry at `href` (#133), for that screen's header. */
export function railIcon(href: string): string | undefined {
  return allLinks().find((l) => l.href === href)?.icon;
}
