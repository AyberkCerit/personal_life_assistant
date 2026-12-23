// The phone's storage choice (mobile spec §6.2, İK-05; MOB-VLT-001, -005), kept out of the
// component so it can be tested. The Rust side is src-tauri/src/mobile_storage.rs.
import { splitError, type Key } from "./i18n";

export type StorageMode = "device" | "app";
export interface StorageStatus { all_files: boolean; documents_dir: string; app_dir: string }
export interface StorageOption { mode: StorageMode; needsPermission: boolean }

export const DEFAULT_VAULT_NAME = "PLA Vault";

/** Device first (the spec's default), then App; App is missing when the phone has no shared storage. */
export function storageOptions(status: { all_files: boolean; app_dir?: string }): StorageOption[] {
  const options: StorageOption[] = [{ mode: "device", needsPermission: !status.all_files }];
  if (status.app_dir !== "") options.push({ mode: "app", needsPermission: false });
  return options;
}

/** The folder `mobile_setup_vault` will use, shown before the user commits to it. */
export function vaultPathFor(mode: StorageMode, status: StorageStatus, name: string): string {
  const base = mode === "device" ? status.documents_dir : status.app_dir;
  return `${base.replace(/\/+$/, "")}/${name.trim() || DEFAULT_VAULT_NAME}`;
}

/** Same rule as `vault_name` in Rust: no separators, not hidden, and a name Windows can have too. */
export function validName(name: string): boolean {
  const n = name.trim();
  if (n === "") return true;
  const device = n.split(".")[0].trim();
  return !n.startsWith(".") && !n.endsWith(".") && !/[[\]#^|\\/:*"?<>\0]/.test(n) && !/^(con|prn|aux|nul|(com|lpt)[0-9])$/i.test(device);
}

/** Which mode an open vault is in; null when it is in neither folder (opened some other way). */
export function storageModeOf(vaultPath: string | null, status: StorageStatus | null): StorageMode | null {
  if (!vaultPath || !status) return null;
  const inside = (base: string) => base !== "" && (vaultPath === base || vaultPath.startsWith(base.replace(/\/+$/, "") + "/"));
  if (inside(status.app_dir)) return "app";
  if (inside(status.documents_dir)) return "device";
  return null;
}

const CODES: Record<string, Key> = {
  needs_permission: "mobile.storage.error.needs_permission",
  no_app_storage: "mobile.storage.error.no_app_storage",
  bad_name: "mobile.storage.error.bad_name",
};

/** The phone's own `mobile_setup_vault` errors; others go on to the desktop's `setupError`. */
export function mobileSetupError(err: string): Key | null {
  return CODES[splitError(err).code] ?? null;
}

/** The phone wizard's steps: no model step, the phone runs no model in M2 (MOB-UI-001). */
export const MOBILE_STEPS = ["language", "storage", "vault", "done"] as const;
export type MobileStep = (typeof MOBILE_STEPS)[number];

/** Wizard progress, kept by MobileApp so a language switch (a re-mount) does not lose it. */
export interface MobileProgress {
  step: MobileStep;
  mode: StorageMode | null;
  name: string;
  opened: import("./api").VaultInfo | null;
  refocus?: boolean;
}

export function mobileStep(step: MobileStep, by: 1 | -1): MobileStep {
  const i = Math.min(Math.max(MOBILE_STEPS.indexOf(step) + by, 0), MOBILE_STEPS.length - 1);
  return MOBILE_STEPS[i];
}

/** The step before `step` when the wizard offers one: not from the end, the vault is made by then.
 *  Opened from the settings (`fromSettings`) it starts at the storage step, and Back from there is
 *  `cancel`: the vault that is open stays. */
export function wizardBack(step: MobileStep, fromSettings: true): MobileStep | "cancel" | null;
export function wizardBack(step: MobileStep, fromSettings?: false): MobileStep | null;
export function wizardBack(step: MobileStep, fromSettings = false): MobileStep | "cancel" | null {
  if (fromSettings && step === "storage") return "cancel";
  return step === "language" || step === "done" ? null : mobileStep(step, -1);
}

/** The storage step goes on once a mode is chosen and, for Documents, access is granted. */
export function storageReady(mode: StorageMode | null, status: StorageStatus | null): boolean {
  if (!mode || !status) return false;
  return mode === "app" ? status.app_dir !== "" : status.all_files;
}

/**
 * MOB-VLT-007: whether a failure may mean the all-files access was taken away, so the phone asks
 * `mobile_storage_lost` about it; and which vault to ask about (the open one, else the one the
 * failed start named).
 */
export function storageLostSuspect(raw: string | undefined, vaultPath: string | null): string | null {
  if (!raw) return null;
  const { code, detail } = splitError(raw);
  if (code !== "permission" && code !== "storage_lost") return null;
  return vaultPath ?? (detail || null);
}

/**
 * MOB-VLT-007 at start: without the all-files access Android still lists the vault's folder, but
 * only part of its files and without an error. The core then opens no vault and says why in
 * `startError`; a vault that is open is asked about before the page trusts its tree.
 * Returns the vault that lost its storage; a question that fails stops nothing.
 */
export async function lostAtStart(vaultPath: string | null, ask: (path: string) => Promise<string | null>, startError: string | null = null): Promise<string | null> {
  if (!vaultPath) {
    const { code, detail } = splitError(startError ?? "");
    return code === "storage_lost" ? detail || null : null;
  }
  const lost = await ask(vaultPath).catch(() => null);
  return lost === null ? null : vaultPath;
}

/**
 * MOB-VLT-003/-008: coming back to the front, the open note is saved first and only then is the
 * vault rescanned, so the rescan never reads a note older than the screen. A failed save is
 * reported and the rescan still runs: it only reads.
 */
export async function onResume(flush: (() => Promise<void>) | undefined, rescan: () => Promise<unknown>, onError: (e: unknown) => void): Promise<void> {
  try {
    await flush?.();
  } catch (e) {
    onError(e);
  }
  try {
    await rescan();
  } catch (e) {
    onError(e);
  }
}
