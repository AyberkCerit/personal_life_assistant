/**
 * The phone shell's navigation (spec §11.2, MOB-UI-006): bottom tabs, each with its own history of
 * opened notes. Back walks the current tab's history, then returns to Today, then leaves the app.
 */
export type MobileTab = "today" | "notes" | "tasks" | "metrics" | "assistant";
/** The tabs every phone has; the assistant tab joins them where the assistant is on (mobileShell.ts). */
export const MOBILE_TABS: readonly MobileTab[] = ["today", "notes", "tasks", "metrics"];
const ALL_TABS: readonly MobileTab[] = [...MOBILE_TABS, "assistant"];

/**
 * What is on screen: a tab's root (`note: null`) or a note opened inside it. `reveal` is the block
 * the note opens with selected (a source line, a backlink's line), kept so back shows it again.
 */
export type Screen = { tab: MobileTab; note: string | null; reveal: string | null };

/** A note in a tab's history. `from` is the tab a source link jumped from: back returns there. */
type Entry = { note: string; reveal: string | null; from: MobileTab | null };

/** The whole history, to put back when the open note cannot be left. */
export type Snapshot = { tab: MobileTab; stacks: [MobileTab, Entry[]][] };

export class TabHistory {
  private tab: MobileTab = "today";
  private stacks = new Map<MobileTab, Entry[]>();

  private stack(tab = this.tab): Entry[] {
    let s = this.stacks.get(tab);
    if (!s) this.stacks.set(tab, (s = []));
    return s;
  }

  current(): Screen {
    const top = this.stack().at(-1);
    return { tab: this.tab, note: top?.note ?? null, reveal: top?.reveal ?? null };
  }

  /**
   * Shows a tab where it was left; choosing the tab already shown goes back to its root. Leaving a
   * tab forgets its jumps' way back: back from there then stays in the tab, as for any note.
   */
  select(tab: MobileTab): Screen {
    if (tab === this.tab) this.stack().length = 0;
    else for (const e of this.stack()) e.from = null;
    this.tab = tab;
    return this.current();
  }

  /** Opens a note in the current tab; the same note again only changes the block it shows. */
  push(note: string, reveal: string | null = null): Screen {
    const s = this.stack();
    const top = s.at(-1);
    if (top?.note === note) top.reveal = reveal;
    else s.push({ note, reveal, from: null });
    return this.current();
  }

  /**
   * An AI item's source (MOB-UI-005): the note opens in the Notes tab with its block selected, and
   * back returns to the tab the link was in.
   */
  openSource(note: string, reveal: string | null): Screen {
    if (this.tab === "notes") return this.push(note, reveal);
    const from = this.tab;
    this.tab = "notes";
    this.stack().push({ note, reveal, from });
    return this.current();
  }

  back(): Screen | "exit" {
    const s = this.stack();
    const top = s.pop();
    if (top) {
      if (top.from) this.tab = top.from;
      return this.current();
    }
    if (this.tab !== "today") {
      this.tab = "today";
      return this.current();
    }
    return "exit";
  }

  snapshot(): Snapshot {
    return { tab: this.tab, stacks: [...this.stacks].map(([tab, s]) => [tab, s.map((e) => ({ ...e }))]) };
  }

  rollback(snapshot: Snapshot) {
    this.tab = snapshot.tab;
    this.stacks = new Map(snapshot.stacks.map(([tab, s]) => [tab, s.map((e) => ({ ...e }))]));
  }
}

/** Where an AI item's source link goes; `null` when there is no note to open (no link then). */
export function sourceTarget(item: { note_path: string | null; block_text: string | null; source_missing?: boolean }): {
  tab: "notes";
  note: string;
  reveal: string | null;
} | null {
  if (!item.note_path || item.source_missing) return null;
  return { tab: "notes", note: item.note_path, reveal: item.block_text };
}

type State = { plaTab: MobileTab; plaNote: string | null; plaReveal?: string | null };

/** The `history.state` a screen is stored under, so the system back gesture can return to it. */
export function toState(screen: Screen): State {
  return { plaTab: screen.tab, plaNote: screen.note, plaReveal: screen.reveal };
}

export function fromState(state: unknown): Screen | null {
  if (typeof state !== "object" || state === null) return null;
  const { plaTab, plaNote, plaReveal = null } = state as Partial<State>;
  if (!ALL_TABS.includes(plaTab as MobileTab)) return null;
  if (plaNote !== null && typeof plaNote !== "string") return null;
  if (plaReveal !== null && typeof plaReveal !== "string") return null;
  return { tab: plaTab as MobileTab, note: plaNote, reveal: plaReveal };
}
