import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import config from "../../rokkit.config.js";
import { zenSumi } from "@rokkit/unocss/palettes";
import {
  brightTextOnTint,
  inkOnTint,
  overriddenRokkitTokens,
  sources,
} from "../../../packages/ui/guards/theme-guards";

// The user (2026-10-27): rokkit's zen-sumi styles are the look — no app
// overrides. The app had repainted `primary` in ink (Toggle's selected fill, the
// Switch's on track and the List's active icon came out black and white, not
// vermillion), forced List and Toggle label colours, resized the main sidebar's
// List and recoloured the primary Button.
const ROKKIT_PARTS = /\[data-(list|list-item|list-group|list-separator|item-[a-z]+|toggle|toggle-option|toggle-label|switch|switch-track|switch-thumb|button|tabs|select|tree|menu|dropdown|pill)\]/;

describe("rokkit's zen-sumi styles, as shipped", () => {
  it("app.css restyles no rokkit part", () => {
    const css = readFileSync(resolve(__dirname, "../app.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    const rules = css.split("}").map((r) => r.split("{")[0].trim()).filter((sel) => ROKKIT_PARTS.test(sel));
    expect(rules).toEqual([]);
  });

  it("the config leaves primary and on-primary to the skin", () => {
    const overrides = (config as { overrides?: Record<string, unknown> }).overrides ?? {};
    expect(Object.keys(overrides)).not.toContain("primary");
    expect(Object.keys(overrides)).not.toContain("on-primary");
  });
});

// The user (2026-10-28): rokkit, sensei and the dōjō share one theme — rokkit's
// zen-sumi family, imported, not a copy. The dōjō runs the same guards over its own
// config and sources (dojo/src/lib/rokkit-defaults.spec.ts).
describe("the app wears rokkit's zen-sumi", () => {
  it("takes its palettes and skin from @rokkit/unocss/palettes", () => {
    expect(config.palettes).toEqual(zenSumi.palettes);
    expect(config.skin).toEqual(zenSumi.skin);
  });

  it("overrides none of rokkit's tokens", () => {
    expect(overriddenRokkitTokens(config)).toEqual([]);
  });
});

// packages/ui is the family every frontend renders (M4, r1), so the app's guard covers it.
const FRONTENDS = ["app/src", "packages/ui"];

describe("text on a soft tint", () => {
  const root = resolve(__dirname, "../../..");
  const files = FRONTENDS.flatMap((d) => sources(join(root, d)));

  it("finds the frontends' sources", () => {
    expect(files.length).toBeGreaterThan(300);
  });

  it("never draws a role's bright text on its own tint", () => {
    expect(brightTextOnTint(files, root)).toEqual([]);
  });

  it("never draws ink on a soft tint, nor inside one", () => {
    expect(inkOnTint(files, root)).toEqual([]);
  });
});
