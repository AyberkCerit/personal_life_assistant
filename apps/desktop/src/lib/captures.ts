// What the phone was opened with (MOB-CAP-001…003), as the Kotlin plugin keeps it until the page
// asks: text shared from another app, the launcher shortcuts and the Today widget's buttons. Kept
// out of MobileApp to be tested.

export interface Capture {
  kind: string;
  text?: string | null;
  source?: string | null;
}

export type CaptureStep = { do: "share"; text: string; source: string | null } | { do: "today" } | { do: "new" };

/**
 * The steps for what arrived, in order: every non-empty share is saved; of the screens to show,
 * only the last one counts (a share ends on Today, where its line is).
 */
export function captureSteps(captures: Capture[]): { shares: CaptureStep[]; show: "today" | "new" | "capture" | null } {
  const shares: CaptureStep[] = [];
  let show: "today" | "new" | "capture" | null = null;
  for (const c of captures) {
    if (c.kind === "share" && c.text && c.text.trim() !== "") {
      shares.push({ do: "share", text: c.text, source: c.source?.trim() || null });
      show = "today";
    } else if (c.kind === "today" || c.kind === "new" || c.kind === "capture") {
      show = c.kind;
    }
  }
  return { shares, show };
}

/** The title of a note made from the "New note" shortcut: `Yeni not 2026-12-10 14.32`. */
export function newNoteTitle(prefix: string, at: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${prefix} ${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())} ${two(at.getHours())}.${two(at.getMinutes())}`;
}
