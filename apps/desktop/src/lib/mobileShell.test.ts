import { describe, expect, it } from "vitest";
import { editorPath, keepsBackEntry, leaveNote, tabsFor } from "./mobileShell";

describe("tabsFor", () => {
  it("shows four tabs while the assistant is off (M2)", () => {
    expect(tabsFor(false)).toEqual(["today", "notes", "tasks", "metrics"]);
  });
});

describe("editorPath", () => {
  it("opens today's note on the Today tab's root", () => {
    expect(editorPath({ tab: "today", note: null }, "daily/2026-12-09.md")).toBe("daily/2026-12-09.md");
  });

  it("waits while today's note is not known yet", () => {
    expect(editorPath({ tab: "today", note: null }, null)).toBeNull();
  });

  it("opens the note pushed on any tab", () => {
    expect(editorPath({ tab: "tasks", note: "a.md" }, "daily/x.md")).toBe("a.md");
  });

  it("shows no editor on the other tabs' roots", () => {
    expect(editorPath({ tab: "notes", note: null }, "daily/x.md")).toBeNull();
    expect(editorPath({ tab: "metrics", note: null }, "daily/x.md")).toBeNull();
  });
});

describe("keepsBackEntry", () => {
  it("lets the system leave the app only from today's root", () => {
    expect(keepsBackEntry({ tab: "today", note: null })).toBe(false);
    expect(keepsBackEntry({ tab: "today", note: "a.md" })).toBe(true);
    expect(keepsBackEntry({ tab: "notes", note: null })).toBe(true);
  });
});

describe("leaveNote", () => {
  it("lets the move go on once the note is saved", async () => {
    let closed = 0;
    expect(await leaveNote(async () => void closed++)).toBe(true);
    expect(closed).toBe(1);
  });

  it("stops the move and reports why when the note cannot be saved", async () => {
    const seen: unknown[] = [];
    const ok = await leaveNote(
      async () => {
        throw new Error("disk_full");
      },
      (e) => seen.push(e),
    );
    expect(ok).toBe(false);
    expect(String(seen[0])).toContain("disk_full");
  });

  it("goes on when no note is open", async () => {
    expect(await leaveNote(undefined)).toBe(true);
  });
});
