import { describe, expect, it } from "vitest";
import { lostAtStart, mobileSetupError, mobileStep, onResume, storageLostSuspect, storageModeOf, storageOptions, storageReady, validName, vaultPathFor, wizardBack, type StorageStatus } from "./storageChoice";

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
  it("refuses names a synced Windows computer cannot have, as the core does", () => {
    for (const bad of ["CON:?*", "con", "LPT1.eski", "Notlar?", 'a"b', "notlar."]) expect(validName(bad), bad).toBe(false);
    for (const ok of ["Konum", "Common", "2026.10", "com10"]) expect(validName(ok), ok).toBe(true);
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
  it("has a way back only from the middle steps: the vault is already made at the end", () => {
    expect(wizardBack("language")).toBeNull();
    expect(wizardBack("storage")).toBe("language");
    expect(wizardBack("vault")).toBe("storage");
    expect(wizardBack("done")).toBeNull();
  });
  it("needs access before going on with the Documents folder, nothing for app storage", () => {
    expect(storageReady("device", status)).toBe(false);
    expect(storageReady("device", { ...status, all_files: true })).toBe(true);
    expect(storageReady("app", status)).toBe(true);
    expect(storageReady(null, status)).toBe(false);
  });
});

describe("storageLostSuspect", () => {
  const vault = "/storage/emulated/0/Documents/PLA Vault";
  it("asks about the open vault after a refused file operation", () => {
    expect(storageLostSuspect("permission|notes/a.md|denied", vault)).toBe(vault);
    expect(storageLostSuspect(`storage_lost|${vault}|`, vault)).toBe(vault);
  });
  it("asks about the vault a failed start named", () => {
    expect(storageLostSuspect(`permission|${vault}|Permission denied (os error 13)`, null)).toBe(vault);
  });
  it("leaves every other failure alone", () => {
    expect(storageLostSuspect("disk_full|x|", vault)).toBeNull();
    expect(storageLostSuspect(undefined, vault)).toBeNull();
    expect(storageLostSuspect("permission||", null)).toBeNull();
  });
});

describe("lostAtStart", () => {
  const vault = "/storage/emulated/0/Documents/PLA Vault";
  it("names the vault whose access went away before PLA started (user test Y4)", async () => {
    const asked: string[] = [];
    const lost = await lostAtStart(vault, async (path) => (asked.push(path), `storage_lost|${path}|all-files access is off`));
    expect(lost).toBe(vault);
    expect(asked).toEqual([vault]);
  });
  it("lets the start go on when the vault can be read, or the question fails", async () => {
    expect(await lostAtStart(vault, async () => null)).toBeNull();
    expect(await lostAtStart(vault, async () => { throw "storage_plugin||"; })).toBeNull();
  });
  it("asks nothing while no vault is open", async () => {
    expect(await lostAtStart(null, async () => { throw new Error("asked"); })).toBeNull();
  });
  it("names the vault PLA did not open for want of access, without asking again", async () => {
    const never = async () => { throw new Error("asked"); };
    expect(await lostAtStart(null, never, `storage_lost|${vault}|all-files access is off`)).toBe(vault);
    expect(await lostAtStart(null, never, `not_folder|${vault}|`)).toBeNull();
  });
});

describe("onResume", () => {
  it("saves the open note before the rescan", async () => {
    const calls: string[] = [];
    await onResume(async () => void calls.push("flush"), async () => void calls.push("rescan"), () => calls.push("error"));
    expect(calls).toEqual(["flush", "rescan"]);
  });
  it("reports a failed save and still rescans, which only reads", async () => {
    const calls: string[] = [];
    await onResume(async () => { throw "disk_full||"; }, async () => void calls.push("rescan"), (e) => calls.push(`error ${e}`));
    expect(calls).toEqual(["error disk_full||", "rescan"]);
  });
  it("rescans when no note is open", async () => {
    const calls: string[] = [];
    await onResume(undefined, async () => void calls.push("rescan"), () => calls.push("error"));
    expect(calls).toEqual(["rescan"]);
  });
});

describe("the wizard opened from the settings (user test Y7)", () => {
  it("goes back to the open vault from its first step, not to the language", () => {
    expect(wizardBack("storage", true)).toBe("cancel");
    expect(wizardBack("vault", true)).toBe("storage");
    expect(wizardBack("done", true)).toBeNull(); // the other vault is open by then
    expect(wizardBack("storage")).toBe("language");
  });
});
