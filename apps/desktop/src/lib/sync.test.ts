import { describe, expect, it } from "vitest";
import { lastSyncLabel, syncNotices, type SyncView } from "./sync";

const base: SyncView = { enabled: true, last_sync_ms: null, unseen_skipped_lines: 0, waiting: 0, writer: true, other_devices: 1, conflicts: [] };

describe("sync settings", () => {
  it("off with another device: one warning, nothing else", () => {
    expect(syncNotices({ ...base, enabled: false }).map((n) => n.key)).toEqual(["settings.sync.offWithOthers"]);
    expect(syncNotices({ ...base, enabled: false, other_devices: 0 })).toEqual([]);
    const copy = { note: "daily/a.md", copy: "daily/a.sync-conflict-1.md" };
    expect(syncNotices({ ...base, enabled: false, other_devices: 0, conflicts: [copy] }).map((n) => n.key)).toEqual(["settings.sync.conflicts"]);
  });

  it("puts skipped lines and conflicts before the writer line", () => {
    const v = { ...base, unseen_skipped_lines: 3, waiting: 2, writer: false, conflicts: [{ note: "daily/a.md", copy: "daily/a.sync-conflict-1.md" }] };
    expect(syncNotices(v).map((n) => [n.key, n.count])).toEqual([
      ["settings.sync.skipped", 3],
      ["settings.sync.conflicts", 1],
      ["settings.sync.waiting", 2],
      ["settings.sync.writerElsewhere", undefined],
    ]);
  });

  it("names the last round", () => {
    const now = 1_766_300_000_000;
    expect(lastSyncLabel(null, now).key).toBe("settings.sync.never");
    expect(lastSyncLabel(now - 20_000, now).key).toBe("settings.sync.justNow");
    expect(lastSyncLabel(now - 5 * 60_000, now)).toEqual({ key: "settings.sync.minutesAgo", value: 5 });
    expect(lastSyncLabel(now - 3 * 3_600_000, now).key).toBe("settings.sync.at");
  });
});
