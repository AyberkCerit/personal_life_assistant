import { describe, expect, it } from "vitest";
import { assistantOn, backStep, editorPath, keepsBackEntry, leaveNote, openWindows, tabsFor, topWindow, type ShellWindow } from "./mobileShell";

describe("tabsFor", () => {
  it("shows four tabs while the assistant is off", () => {
    expect(tabsFor(false)).toEqual(["today", "notes", "tasks", "metrics"]);
  });

  it("puts the assistant last as a fifth tab once it is on (MOB-UI-001)", () => {
    expect(tabsFor(true)).toEqual(["today", "notes", "tasks", "metrics", "assistant"]);
  });
});

describe("assistantOn", () => {
  it("turns the assistant on for a class A phone with a model", () => {
    expect(assistantOn("a", true)).toBe(true);
  });

  it("keeps it off until the model is installed", () => {
    expect(assistantOn("a", false)).toBe(false);
  });

  it("never shows the assistant on a class B or C phone (MOB-MDL-009)", () => {
    expect(assistantOn("b", true)).toBe(false);
    expect(assistantOn("c", true)).toBe(false);
  });

  it("keeps it off while the switch is off, whatever the phone", () => {
    expect(assistantOn("a", true, false)).toBe(false);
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

describe("back with a window open (user test Y5, MOB-UI-006)", () => {
  const today = { tab: "today", note: null } as const;
  const ALL = ["restore", "settings", "metric", "quickOpen", "tree", "menu", "block", "links", "search"] as const;
  const flags = (...windows: ShellWindow[]) => Object.fromEntries(ALL.map((w) => [w, windows.includes(w)])) as Record<ShellWindow, boolean>;
  const open = (...windows: ShellWindow[]) => topWindow(flags(...windows));

  it("closes the window instead of leaving PLA from Today's root", () => {
    for (const w of ALL.filter((w) => w !== "restore")) {
      expect(open(w)).toBe(w);
      expect(backStep(open(w), today)).toBe("close");
    }
  });

  it("closes the window before it moves in the tab's history", () => {
    expect(backStep(open("tree"), { tab: "notes", note: null })).toBe("close");
    expect(backStep(open("links"), { tab: "tasks", note: "a.md" })).toBe("close");
    expect(backStep(open(), { tab: "tasks", note: "a.md" })).toBe("navigate");
  });

  it("closes the topmost window first", () => {
    expect(open("links", "settings")).toBe("settings");
    expect(open("menu", "tree")).toBe("tree");
    expect(open("links", "block")).toBe("block");
  });

  // review of Y5: the tree went with its menu open, its flag stayed, and back closed nothing for good
  it("forgets the menu and the dialog of a tree that left the screen", () => {
    const stuck = flags("menu", "tree");
    expect(topWindow(openWindows(stuck, { notes: true, note: false }))).toBe("tree");
    expect(topWindow(openWindows(stuck, { notes: false, note: false }))).toBeNull(); // another tab
    expect(topWindow(openWindows(stuck, { notes: false, note: true }))).toBeNull(); // a note opened from it
    expect(topWindow(openWindows(flags("menu", "search"), { notes: true, note: false }))).toBe("search"); // the search in its place
  });

  it("forgets what else was open on a part that left the screen, and keeps the shell's own windows", () => {
    expect(topWindow(openWindows(flags("search"), { notes: false, note: true }))).toBeNull();
    expect(topWindow(openWindows(flags("block", "links"), { notes: true, note: false }))).toBeNull();
    expect(topWindow(openWindows(flags("block", "links"), { notes: false, note: true }))).toBe("block");
    for (const w of ["restore", "settings", "metric", "quickOpen"] as const) {
      expect(topWindow(openWindows(flags(w), { notes: false, note: false }))).toBe(w);
    }
  });

  it("moves no tab history while something else covers the tabs", () => {
    expect(backStep(null, null)).toBe("leave"); // the storage screen, the welcome page
    expect(backStep("settings", null)).toBe("close");
  });

  it("goes one step back in the wizard, and leaves where it has none", () => {
    const tasks = { tab: "tasks", note: "a.md" } as const;
    expect(backStep(null, tasks, "vault")).toBe("wizard");
    expect(backStep("settings", tasks, "storage")).toBe("wizard"); // hidden under it
    expect(backStep(null, tasks, "language")).toBe("leave");
    expect(backStep(null, today, "done")).toBe("leave");
  });

  it("keeps the restore question, which must be answered, and stays in PLA", () => {
    expect(open("settings", "restore")).toBe("restore");
    expect(backStep("restore", today)).toBe("stay");
  });

  it("leaves PLA only from Today's root with nothing open", () => {
    expect(open()).toBeNull();
    expect(backStep(null, today)).toBe("leave");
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
