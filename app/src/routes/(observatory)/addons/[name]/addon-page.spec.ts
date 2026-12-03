import { describe, it, expect } from "vitest";
import { addonView } from "./addon-page";

const fake = { name: "fake", module: "fake", url: "http://127.0.0.1:7799/ui", title: "Fake", glyph: "継" };

describe("addonView (relay spec E3)", () => {
  it("frames the add-on's own UI", () => {
    expect(addonView("fake", [fake], null)).toEqual({ kind: "frame", title: "Fake", url: fake.url });
  });

  it("says the read failed rather than claiming the add-on is absent", () => {
    expect(addonView("fake", [], "unreadable")).toEqual({ kind: "error", message: "unreadable" });
  });

  it("says an add-on that is not installed or not enabled is not available", () => {
    expect(addonView("other", [fake], null)).toEqual({ kind: "absent", name: "other" });
  });
});
