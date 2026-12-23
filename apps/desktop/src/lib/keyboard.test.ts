import { describe, expect, it } from "vitest";
import { KeyboardWatch, keyboardOpen, shortOfRoom } from "./keyboard";

describe("keyboardOpen", () => {
  it("keyboard_is_open_when_the_viewport_shrinks_by_150px", () => {
    expect(keyboardOpen(800, 650)).toBe(true);
    expect(keyboardOpen(800, 651)).toBe(false);
    expect(keyboardOpen(800, 800)).toBe(false);
  });
});

describe("KeyboardWatch", () => {
  it("compares with the tallest height at the same width and starts over when the phone turns", () => {
    const w = new KeyboardWatch();
    expect(w.update(384, 800)).toBe(false);
    expect(w.update(384, 480)).toBe(true);
    expect(w.update(384, 800)).toBe(false);
    expect(w.update(800, 384)).toBe(false); // landscape: a new baseline
    expect(w.update(800, 200)).toBe(true);
  });

  // user test O1: the visible heights a Galaxy S25 FE has upright and on its side (384 × 832 dp)
  it("still sees the keyboard after the phone is turned while typing", () => {
    const w = new KeyboardWatch();
    w.update(384, 832);
    expect(w.update(384, 490)).toBe(true);
    expect(w.update(832, 160)).toBe(true); // on its side: 384 would be the full height
    expect(w.update(384, 490)).toBe(true); // and back
    expect(w.update(384, 832)).toBe(false);
  });

  it("takes a turn that closed the keyboard as closed", () => {
    const w = new KeyboardWatch();
    w.update(384, 832);
    w.update(384, 490);
    expect(w.update(832, 384)).toBe(false);
    expect(w.update(832, 160)).toBe(true);
  });
});

describe("shortOfRoom", () => {
  it("clears the screen for the text when the keyboard leaves under 300 px (user test O1)", () => {
    expect(shortOfRoom(true, 160)).toBe(true); // on its side
    expect(shortOfRoom(true, 490)).toBe(false); // upright: the title and the banners fit
  });

  it("never hides the way around a small window without a keyboard", () => {
    expect(shortOfRoom(false, 280)).toBe(false);
  });
});
