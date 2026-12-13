#!/usr/bin/env node
// Mobile M4: create the Play upload key once and point the Android build at it.
//
//   npm run android-keystore              # creates the key and keystore.properties
//   npm run android-keystore -- --secrets # prints the values for the GitHub secrets
//
// The key lives outside the repository (default ~/.pla/android/pla-upload.jks, or --out PATH);
// src-tauri/gen/android/keystore.properties (gitignored) names it with a random password. Back up
// both: Play App Signing can reset a lost upload key, but only through a support request.
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync, chmodSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const KEY_ALIAS = "pla-upload";
export const DNAME = "CN=PLA, O=Ayberk Cerit, C=TR";

const here = dirname(fileURLToPath(import.meta.url));
const propsPath = resolve(here, "../src-tauri/gen/android/keystore.properties");

export function parseProperties(text) {
  const out = {};
  for (const line of text.split(/\r?\n/)) {
    const t = line.trim();
    if (!t || t.startsWith("#")) continue;
    const i = t.indexOf("=");
    if (i > 0) out[t.slice(0, i).trim()] = t.slice(i + 1).trim();
  }
  return out;
}

export function renderProperties({ storeFile, password, keyAlias }) {
  return [
    "# PLA Play upload key (mobile M4). Do not commit; back up with the .jks file.",
    `storeFile=${storeFile}`,
    `password=${password}`,
    `keyAlias=${keyAlias}`,
    "",
  ].join("\n");
}

function printSecrets() {
  if (!existsSync(propsPath)) {
    console.error(`No ${propsPath}; run without --secrets first.`);
    process.exit(1);
  }
  const p = parseProperties(readFileSync(propsPath, "utf8"));
  console.log("GitHub > Settings > Secrets and variables > Actions, three repository secrets:");
  console.log(`  PLA_ANDROID_KEYSTORE_BASE64   = base64 -w0 "${p.storeFile}"`);
  console.log(`  PLA_ANDROID_KEYSTORE_PASSWORD = the password line of ${propsPath}`);
  console.log(`  PLA_ANDROID_KEY_ALIAS         = ${p.keyAlias}`);
  console.log("  (the key password is the same as the store password)");
}

function create(outArg) {
  if (existsSync(propsPath)) {
    console.error(`${propsPath} already exists; not replacing an upload key.`);
    process.exit(1);
  }
  const storeFile = resolve(outArg ?? join(homedir(), ".pla", "android", "pla-upload.jks"));
  if (existsSync(storeFile)) {
    console.error(`${storeFile} already exists; not replacing an upload key.`);
    process.exit(1);
  }
  mkdirSync(dirname(storeFile), { recursive: true });
  const password = randomBytes(24).toString("base64url");
  // PKCS12 uses one password for the store and the key.
  execFileSync(
    "keytool",
    [
      "-genkeypair", "-v", "-storetype", "PKCS12",
      "-keystore", storeFile, "-alias", KEY_ALIAS,
      "-keyalg", "RSA", "-keysize", "4096", "-validity", "10000",
      "-dname", DNAME,
      "-storepass:env", "PLA_KS_PASS", "-keypass:env", "PLA_KS_PASS",
    ],
    { stdio: ["ignore", "ignore", "inherit"], env: { ...process.env, PLA_KS_PASS: password } },
  );
  chmodSync(storeFile, 0o600);
  writeFileSync(propsPath, renderProperties({ storeFile, password, keyAlias: KEY_ALIAS }), { mode: 0o600 });
  console.log(`Upload key: ${storeFile}`);
  console.log(`Settings:   ${propsPath}`);
  console.log("Back up both files. `npx tauri android build --aab` now signs the release bundle.");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.includes("--secrets")) printSecrets();
  else {
    const i = args.indexOf("--out");
    create(i >= 0 ? args[i + 1] : undefined);
  }
}
