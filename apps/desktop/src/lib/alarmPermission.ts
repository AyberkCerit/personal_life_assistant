// MOB-NTF-005, -006 (mobile plan Task 2.13): what the phone asks about its reminders, and when.
// Nothing is asked at first start: only once a reminder exists, and each question only once.

export interface AlarmStatus {
  /** Notifications may be posted (Android 13+ asks for it). */
  notifications: boolean;
  /** Exact alarms are allowed; without them a reminder comes within a few minutes. */
  exact: boolean;
}

export type AlarmAsk = "notifications" | "exact";

/** Which card to show now, if any. Notifications first: without them no reminder shows at all. */
export function alarmAsk(status: AlarmStatus, hasReminder: boolean, answered: readonly AlarmAsk[]): AlarmAsk | null {
  if (!hasReminder) return null;
  if (!status.notifications && !answered.includes("notifications")) return "notifications";
  if (!status.exact && !answered.includes("exact")) return "exact";
  return null;
}

/** The cards already answered, as kept in `localStorage` (one comma-separated value). */
export function readAnswered(stored: string | null): AlarmAsk[] {
  return (stored ?? "").split(",").filter((s): s is AlarmAsk => s === "notifications" || s === "exact");
}

export function withAnswered(answered: readonly AlarmAsk[], ask: AlarmAsk): string {
  return [...new Set([...answered, ask])].join(",");
}
