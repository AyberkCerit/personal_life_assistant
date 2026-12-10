#!/usr/bin/env node
// Android manifest rules (mobile spec §5.2-3, §10; mobile plan Task 2.14), checked on every pull
// request: no component gets a process of its own (MOB-PLT-010: one process, one session, one model
// server), exact alarms only with the user's permission (no USE_EXACT_ALARM, İK-07, PLAY-13), and
// no Auto Backup of pla.db (MOB-VLT-005). Run: `node scripts/check-manifest.mjs`.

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
  for (const { path, app } of manifests(desktop)) {
    const problems = manifestProblems(readFileSync(path, "utf8"), app);
    for (const p of problems) console.error(`${relative(desktop, path)}: ${p}`);
    failed ||= problems.length > 0;
    if (problems.length === 0) console.log(`${relative(desktop, path)}: ok`);
  }
  process.exit(failed ? 1 : 0);
}
