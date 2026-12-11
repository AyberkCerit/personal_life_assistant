import { describe, expect, it } from "vitest";
import { TabHistory, fromState, sourceTarget, toState } from "./mobileNav";

const root = (tab: string) => ({ tab, note: null, reveal: null });
const at = (tab: string, note: string, reveal: string | null = null) => ({ tab, note, reveal });

describe("TabHistory", () => {
  it("starts on today's root", () => {
    expect(new TabHistory().current()).toEqual(root("today"));
  });

  it("back inside a tab returns to the previous note", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    expect(h.back()).toEqual(at("notes", "a.md"));
    expect(h.back()).toEqual(root("notes"));
  });

  it("keeps each tab's own history", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    h.select("tasks");
    expect(h.current()).toEqual(root("tasks"));
    expect(h.select("notes")).toEqual(at("notes", "b.md"));
  });

  it("returns to the tab's root when the active tab is chosen again", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("b.md");
    expect(h.select("notes")).toEqual(root("notes"));
    expect(h.back()).toEqual(root("today"));
  });

  it("goes to today from another tab's root", () => {
    const h = new TabHistory();
    h.select("metrics");
    expect(h.back()).toEqual(root("today"));
  });

  it("exits from today's root", () => {
    expect(new TabHistory().back()).toBe("exit");
  });

  it("does not stack the same note twice", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("a.md");
    h.push("a.md");
    expect(h.back()).toEqual(root("notes"));
  });

  it("keeps the block to show with the note, and shows it again on the way back", () => {
    const h = new TabHistory();
    h.select("notes");
    expect(h.push("a.md", "- [ ] buy milk")).toEqual(at("notes", "a.md", "- [ ] buy milk"));
    h.push("b.md");
    expect(h.back()).toEqual(at("notes", "a.md", "- [ ] buy milk"));
  });

  it("rolls back a move the open note could not leave", () => {
    const h = new TabHistory();
    h.select("tasks");
    const before = h.snapshot();
    h.openSource("a.md", "block");
    h.rollback(before);
    expect(h.current()).toEqual(root("tasks"));
    // the jump left nothing behind in the Notes tab
    expect(h.select("notes")).toEqual(root("notes"));
  });
});

describe("source links (MOB-UI-005)", () => {
  const task = { note_path: "daily/2026-12-10.md", block_text: "- [ ] call the dentist", source_missing: false };

  it("source_link_opens_the_note_at_its_block_in_notes", () => {
    const target = sourceTarget(task);
    expect(target).toEqual({ tab: "notes", note: "daily/2026-12-10.md", reveal: "- [ ] call the dentist" });
    const h = new TabHistory();
    h.select("tasks");
    expect(h.openSource(target!.note, target!.reveal)).toEqual(at("notes", "daily/2026-12-10.md", "- [ ] call the dentist"));
  });

  it("missing_source_has_no_link", () => {
    expect(sourceTarget({ ...task, source_missing: true })).toBeNull();
    expect(sourceTarget({ ...task, note_path: null })).toBeNull();
  });

  it("back_from_a_source_note_returns_to_tasks", () => {
    const h = new TabHistory();
    h.select("tasks");
    h.openSource("a.md", "block");
    expect(h.back()).toEqual(root("tasks"));
    // the Notes tab is where it was before the jump
    expect(h.select("notes")).toEqual(root("notes"));
  });

  it("returns to today's tasks from a source opened on Today", () => {
    const h = new TabHistory();
    h.openSource("a.md", "block");
    expect(h.back()).toEqual(root("today"));
  });

  it("keeps the Notes tab's own notes under a source note", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("x.md");
    h.select("tasks");
    h.openSource("a.md", "block");
    expect(h.back()).toEqual(root("tasks"));
    expect(h.select("notes")).toEqual(at("notes", "x.md"));
  });

  it("stays in Notes when the source is opened from Notes", () => {
    const h = new TabHistory();
    h.select("notes");
    h.push("x.md");
    h.openSource("a.md", "block");
    expect(h.back()).toEqual(at("notes", "x.md"));
  });

  it("forgets the way back once the user picks another tab", () => {
    const h = new TabHistory();
    h.select("tasks");
    h.openSource("a.md", "block");
    h.select("metrics");
    expect(h.select("notes")).toEqual(at("notes", "a.md", "block"));
    expect(h.back()).toEqual(root("notes"));
  });
});

describe("history state", () => {
  it("round-trips a screen", () => {
    const s = at("notes", "klasör/not.md");
    expect(fromState(toState(s as never))).toEqual(s);
    expect(fromState(toState(root("today") as never))).toEqual(root("today"));
  });

  it("state_round_trips_with_reveal", () => {
    const s = at("notes", "a.md", "- [ ] ödev\n  ayrıntı");
    expect(fromState(toState(s as never))).toEqual(s);
  });

  it("ignores a state it did not write", () => {
    expect(fromState(null)).toBeNull();
    expect(fromState({})).toBeNull();
    expect(fromState({ plaTab: "graph", plaNote: null })).toBeNull();
    expect(fromState({ plaTab: "notes", plaNote: 3 })).toBeNull();
    expect(fromState({ plaTab: "notes", plaNote: "a.md", plaReveal: 3 })).toBeNull();
  });

  it("reads a state written before reveal was kept", () => {
    expect(fromState({ plaTab: "notes", plaNote: "a.md" })).toEqual(at("notes", "a.md"));
  });
});
