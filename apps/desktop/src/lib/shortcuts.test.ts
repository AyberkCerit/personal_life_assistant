import { describe, expect, it } from "vitest";
import { returnFocus, shortcutFor } from "./shortcuts";
import splitter from "./ui/Splitter.svelte?raw";
import { textsFor } from "./i18n";

const press = (key: string, more: Partial<{ ctrlKey: boolean; shiftKey: boolean; altKey: boolean }> = {}) =>
  shortcutFor({ key, ctrlKey: true, shiftKey: false, altKey: false, ...more });

describe("the window's shortcuts (SRS §4)", () => {
  it("has a new note, today's note and the task panel (user test B-18)", () => {
    expect(press("n")).toBe("newNote");
    expect(press("d")).toBe("today");
    expect(press("t")).toBe("tasks");
    expect(press("T")).toBe("tasks"); // Caps Lock
  });

  it("keeps the ones it had", () => {
    expect([press(","), press("o"), press("k")]).toEqual(["settings", "quickOpen", "assistant"]);
    expect([press("F", { shiftKey: true }), press("D", { shiftKey: true }), press("M", { shiftKey: true })]).toEqual(["search", "today", "metric"]);
  });

  it("leaves alone what is not its own: no Ctrl, AltGr, another Shift chord", () => {
    expect(press("n", { ctrlKey: false })).toBeNull();
    expect(press("t", { altKey: true })).toBeNull();
    expect(press("N", { shiftKey: true })).toBeNull();
  });

  it("names them where the app names shortcuts", () => {
    for (const lang of ["tr", "en"] as const) {
      const texts = textsFor("windows", lang);
      expect(texts["tree.newHint"]).toContain("Ctrl+N");
      expect(texts["tree.todayHint"]).toContain("Ctrl+D");
      expect(texts["tasks.open"]).toContain("Ctrl+T");
    }
  });
});

describe("where the focus goes when a window closes (user test B-18)", () => {
  const page = {} as Element;
  const el = (isConnected: boolean) => ({ isConnected }) as HTMLElement;

  it("goes back to what had it", () => {
    const opener = el(true);
    expect(returnFocus(opener, page)).toBe(opener);
  });

  it("is left to the caller when nothing had it, or it is gone", () => {
    expect(returnFocus(page as HTMLElement, page)).toBeNull();
    expect(returnFocus(null, page)).toBeNull();
    expect(returnFocus(el(false), page)).toBeNull();
  });
});

describe("the panel dividers (user test B-18)", () => {
  it("draw the app's focus ring", () => {
    expect(splitter).not.toMatch(/outline:\s*none/);
    expect(splitter).toMatch(/\.splitter:focus-visible \{[^}]*outline: 2px solid var\(--color-accent\)/);
  });
});
