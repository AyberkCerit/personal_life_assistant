import { describe, expect, it } from "vitest";
import { captureSteps, newNoteTitle } from "./captures";

describe("captureSteps", () => {
  it("saves every share in order and ends on Today", () => {
    const steps = captureSteps([
      { kind: "share", text: "ilk", source: "Chrome" },
      { kind: "share", text: "ığşçöü İ", source: " " },
    ]);
    expect(steps.shares).toEqual([
      { do: "share", text: "ilk", source: "Chrome" },
      { do: "share", text: "ığşçöü İ", source: null },
    ]);
    expect(steps.show).toBe("today");
  });

  it("skips an empty share and an unknown kind", () => {
    expect(captureSteps([{ kind: "share", text: "  " }, { kind: "open" }])).toEqual({ shares: [], show: null });
  });

  it("follows the last shortcut", () => {
    expect(captureSteps([{ kind: "today" }, { kind: "new" }]).show).toBe("new");
    expect(captureSteps([{ kind: "new" }, { kind: "share", text: "x" }]).show).toBe("today");
  });

  it("opens the quick capture from the widget's plus (MOB-CAP-002)", () => {
    expect(captureSteps([{ kind: "capture" }]).show).toBe("capture");
    expect(captureSteps([{ kind: "share", text: "x" }, { kind: "capture" }]).show).toBe("capture");
  });
});

describe("newNoteTitle", () => {
  it("names the note by the minute it was made, with no colon in the file name", () => {
    expect(newNoteTitle("Yeni not", new Date(2026, 11, 10, 9, 5))).toBe("Yeni not 2026-12-10 09.05");
  });
});
