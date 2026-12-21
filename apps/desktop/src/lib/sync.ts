// M5 plan Task 5.10: what the settings screen says about sync (sync_cmds.rs).
import type { Key } from "./i18n";

export interface ConflictCopy { note: string; copy: string }
export interface SyncView {
  enabled: boolean;
  last_sync_ms: number | null;
  unseen_skipped_lines: number;
  waiting: number;
  writer: boolean;
  other_devices: number;
  conflicts: ConflictCopy[];
}

export interface SyncNotice { key: Key; tone: "info" | "warning"; count?: number }

/** The lines under the sync switch, most important first. */
export function syncNotices(v: SyncView): SyncNotice[] {
  // conflict copies come from the file sync tool, whether PLA's sync is on or not
  const conflicts: SyncNotice[] = v.conflicts.length > 0 ? [{ key: "settings.sync.conflicts", tone: "warning", count: v.conflicts.length }] : [];
  if (!v.enabled) return [...(v.other_devices > 0 ? [{ key: "settings.sync.offWithOthers", tone: "warning" } as SyncNotice] : []), ...conflicts];
  const out: SyncNotice[] = [];
  // MOB-SYN-004: shown until the user closes it, once for the same lines
  if (v.unseen_skipped_lines > 0) out.push({ key: "settings.sync.skipped", tone: "warning", count: v.unseen_skipped_lines });
  out.push(...conflicts);
  if (v.waiting > 0) out.push({ key: "settings.sync.waiting", tone: "info", count: v.waiting });
  if (v.other_devices > 0) out.push({ key: v.writer ? "settings.sync.writerHere" : "settings.sync.writerElsewhere", tone: "info" });
  return out;
}

/** "never", "just now", "N min ago", or the time of day for older rounds. */
export function lastSyncLabel(ms: number | null, now: number): { key: Key; value?: string | number } {
  if (ms === null) return { key: "settings.sync.never" };
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return { key: "settings.sync.justNow" };
  if (minutes < 60) return { key: "settings.sync.minutesAgo", value: minutes };
  const d = new Date(ms);
  return { key: "settings.sync.at", value: `${d.toLocaleDateString()} ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` };
}
