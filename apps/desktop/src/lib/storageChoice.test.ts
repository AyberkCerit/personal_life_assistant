import { describe, expect, it } from "vitest";
import { mobileSetupError, mobileStep, storageModeOf, storageOptions, storageReady, validName, vaultPathFor, type StorageStatus } from "./storageChoice";

const status: StorageStatus = {
  all_files: false,
  documents_dir: "/storage/emulated/0/Documents",
  app_dir: "/storage/emulated/0/Android/data/dev.ayberkcerit.pla/files",
};

describe("storageOptions", () => {
  it("offers the device folder without asking again when access is already granted", () => {
    expect(storageOptions({ ...status, all_files: true })).toEqual([
      { mode: "device", needsPermission: false },
      { mode: "app", needsPermission: false },
    ]);
  });
  it("marks the device folder as needing permission until it is granted", () => {
    expect(storageOptions(status)[0]).toEqual({ mode: "device", needsPermission: true });
  });
  it("leaves the app folder out when the phone has no shared storage", () => {
    expect(storageOptions({ ...status, app_dir: "" }).map((o) => o.mode)).toEqual(["device"]);
  });
});

describe("vaultPathFor", () => {
  it("puts the vault under Documents or the app folder, default name when empty", () => {
    expect(vaultPathFor("device", status, "  ")).toBe("/storage/emulated/0/Documents/PLA Vault");
    expect(vaultPathFor("app", status, "Notlarım")).toBe(`${status.app_dir}/Notlarım`);
  });
});

describe("validName", () => {
  it("refuses names that leave the folder or hide it", () => {
    for (const ok of ["", "PLA Vault", "ığşçöü İ"]) expect(validName(ok)).toBe(true);
    for (const bad of ["..", "a/b", "a\\b", ".gizli"]) expect(validName(bad)).toBe(false);
  });
});

describe("storageModeOf", () => {
  it("tells the app folder from Documents, and neither from both", () => {
    expect(storageModeOf(`${status.app_dir}/PLA Vault`, status)).toBe("app");
    expect(storageModeOf("/storage/emulated/0/Documents/PLA Vault", status)).toBe("device");
    expect(storageModeOf("/storage/emulated/0/DocumentsX/PLA Vault", status)).toBeNull();
    expect(storageModeOf(null, status)).toBeNull();
  });
});

describe("mobileSetupError", () => {
  it("reads the phone's own codes and leaves the rest to the desktop wizard", () => {
    expect(mobileSetupError("needs_permission|/storage/emulated/0/Documents|")).toBe("mobile.storage.error.needs_permission");
    expect(mobileSetupError("not_writable|/x|access_denied")).toBeNull();
  });
});

describe("the phone wizard", () => {
  it("steps forward and back without leaving its four steps", () => {
    expect(mobileStep("language", -1)).toBe("language");
    expect(mobileStep("storage", 1)).toBe("vault");
    expect(mobileStep("done", 1)).toBe("done");
  });
  it("needs access before going on with the Documents folder, nothing for app storage", () => {
    expect(storageReady("device", status)).toBe(false);
    expect(storageReady("device", { ...status, all_files: true })).toBe(true);
    expect(storageReady("app", status)).toBe(true);
    expect(storageReady(null, status)).toBe(false);
  });
});
