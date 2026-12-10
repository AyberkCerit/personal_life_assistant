import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { manifestProblems, manifests } from "./check-manifest.mjs";

const app = (inside) => `<manifest><application android:allowBackup="false">${inside}</application></manifest>`;

describe("Android manifest rules", () => {
  it("refuses a component in a process of its own (MOB-PLT-010)", () => {
    expect(manifestProblems(app('<receiver android:name=".alarms.ReminderReceiver" android:process=":alarms" />'), true)).toHaveLength(1);
  });
  it("refuses USE_EXACT_ALARM (İK-07)", () => {
    const xml = `<manifest><uses-permission android:name="android.permission.USE_EXACT_ALARM" />${app("")}</manifest>`;
    expect(manifestProblems(xml, true)[0]).toMatch(/USE_EXACT_ALARM/);
    expect(manifestProblems(`<uses-permission android:name="android.permission.SCHEDULE_EXACT_ALARM" />${app("")}`, true)).toEqual([]);
  });
  it("wants Auto Backup off in the app, not in a plugin (MOB-VLT-005)", () => {
    expect(manifestProblems("<manifest><application /></manifest>", true)).toHaveLength(1);
    expect(manifestProblems("<manifest />", false)).toEqual([]);
  });
  it("reads only declarations, not the comments that name the rules", () => {
    expect(manifestProblems(app("<!-- None declares android:process (MOB-PLT-010). -->"), true)).toEqual([]);
  });
  it("PLA's own manifests keep the rules", () => {
    const desktop = join(dirname(fileURLToPath(import.meta.url)), "..");
    const found = manifests(desktop);
    expect(found.filter((m) => m.app)).toHaveLength(1);
    expect(found.length).toBeGreaterThanOrEqual(2); // the storage plugin, the alarms plugin
    for (const { path, app } of found) expect(manifestProblems(readFileSync(path, "utf8"), app), path).toEqual([]);
  });
});
