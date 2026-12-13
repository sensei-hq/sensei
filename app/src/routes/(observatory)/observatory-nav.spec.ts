import { describe, it, expect } from "vitest";
import { readFileSync } from "fs";
import { isSolarBoldDuotone } from "$lib/glyphs";
import {
  buildNavItems,
  resolveActiveHref,
  railIcon,
  ADDON_ICON,
  type NavGroup,
  type NavLink,
} from "./observatory-nav";

// Helpers to read the heterogeneous entry list without leaning on indices.
const groups = (entries: ReturnType<typeof buildNavItems>): NavGroup[] =>
  entries.filter((e): e is NavGroup => "children" in e);
const links = (entries: ReturnType<typeof buildNavItems>): NavLink[] =>
  entries.filter((e): e is NavLink => "href" in e);
const allLinks = (entries: ReturnType<typeof buildNavItems>): NavLink[] => [
  ...links(entries),
  ...groups(entries).flatMap((g) => g.children),
];
const byHref = (entries: ReturnType<typeof buildNavItems>, href: string) =>
  allLinks(entries).find((l) => l.href === href);

describe("buildNavItems", () => {
  it("shows anchors (top-level) + every cluster", () => {
    const entries = buildNavItems();
    expect(groups(entries).map((g) => g.text)).toEqual(["Needs you", "Review"]);

    // Anchors are top-level links; Settings is the trailing top-level link.
    const topHrefs = links(entries).map((l) => l.href);
    expect(topHrefs).toContain("/"); // Today
    expect(topHrefs).toContain("/workspaces");
    expect(topHrefs).toContain("/settings"); // Settings

    // Intake moved to the workspace window (a run always starts IN a workspace), so
    // it is NOT an observatory anchor anymore. Today is the leading anchor now.
    expect(topHrefs[0]).toBe("/");
    expect(byHref(entries, "/intake")).toBeUndefined();
  });

  it("renders a separator before Settings", () => {
    const entries = buildNavItems();
    const sepIdx = entries.findIndex(
      (e) => "type" in e && e.type === "separator",
    );
    const prefIdx = entries.findIndex(
      (e) => "href" in e && e.href === "/settings",
    );
    expect(sepIdx).toBeGreaterThanOrEqual(0);
    expect(prefIdx).toBeGreaterThan(sepIdx);
  });

  // #42: Focus mode (the restored All|Focus toggle) collapses the rail to
  // anchors + "Needs you" (+ Add-ons when present): Review, the separator
  // and Settings drop. Default keeps the full rail.
  it("drops Review, the separator and Settings in Focus", () => {
    const entries = buildNavItems({ focus: true });
    expect(groups(entries).map((g) => g.text)).toEqual(["Needs you"]);
    expect(entries.some((e) => "type" in e && e.type === "separator")).toBe(false);
    expect(byHref(entries, "/settings")).toBeUndefined();
    expect(byHref(entries, "/operations")).toBeUndefined(); // a Review child
    expect(byHref(entries, "/")).toBeDefined(); // Today anchor stays
    expect(byHref(entries, "/insights")).toBeDefined(); // Needs you stays
  });

  it("keeps the full rail by default and with focus off", () => {
    expect(groups(buildNavItems()).map((g) => g.text)).toContain("Review");
    expect(groups(buildNavItems({ focus: false })).map((g) => g.text)).toContain("Review");
  });

  // #245: the rules-sources screen existed with no way to reach it — the rail
  // rebuild dropped its entry. It sits with the dōjō entries in Review.
  it("reaches the knowledge sources screen from Review", () => {
    const review = groups(buildNavItems()).find((g) => g.text === "Review");
    expect(review?.children.map((c) => c.href)).toContain("/knowledge-sources");
  });

  it('maps Memories to /learnings and labels it "Memories"', () => {
    const mem = byHref(buildNavItems(), "/learnings");
    expect(mem?.text).toBe("Memories");
    expect(mem?.kanji).toBe("覚");
  });

  it('labels /settings "Settings"', () => {
    expect(byHref(buildNavItems(), "/settings")?.text).toBe(
      "Settings",
    );
  });

  it("does not fabricate an Impact alert or badge (was a hardcoded MOCK)", () => {
    const impact = byHref(buildNavItems(), "/impact");
    expect(impact?.kanji).toBe("果");
    expect(impact?.alert).toBeUndefined();
    expect(impact?.badge).toBeUndefined();
  });

  it("carries no fabricated badge on any non-Workspaces rail entry", () => {
    for (const l of allLinks(buildNavItems())) {
      if (l.href === "/workspaces") continue;
      expect(l.badge, `${l.href} must not carry a mock badge`).toBeUndefined();
    }
  });

  it("sets each link value equal to its href (for List active matching)", () => {
    for (const link of allLinks(buildNavItems())) {
      expect(link.value).toBe(link.href);
    }
  });

  it("uses the workspace count as the Workspaces badge", () => {
    expect(
      byHref(buildNavItems({ workspaceCount: 12 }), "/workspaces")
        ?.badge,
    ).toBe(12);
  });

  /** Which group a href sits under, so "in the Review group" is actually tested
   *  rather than merely asserted in the test name. */
  const groupOf = (href: string) =>
    groups(buildNavItems()).find((g) =>
      (g.children ?? []).some((c) => "href" in c && c.href === href),
    )?.text;

  it("surfaces Operations (the jobs center) in the Review group", () => {
    const o = byHref(buildNavItems(), "/operations");
    expect(groupOf("/operations")).toBe("Review");
    expect(o?.text).toBe("Operations");
    expect(o?.kanji).toBe("運");
    expect(o?.value).toBe("/operations");
    expect(railIcon("/operations")).toBe(o?.icon);
  });

  it("surfaces Consolidation (Tier-2 ruleset review) in the Review group", () => {
    const c = byHref(buildNavItems(), "/consolidation");
    expect(groupOf("/consolidation")).toBe("Review");
    expect(c?.text).toBe("Consolidation");
    expect(c?.kanji).toBe("統");
    expect(c?.value).toBe("/consolidation");
  });

  it("surfaces Dōjō connections in the Review group", () => {
    const dojo = byHref(buildNavItems(), "/dojo/connections");
    expect(groupOf("/dojo/connections")).toBe("Review");
    expect(dojo?.text).toBe("Dōjō");
    expect(dojo?.kanji).toBe("結");
  });

  it("surfaces Collective sharing next to Dōjō in the Review group", () => {
    const sharing = byHref(buildNavItems(), "/dojo/sharing");
    expect(groupOf("/dojo/sharing")).toBe("Review");
    expect(sharing?.text).toBe("Sharing");
    expect(sharing?.kanji).toBe("群");
  });

  it("surfaces Share review (the upstream publish-gate) in the Review group", () => {
    const review = byHref(buildNavItems(), "/share-review");
    expect(groupOf("/share-review")).toBe("Review");
    expect(review?.text).toBe("Share review");
    expect(review?.kanji).toBe("送");
    expect(review?.value).toBe("/share-review");
  });
});

