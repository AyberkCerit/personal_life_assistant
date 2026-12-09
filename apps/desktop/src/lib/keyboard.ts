// Is the on-screen keyboard open? (MOB-UI-003, mobile plan Task 2.6). The Android activity pads
// the web view by the keyboard (MainActivity.kt), so the page itself shrinks: the keyboard shows as
// the visible height falling well below the tallest height seen at the same width.

/** A drop of 150 px or more is a keyboard; less is the address of a toolbar or a rounding. */
export function keyboardOpen(fullHeight: number, viewportHeight: number): boolean {
  return fullHeight - viewportHeight >= 150;
}

/** Remembers the tallest height per width, so turning the phone starts over. */
export class KeyboardWatch {
  private width = -1;
  private full = 0;

  update(width: number, height: number): boolean {
    if (width !== this.width) {
      this.width = width;
      this.full = height;
    }
    this.full = Math.max(this.full, height);
    return keyboardOpen(this.full, height);
  }
}
