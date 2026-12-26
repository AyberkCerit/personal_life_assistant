// Is the on-screen keyboard open? (MOB-UI-003, mobile plan Task 2.6). The Android activity pads
// the web view by the keyboard (MainActivity.kt), so the page itself shrinks: the keyboard shows as
// the visible height falling well below the tallest height seen at the same width.

/** A drop of 150 px or more is a keyboard; less is the address of a toolbar or a rounding. */
export function keyboardOpen(fullHeight: number, viewportHeight: number): boolean {
  return fullHeight - viewportHeight >= 150;
}

/**
 * Whether the open keyboard leaves too little for more than the text: a phone on its side keeps
 * about 160 px of its 384. Only with the keyboard open; a small window without one needs its bars.
 */
export function shortOfRoom(keyboard: boolean, viewportHeight: number): boolean {
  return keyboard && viewportHeight < 300;
}

/** The heights of the page and of the note's text in it. */
export interface Room { page: number; editor: number }

/** Whether the keyboard, or what came with it, took room since `before`: the cursor may be under it now. */
export function tookRoom(before: Room, now: Room): boolean {
  return now.page < before.page || now.editor < before.editor;
}

/**
 * Remembers the tallest height per width, so turning the phone starts over. Turned with the
 * keyboard open, the new full height has not been seen yet: it is the width the phone had before.
 */
export class KeyboardWatch {
  private width = -1;
  private full = 0;
  private open = false;

  update(width: number, height: number): boolean {
    if (width !== this.width) {
      this.full = this.open ? this.width : height;
      this.width = width;
    }
    this.full = Math.max(this.full, height);
    this.open = keyboardOpen(this.full, height);
    return this.open;
  }
}

/**
 * Resolves once the page has the focus. Android brings the keyboard up only for a page that has it,
 * and a page that just came to the front (the widget's plus) is visible a moment earlier: a text
 * focused in between gets its cursor but no keyboard. Not waited for longer than `within` ms.
 */
export function pageFocused(page: Pick<Document, "hasFocus"> = document, win: EventTarget = window, within = 2_000): Promise<void> {
  if (page.hasFocus()) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      win.removeEventListener("focus", done);
      resolve();
    };
    const timer = setTimeout(done, within);
    win.addEventListener("focus", done);
  });
}

/**
 * Asks for the keyboard until it is `up`. A page nobody has touched yet does not bring it by itself,
 * and Android drops a request made while it is still bringing PLA to the front. Stops once the page
 * is left, and after `tries`: with a keyboard of its own the phone shows none.
 */
export async function raiseKeyboard(show: () => Promise<void>, up: () => boolean, page: Pick<Document, "hasFocus"> = document, tries = 5, pause = 400): Promise<void> {
  for (let i = 0; i < tries && !up(); i++) {
    if (i > 0 && !page.hasFocus()) return;
    await show().catch(() => {});
    await new Promise((resolve) => setTimeout(resolve, pause));
  }
}
