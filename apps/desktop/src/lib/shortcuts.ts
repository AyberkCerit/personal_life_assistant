// The window's keyboard shortcuts (SRS §4) and where the focus goes when a window closes.

export type Shortcut = "settings" | "newNote" | "today" | "quickOpen" | "tasks" | "assistant" | "search" | "metric";

const PLAIN: Record<string, Shortcut> = { ",": "settings", n: "newNote", d: "today", o: "quickOpen", t: "tasks", k: "assistant" };
// Ctrl+Shift+D was today's note before Ctrl+D; it stays.
const SHIFTED: Record<string, Shortcut> = { f: "search", d: "today", m: "metric" };

/**
 * By the letter, not the key position: on a Turkish F keyboard M sits elsewhere. Alt is left out,
 * as AltGr arrives as Ctrl+Alt and types characters.
 */
export function shortcutFor(e: { key: string; ctrlKey: boolean; shiftKey: boolean; altKey: boolean }): Shortcut | null {
  if (!e.ctrlKey || e.altKey) return null;
  if (e.key === ",") return "settings";
  return (e.shiftKey ? SHIFTED : PLAIN)[e.key.toLocaleLowerCase("tr")] ?? null;
}

/** What had the focus, if it can take it back; `null` when it was the page or is gone. */
export function returnFocus(opener: HTMLElement | null, page: Element): HTMLElement | null {
  return opener && opener !== page && opener.isConnected ? opener : null;
}
