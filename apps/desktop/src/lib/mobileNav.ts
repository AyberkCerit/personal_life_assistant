/**
 * The phone shell's navigation (spec §11.2, MOB-UI-006): bottom tabs, each with its own history of
 * opened notes. Back walks the current tab's history, then returns to Today, then leaves the app.
 */
export type MobileTab = "today" | "notes" | "tasks" | "metrics";
export const MOBILE_TABS: readonly MobileTab[] = ["today", "notes", "tasks", "metrics"];

/** What is on screen: a tab's root (`note: null`) or a note opened inside it. */
export type Screen = { tab: MobileTab; note: string | null };

export class TabHistory {
  private tab: MobileTab = "today";
  private stacks = new Map<MobileTab, string[]>();

  private stack(tab = this.tab): string[] {
    let s = this.stacks.get(tab);
    if (!s) this.stacks.set(tab, (s = []));
    return s;
  }

  current(): Screen {
    const s = this.stack();
    return { tab: this.tab, note: s.at(-1) ?? null };
  }

  /** Shows a tab where it was left; choosing the tab already shown goes back to its root. */
  select(tab: MobileTab): Screen {
    if (tab === this.tab) this.stack().length = 0;
    this.tab = tab;
    return this.current();
  }

  /** Opens a note in the current tab. */
  push(note: string): Screen {
    const s = this.stack();
    if (s.at(-1) !== note) s.push(note);
    return this.current();
  }

  back(): Screen | "exit" {
    const s = this.stack();
    if (s.length > 0) {
      s.pop();
      return this.current();
    }
    if (this.tab !== "today") {
      this.tab = "today";
      return this.current();
    }
    return "exit";
  }

  /** Follows the browser to an older screen (a back the history did not make itself). */
  restore(screen: Screen): Screen {
    this.tab = screen.tab;
    const s = this.stack();
    if (screen.note === null) s.length = 0;
    else {
      const at = s.lastIndexOf(screen.note);
      if (at >= 0) s.length = at + 1;
      else s.push(screen.note);
    }
    return this.current();
  }
}

type State = { plaTab: MobileTab; plaNote: string | null };

/** The `history.state` a screen is stored under, so the system back gesture can return to it. */
export function toState(screen: Screen): State {
  return { plaTab: screen.tab, plaNote: screen.note };
}

export function fromState(state: unknown): Screen | null {
  if (typeof state !== "object" || state === null) return null;
  const { plaTab, plaNote } = state as Partial<State>;
  if (!MOBILE_TABS.includes(plaTab as MobileTab)) return null;
  if (plaNote !== null && typeof plaNote !== "string") return null;
  return { tab: plaTab as MobileTab, note: plaNote };
}
