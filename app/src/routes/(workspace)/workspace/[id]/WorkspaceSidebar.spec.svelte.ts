// @vitest-environment jsdom
import { describe, it, expect, afterEach } from "vitest";
import { flushSync } from "svelte";
import { mountComponent } from "$lib/test-mount.js";
import WorkspaceSidebar from "./WorkspaceSidebar.svelte";

let cleanup: Array<() => void> = [];
afterEach(() => {
  cleanup.forEach((fn) => fn());
  cleanup = [];
});

const base = {
  workspaceId: "w1",
  name: "sensei",
  icon: { kind: "kanji" as const, glyph: "場" },
  ftr14d: null,
};

// #549: release-toggle gating. An off module hides its sections; the untagged
// core (About) stays; an unloaded ({}) states map shows everything.
describe("WorkspaceSidebar toggle gating", () => {
  const mountGated = (toggleStates: Record<string, boolean>) => {
    const m = mountComponent(WorkspaceSidebar, { ...base, toggleStates });
    cleanup.push(m.destroy);
    flushSync();
    return m.container;
  };

  it("hides sections whose module is off", () => {
    const c = mountGated({ "delivery-trackers": false });
    const t = c.textContent ?? "";
    expect(t).not.toContain("Tickets");
    expect(t).not.toContain("Delivery Metrics");
  });

  it("keeps the untagged core and drops a fully-off group", () => {
    const c = mountGated({ "delivery-trackers": false, "diagrams-codemap": false });
    const t = c.textContent ?? "";
    expect(t).toContain("About");
    expect(t).not.toContain("Diagrams");
  });
});
