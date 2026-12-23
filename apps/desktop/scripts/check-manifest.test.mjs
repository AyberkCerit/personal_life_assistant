import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { manifestProblems, manifests, widgetInfos, widgetProblems } from "./check-manifest.mjs";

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
  it("wants a widget without a periodic wake-up (MOB-WDG-003)", () => {
    const info = (attrs) => `<appwidget-provider ${attrs} android:minWidth="180dp" />`;
    expect(widgetProblems(info('android:updatePeriodMillis="0"'))).toEqual([]);
    expect(widgetProblems(info('android:updatePeriodMillis="1800000"'))).toHaveLength(1);
    expect(widgetProblems(info(""))).toHaveLength(1);
    expect(widgetProblems(`<!-- android:updatePeriodMillis="0" -->${info("")}`)).toHaveLength(1);
  });
  it("PLA's own widgets keep the rules", () => {
    const found = widgetInfos(join(dirname(fileURLToPath(import.meta.url)), ".."));
    expect(found.length).toBeGreaterThanOrEqual(1);
    for (const path of found) expect(widgetProblems(readFileSync(path, "utf8")), path).toEqual([]);
  });
  it("PLA's own manifests keep the rules", () => {
    const desktop = join(dirname(fileURLToPath(import.meta.url)), "..");
    const found = manifests(desktop);
    expect(found.filter((m) => m.app)).toHaveLength(1);
    expect(found.length).toBeGreaterThanOrEqual(2); // the storage plugin, the alarms plugin
    for (const { path, app } of found) expect(manifestProblems(readFileSync(path, "utf8"), app), path).toEqual([]);
  });
});
