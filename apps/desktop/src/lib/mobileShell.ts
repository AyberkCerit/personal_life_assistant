// The phone shell's decisions, kept out of the component so they can be tested (mobile spec § 11).
import { MOBILE_TABS, type MobileTab, type Screen } from "./mobileNav";

/** The bottom tabs; the assistant tab joins them when the assistant is on (M3, MOB-UI-001). */
export function tabsFor(assistantEnabled: boolean): MobileTab[] {
  void assistantEnabled; // M2 ships without the assistant
  return [...MOBILE_TABS];
}

/** The note the editor shows: a note opened in the tab, or on Today's root today's daily note. */
export function editorPath(screen: Pick<Screen, "tab" | "note">, today: string | null): string | null {
  if (screen.note !== null) return screen.note;
  return screen.tab === "today" ? today : null;
}

/**
 * Whether the web view keeps a history entry to go back to. Android's back gesture goes back in
 * the web view while it can, and leaves the app when it cannot: so the entry exists everywhere
 * except on Today's root, where back leaves PLA (MOB-UI-006).
 */
export function keepsBackEntry(screen: Pick<Screen, "tab" | "note">): boolean {
  return !(screen.tab === "today" && screen.note === null);
}

/**
 * Saves the open note before the screen changes. A note that cannot be saved stays on screen and
 * the reason is reported: text is never dropped (as on desktop, FR-EDT-004).
 */
export async function leaveNote(close: (() => Promise<void>) | undefined, onError: (e: unknown) => void = () => {}): Promise<boolean> {
  if (!close) return true;
  try {
    await close();
    return true;
  } catch (e) {
    onError(e);
    return false;
  }
}
