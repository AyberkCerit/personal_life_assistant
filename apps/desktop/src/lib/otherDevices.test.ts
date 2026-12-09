import { describe, expect, it } from "vitest";
import { deviceNames } from "./otherDevices";

const device = (name: string) => ({ device_id: "0123456789abcdef0123456789abcdef", name, platform: name ? "windows" : "", last_seen: "" });

describe("deviceNames", () => {
  it("names each other device", () => {
    expect(deviceNames([device("MASAUSTU"), device("Laptop")], "bilinmeyen cihaz")).toBe("MASAUSTU, Laptop");
  });
  it("a device seen only by its sync folder is an unknown device", () => {
    expect(deviceNames([device(""), device("  ")], "bilinmeyen cihaz")).toBe("bilinmeyen cihaz, bilinmeyen cihaz");
  });
});
