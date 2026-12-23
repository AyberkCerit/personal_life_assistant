#!/usr/bin/env node
// Android manifest rules (mobile spec §5.2-3, §10; mobile plan Task 2.14), checked on every pull
// request: no component gets a process of its own (MOB-PLT-010: one process, one session, one model
// server), exact alarms only with the user's permission (no USE_EXACT_ALARM, İK-07, PLAY-13), no
// Auto Backup of pla.db (MOB-VLT-005) and no widget that wakes the phone by itself (MOB-WDG-003).
// Run: `node scripts/check-manifest.mjs`.

import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

/** What breaks the rules in one manifest's text; `app` is the application's own manifest. */
export function manifestProblems(xml, app) {
  const problems = [];
  // comments may name the rules they keep; only the declarations count
  const code = xml.replace(/<!--[\s\S]*?-->/g, "");
  if (/android:process\s*=/.test(code)) problems.push("android:process: every component runs in PLA's one process (MOB-PLT-010)");
  if (/android\.permission\.USE_EXACT_ALARM\b/.test(code)) problems.push("USE_EXACT_ALARM: exact alarms only with the user's permission (İK-07)");
  if (app && !/android:allowBackup\s*=\s*"false"/.test(code)) problems.push('android:allowBackup="false" is missing (MOB-VLT-005)');
  return problems;
}

/** What breaks the rules in one widget's `appwidget-provider`: Android would wake PLA on its own. */
export function widgetProblems(xml) {
  const code = xml.replace(/<!--[\s\S]*?-->/g, "");
  return /android:updatePeriodMillis\s*=\s*"0"/.test(code) ? [] : ['android:updatePeriodMillis="0" is missing: no periodic wake-up (MOB-WDG-003)'];
}

/** The app's widget descriptions, relative to `apps/desktop`. */
export function widgetInfos(desktop) {
  const dir = join(desktop, "src-tauri/gen/android/app/src/main/res/xml");
  return readdirSync(dir)
    .map((name) => join(dir, name))
    .filter((path) => /<appwidget-provider\b/.test(readFileSync(path, "utf8")));
}

/** The app's manifest and those of PLA's own plugins, relative to `apps/desktop`. */
export function manifests(desktop) {
  const tauri = join(desktop, "src-tauri");
  const found = [{ path: join(tauri, "gen/android/app/src/main/AndroidManifest.xml"), app: true }];
  const plugins = join(tauri, "plugins");
  for (const name of existsSync(plugins) ? readdirSync(plugins) : []) {
    const path = join(plugins, name, "android/src/main/AndroidManifest.xml");
    if (existsSync(path)) found.push({ path, app: false });
  }
  return found;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const desktop = join(dirname(fileURLToPath(import.meta.url)), "..");
  let failed = false;
  const checks = [
    ...manifests(desktop).map(({ path, app }) => ({ path, problems: manifestProblems(readFileSync(path, "utf8"), app) })),
    ...widgetInfos(desktop).map((path) => ({ path, problems: widgetProblems(readFileSync(path, "utf8")) })),
  ];
  for (const { path, problems } of checks) {
    for (const p of problems) console.error(`${relative(desktop, path)}: ${p}`);
    failed ||= problems.length > 0;
    if (problems.length === 0) console.log(`${relative(desktop, path)}: ok`);
  }
  process.exit(failed ? 1 : 0);
}
