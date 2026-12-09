import { describe, expect, it } from "vitest";
import { TabHistory, fromState, toState } from "./mobileNav";

describe("TabHistory", () => {
  it("starts on today's root", () => {
    expect(new TabHistory().current()).toEqual({ tab: "today", note: null });
  });

  it("back inside a tab returns to the previous note", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    expect(h.back()).toEqual({ tab: "notes", note: "a.md" });
    expect(h.back()).toEqual({ tab: "notes", note: null });
  });

  it("keeps each tab's own history", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    h.select("tasks");
    expect(h.current()).toEqual({ tab: "tasks", note: null });
    expect(h.select("notes")).toEqual({ tab: "notes", note: "b.md" });
  });

  it("returns to the tab's root when the active tab is chosen again", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    expect(h.select("notes")).toEqual({ tab: "notes", note: null });
    expect(h.back()).toEqual({ tab: "today", note: null });
  });

  it("goes to today from another tab's root", () => {
    const h = new TabHistory();
    h.select("metrics");
    expect(h.back()).toEqual({ tab: "today", note: null });
  });

  it("exits from today's root", () => {
    expect(new TabHistory().back()).toBe("exit");
  });

  it("does not stack the same note twice", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("a.md");
    expect(h.back()).toEqual({ tab: "notes", note: null });
  });

  it("restores a screen from a history state", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    h.select("tasks");
    // the browser went back to an older entry: the history follows it
    expect(h.restore({ tab: "notes", note: "a.md" })).toEqual({ tab: "notes", note: "a.md" });
    expect(h.back()).toEqual({ tab: "notes", note: null });
  });
});

describe("history state", () => {
  it("round-trips a screen", () => {
    const s = { tab: "notes", note: "klasör/not.md" } as const;
    expect(fromState(toState(s))).toEqual(s);
    expect(fromState(toState({ tab: "today", note: null }))).toEqual({ tab: "today", note: null });
  });

  it("ignores a state it did not write", () => {
    expect(fromState(null)).toBeNull();
    expect(fromState({})).toBeNull();
    expect(fromState({ plaTab: "graph", plaNote: null })).toBeNull();
    expect(fromState({ plaTab: "notes", plaNote: 3 })).toBeNull();
  });
});
