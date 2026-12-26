import { describe, expect, it, vi } from "vitest";
import { KeyboardWatch, keyboardOpen, pageFocused, raiseKeyboard, shortOfRoom, tookRoom } from "./keyboard";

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

describe("tookRoom", () => {
  const upright = { page: 832, editor: 400 };
  it("says when the keyboard or the strip took room from the text (user test O11)", () => {
    expect(tookRoom(upright, { page: 473, editor: 90 })).toBe(true);
    expect(tookRoom({ page: 473, editor: 139 }, { page: 473, editor: 91 })).toBe(true); // the strip
    expect(tookRoom({ page: 384, editor: 41 }, { page: 160, editor: 81 })).toBe(true); // on its side, the bars made way
  });

  it("lets the text rest when room comes back or nothing changed", () => {
    expect(tookRoom({ page: 473, editor: 90 }, upright)).toBe(false);
    expect(tookRoom(upright, upright)).toBe(false);
  });
});

describe("pageFocused", () => {
  const settled = async (p: Promise<void>) => {
    let done = false;
    void p.then(() => (done = true));
    await Promise.resolve();
    await Promise.resolve();
    return done;
  };

  it("does not wait on a page that has the focus", async () => {
    expect(await settled(pageFocused({ hasFocus: () => true }, new EventTarget()))).toBe(true);
  });

  it("waits for the focus of a page that just came to the front", async () => {
    const win = new EventTarget();
    const waiting = pageFocused({ hasFocus: () => false }, win);
    expect(await settled(waiting)).toBe(false);
    win.dispatchEvent(new Event("focus"));
    expect(await settled(waiting)).toBe(true);
  });

  it("gives up after a while, so the note still opens", async () => {
    vi.useFakeTimers();
    try {
      const waiting = pageFocused({ hasFocus: () => false }, new EventTarget(), 500);
      vi.advanceTimersByTime(499);
      expect(await settled(waiting)).toBe(false);
      vi.advanceTimersByTime(1);
      expect(await settled(waiting)).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("raiseKeyboard", () => {
  const front = { hasFocus: () => true };

  it("asks again when Android dropped the first request, and stops once the keyboard is up", async () => {
    let asked = 0;
    await raiseKeyboard(async () => void asked++, () => asked === 2, front, 5, 1);
    expect(asked).toBe(2);
  });

  it("leaves an open keyboard alone", async () => {
    let asked = 0;
    await raiseKeyboard(async () => void asked++, () => true, front, 5, 1);
    expect(asked).toBe(0);
  });

  it("gives up after a few tries, also when the request fails", async () => {
    let asked = 0;
    await raiseKeyboard(async () => { asked++; throw new Error("no window"); }, () => false, front, 3, 1);
    expect(asked).toBe(3);
  });

  it("does not ask over another app", async () => {
    let asked = 0;
    await raiseKeyboard(async () => void asked++, () => false, { hasFocus: () => false }, 5, 1);
    expect(asked).toBe(1);
  });
});
