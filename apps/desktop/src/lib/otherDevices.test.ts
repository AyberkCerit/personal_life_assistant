import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { deviceNames, otherDeviceWarning } from "./otherDevices.svelte";
import computer from "../App.svelte?raw";
import phone from "../MobileApp.svelte?raw";

const device = (name: string) => ({ device_id: "0123456789abcdef0123456789abcdef", name, platform: name ? "windows" : "", last_seen: "" });

describe("deviceNames", () => {
  it("names each other device", () => {
    expect(deviceNames([device("MASAUSTU"), device("Laptop")], "bilinmeyen cihaz")).toBe("MASAUSTU, Laptop");
  });
  it("a device seen only by its sync folder is an unknown device", () => {
    expect(deviceNames([device(""), device("  ")], "bilinmeyen cihaz")).toBe("bilinmeyen cihaz, bilinmeyen cihaz");
  });
});

describe("the warning about another device", () => {
  afterEach(() => vi.restoreAllMocks());

  it("is shown on the computer too, not only on the phone", () => {
    // user test finding B-09
    for (const app of [computer, phone]) expect(app).toMatch(/<OtherDeviceBanner\s/);
  });

  it("goes once one of the three answers is saved", async () => {
    vi.spyOn(api, "otherDevices").mockResolvedValue([device("Telefon")]);
    const notesOnly = vi.spyOn(api, "setNotesOnly").mockResolvedValue({} as never);
    const sync = vi.spyOn(api, "syncSet").mockResolvedValue({} as never);
    const warning = otherDeviceWarning(() => {});
    for (const [answer, asked] of [
      ["notesOnly", () => expect(notesOnly).toHaveBeenLastCalledWith(true)],
      ["goOn", () => expect(notesOnly).toHaveBeenLastCalledWith(false)],
      ["sync", () => expect(sync).toHaveBeenLastCalledWith(true)],
    ] as const) {
      await warning.read();
      expect(warning.devices).toHaveLength(1);
      const saved = warning[answer]();
      expect(warning.busy).toBe(true);
      await saved;
      asked();
      expect(warning.devices).toEqual([]);
      expect(warning.busy).toBe(false);
    }
  });

  it("stays when the answer was not saved, and says why", async () => {
    vi.spyOn(api, "otherDevices").mockResolvedValue([device("Telefon")]);
    vi.spyOn(api, "syncSet").mockRejectedValue("disk full");
    const failed = vi.fn();
    const warning = otherDeviceWarning(failed);
    await warning.read();
    await warning.sync();
    expect(failed).toHaveBeenCalledWith("disk full");
    expect(warning.devices).toHaveLength(1);
    expect(warning.busy).toBe(false);
  });
});
