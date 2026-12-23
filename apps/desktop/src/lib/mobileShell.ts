// The phone shell's decisions, kept out of the component so they can be tested (mobile spec § 11).
import type { DeviceClass } from "./api";
import { MOBILE_TABS, type MobileTab, type Screen } from "./mobileNav";
import { wizardBack, type MobileStep } from "./storageChoice";

/**
 * Task 3.12: the assistant is on for phones. Owner decision 2026-12-13, after the phone's first
 * token came to ~21 s without tools and ~22 s with them (targets 45 / 70 s, RESULTS.md).
 */
export const ASSISTANT_ON_PHONE = true;

/**
 * Whether the phone shows the assistant: a class A phone with the model installed. A class B phone
 * keeps it off even with "try anyway" (MOB-MDL-009); class C has no model at all.
 */
export function assistantOn(cls: DeviceClass, modelInstalled: boolean, on = ASSISTANT_ON_PHONE): boolean {
  return on && cls === "a" && modelInstalled;
}

/** The bottom tabs; the assistant tab joins them, last, when the assistant is on (MOB-UI-001). */
export function tabsFor(assistantEnabled: boolean): MobileTab[] {
  return assistantEnabled ? [...MOBILE_TABS, "assistant"] : [...MOBILE_TABS];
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
 * What back can close: a window, the tree's dialog or menu, the editor's line type menu (`block`),
 * the open note's backlinks, the Notes tab's search.
 */
export type ShellWindow = "restore" | "settings" | "metric" | "quickOpen" | "tree" | "menu" | "block" | "links" | "search";

/** Topmost first, as they are drawn. */
const WINDOWS: readonly ShellWindow[] = ["restore", "settings", "metric", "quickOpen", "tree", "menu", "block", "links", "search"];

/**
 * What is really open among the flags. The tree, the search and the editor report their own, and a
 * part that leaves the screen with something open cannot take its flag back: its effects end with
 * it. So those count only while their part is on the screen: `notes` the Notes tab's root (the tree,
 * or the search in its place), `note` an open note. The shell's own windows show over anything.
 */
export function openWindows(flags: Record<ShellWindow, boolean>, shown: { notes: boolean; note: boolean }): Record<ShellWindow, boolean> {
  const search = flags.search && shown.notes;
  const tree = shown.notes && !search;
  return {
    ...flags,
    tree: flags.tree && tree,
    menu: flags.menu && tree,
    block: flags.block && shown.note,
    links: flags.links && shown.note,
    search,
  };
}

export function topWindow(open: Record<ShellWindow, boolean>): ShellWindow | null {
  return WINDOWS.find((w) => open[w]) ?? null;
}

/**
 * What back does now (MOB-UI-006): it closes the topmost window as Esc does on the desktop, then
 * moves in the tab history, and only then leaves PLA. The restore question must be answered: it
 * takes the back and stays, as it does with Esc. `screen` is null while something else is shown in
 * the tabs' place (the storage screen, the welcome page): their history does not move unseen. The
 * `wizard`, by its step, covers everything and goes its own step back where it has one.
 */
export function backStep(
  top: ShellWindow | null,
  screen: Pick<Screen, "tab" | "note"> | null,
  wizard: MobileStep | null = null,
): "wizard" | "close" | "stay" | "navigate" | "leave" {
  if (wizard) return wizardBack(wizard) ? "wizard" : "leave";
  if (top) return top === "restore" ? "stay" : "close";
  return screen && keepsBackEntry(screen) ? "navigate" : "leave";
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
