// Settings screen rules that need no backend (FR-SET-011).
import { t, tf, type Key, errorText, failure, splitError, type Failure } from "./i18n";
import type { System } from "./platform";
import { setupError } from "./wizard";

export const SECTIONS = ["general", "vault", "ai", "scheduler", "notifications", "privacy", "about"] as const;
export type Section = (typeof SECTIONS)[number];

/** The next element for Tab (or Shift+Tab) inside the settings window, wrapping at the ends. */
export function trapIndex(current: number, count: number, shift: boolean): number {
  if (current < 0) return shift ? count - 1 : 0;
  return (current + (shift ? count - 1 : 1)) % count;
}

const OWN_CODES = ["not_removed", "not_found", "model_busy", "invalid_setting", "no_vault", "download_running", "semantic_off", "missing", "vault_lost"];

/** Settings > AI shows the search model's card where semantic search runs; a phone without its
 *  language model has no use for it yet (Task 3.2). */
export function memoryCardShown(status: { available: boolean } | null, phone: boolean, modelInstalled: boolean): boolean {
  return status !== null && status.available && !(phone && !modelInstalled);
}

/** Reads the commands' `<code>|<path>|<reason>` errors; folder errors share the wizard's texts. */
export function settingsError(err: string): { key: Key; path: string; reason: string; reasonKey?: Key } {
  const { code, detail: path, reason } = splitError(err);
  // `missing` names a folder of its own; with none it is the general "not found" (M6 final review)
  if (code === "missing" && !path) return { key: "settings.error.other", path: "", reason: err };
  // the previous vault's own failure is a code too: said, not shown raw (M6 final review)
  if (code === "vault_lost") return { key: "settings.error.vault_lost", path, reason: errorText(reason).text };
  if (OWN_CODES.includes(code)) {
    const parsed = setupError(`not_writable|${path}|${reason}`);
    return { ...parsed, key: `settings.error.${code}` as Key };
  }
  const folder = setupError(err);
  return folder.key === "wizard.error.other" ? { key: "settings.error.other", path: "", reason: err } : folder;
}

export interface JobStatus { last_success_at: string | null; last_attempt_at: string | null; last_error: string | null }

/** The Scheduler section's line about the daily backup. */
export function backupLine(job: JobStatus): { key: Key; at?: string; error?: string } {
  // the job keeps a code (M6 translations); an older English reason reads as unexpected
  if (job.last_error && job.last_attempt_at) return { key: "settings.backup.failed", at: job.last_attempt_at, error: errorText(job.last_error).text };
  if (job.last_success_at) return { key: "settings.backup.last", at: job.last_success_at };
  return { key: "settings.backup.never" };
}

/** FR-SCH-011: when the weekly report was last written, or why it failed. */
export function reportLine(job: JobStatus): { key: Key; at?: string; error?: string } {
  if (job.last_error && job.last_attempt_at) return { key: "settings.report.failed", at: job.last_attempt_at, error: errorText(job.last_error).text };
  if (job.last_success_at) return { key: "settings.report.last", at: job.last_success_at };
  return { key: "settings.report.never" };
}

/** The weekly report's days, Monday first (0 = Monday, as the settings file keeps them). */
export const WEEKDAYS: Key[] = ["day.mon", "day.tue", "day.wed", "day.thu", "day.fri", "day.sat", "day.sun"];

/** What Settings > Notifications says and offers: `on` as the system reports it (`null`: not known
 *  yet), `refused` after the phone was asked and stayed off (user test B-01, Y6). */
export function notifySection(system: System, on: boolean | null, refused: boolean): { state: Key | null; ask: boolean; test: boolean; notes: Key[] } {
  const phone = system === "phone";
  return {
    state: on === null ? null : on ? "settings.notify.on" : "settings.notify.off",
    ask: phone && on === false,
    // the phone's reminders are shown by its alarms; there is no call that shows one on demand
    test: !phone,
    notes: phone ? [...(on === false && refused ? (["settings.notify.refused"] as const) : []), "settings.notify.noTest"] : [],
  };
}

/** Runs a settings action; resolves to its error as the user reads it, or `null` when it worked. */
export async function attempt(action: () => Promise<void>): Promise<string | Failure | null> {
  try {
    await action();
    return null;
  } catch (e) {
    return describeError(e);
  }
}

/** A `YYYY-MM-DD` day written out ("19 Ekim 2026"), for the backups the restore offers. */
export function longDay(iso: string, language: string): string {
  const [y, m, d] = iso.split("-").map(Number);
  return new Intl.DateTimeFormat(language, { day: "numeric", month: "long", year: "numeric" }).format(new Date(y, m - 1, d));
}

/** An error from a settings command as text for the user, naming the folder and the reason. */
export function describeError(e: unknown): string | Failure {
  const { key, path, reason, reasonKey } = settingsError(String(e));
  if (key === "settings.error.other") return failure(e); // M6 translations: no English reason inline
  return tf(key, { path, reason: reasonKey ? t(reasonKey) : reason });
}

/**
 * What the vault offers when it opens (FR-BKP-004/008, FR-LOG-007). `other_device`: the backup is from a device that may
 * still be in use on this vault (MOB-SYN-007); its name can be empty, `last_seen` is a day (`YYYY-MM-DD`).
 */
export interface RestoreOffer { backup: string | null; damaged: boolean; other_device: { name: string; last_seen: string } | null }

/** The day a backup was taken, from its name `pla-<device>-<YYYY-MM-DD>.db` (`pla-<YYYY-MM-DD>.db` before 0.2). */
export function backupDay(name: string): string | null {
  const m = /^pla-(?:[0-9a-f]{8}-)?(\d{4}-\d{2}-\d{2})\.db$/.exec(name);
  return m ? m[1] : null;
}

/** The restore dialog's message: no data here, or data damaged by an unclean stop; and the warning about another device. */
export function offerText(offer: RestoreOffer): { key: Key; day: string; canRestore: boolean; warning: { key: Key; name: string; day: string } | null } {
  const day = offer.backup ? (backupDay(offer.backup) ?? "") : "";
  const other = offer.other_device;
  const warning = other && { key: (other.name ? "restore.otherDevice" : "restore.otherDevice.unknown") as Key, name: other.name, day: other.last_seen };
  if (!offer.damaged) return { key: "restore.missing", day, canRestore: true, warning };
  return offer.backup ? { key: "restore.damaged", day, canRestore: true, warning } : { key: "restore.damagedNone", day: "", canRestore: false, warning: null };
}