describe("resolveActiveHref", () => {
  it("matches the exact route", () => {
    expect(resolveActiveHref("/")).toBe("/");
    expect(resolveActiveHref("/workspaces")).toBe("/workspaces");
    expect(resolveActiveHref("/learnings")).toBe("/learnings");
  });

  it("matches a nested route to its parent nav entry", () => {
    expect(resolveActiveHref("/workspaces/abc-123")).toBe("/workspaces");
  });

  it("does not let Today (/) swallow every route", () => {
    expect(resolveActiveHref("/sessions")).toBe("/sessions");
    expect(resolveActiveHref("/workspaces/abc")).not.toBe("/");
  });

  it("returns empty string for an unknown route", () => {
    expect(resolveActiveHref("/nope")).toBe("");
  });
});

// #133: every observatory rail entry carries BOTH a kanji and an installed Solar
// Bold Duotone icon, so neither mode can render an empty slot.
describe("observatory rail glyphs", () => {
  const solar = new Set(
    Object.keys(JSON.parse(readFileSync("node_modules/@iconify-json/solar/icons.json", "utf8")).icons),
  );
  it("gives every entry a kanji and a Solar Bold Duotone icon", () => {
    const entries = allLinks(buildNavItems());
    expect(entries.length).toBeGreaterThan(0);
    for (const l of entries) {
      expect(l.kanji, l.href).toMatch(/^\p{Script=Han}$/u);
      expect(isSolarBoldDuotone(l.icon, solar), `${l.href}: ${l.icon}`).toBe(true);
    }
  });
});

// #133: a screen's header takes its icon from its rail entry, so the two
// cannot drift apart.
describe("railIcon", () => {
  it("returns the rail entry's icon, or undefined off the rail", () => {
    expect(railIcon("/insights")).toBe("i-solar-lightbulb-bolt-bold-duotone");
    expect(railIcon("/no/such/route")).toBeUndefined();
  });
});

describe("buildNavItems — add-ons (relay spec E3)", () => {
  const fake = {
    name: "fake",
    module: "fake-mod",
    url: "http://127.0.0.1:7799/ui",
    title: "Fake",
    glyph: "継",
  };

  it("lists no add-on group when none is installed", () => {
    expect(groups(buildNavItems({ addons: [] })).map((g) => g.text)).toEqual(["Needs you", "Review"]);
  });

  it("puts each add-on in its own group after Needs you, opening its page", () => {
    const entries = buildNavItems({ addons: [fake] });
    expect(groups(entries).map((g) => g.text)).toEqual(["Needs you", "Add-ons", "Review"]);
    const entry = byHref(entries, "/addons/fake")!;
    expect(entry).toMatchObject({ kanji: "継", text: "Fake", module: "fake-mod", value: "/addons/fake" });
    const solar = new Set(
      Object.keys(JSON.parse(readFileSync("node_modules/@iconify-json/solar/icons.json", "utf8")).icons),
    );
    expect(isSolarBoldDuotone(entry.icon, solar)).toBe(true);
    expect(isSolarBoldDuotone(ADDON_ICON, solar)).toBe(true);
  });

  it("gives a glyph the vocabulary does not know the generic add-on icon", () => {
    const entry = byHref(buildNavItems({ addons: [{ ...fake, glyph: "✦" }] }), "/addons/fake")!;
    expect(entry.icon).toBe(ADDON_ICON);
  });

  it("hides an add-on whose module is off", () => {
    const entries = buildNavItems({ addons: [fake] }, { "fake-mod": false });
    expect(byHref(entries, "/addons/fake")).toBeUndefined();
    expect(groups(entries).map((g) => g.text)).not.toContain("Add-ons");
  });
});
