import { describe, expect, it } from "vitest";
import { KeyboardWatch, keyboardOpen } from "./keyboard";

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
});
