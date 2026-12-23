import { describe, expect, it } from "vitest";
import { shellFor, systemButtons, systemFor } from "./platform";

describe("shellFor", () => {
  it("uses the phone shell on Android and iOS", () => {
    expect(shellFor("android", "")).toBe("mobile");
    expect(shellFor("ios", "")).toBe("mobile");
  });

  it("keeps the desktop shell on desktop systems", () => {
    expect(shellFor("windows", "")).toBe("desktop");
    expect(shellFor("linux", "")).toBe("desktop");
    expect(shellFor("macos", "")).toBe("desktop");
  });

  it("keeps the desktop shell in a plain browser", () => {
    expect(shellFor(undefined, "")).toBe("desktop");
  });

  it("lets a browser preview ask for the phone shell", () => {
    expect(shellFor(undefined, "?shell=mobile")).toBe("mobile");
    expect(shellFor("windows", "?a=1&shell=mobile")).toBe("mobile");
    expect(shellFor(undefined, "?shell=desktop")).toBe("desktop");
  });
});

describe("systemFor", () => {
  it("names the system whose words the texts use", () => {
    expect(systemFor("windows", "")).toBe("windows");
    expect(systemFor("linux", "")).toBe("linux");
    expect(systemFor("android", "")).toBe("phone");
    expect(systemFor(undefined, "")).toBe("windows"); // a plain browser, and the tests
    expect(systemFor("linux", "?shell=mobile")).toBe("phone"); // a preview of the phone
  });
});

describe("systemButtons", () => {
  it("leaves out what the system cannot open", () => {
    expect(systemButtons("windows")).toEqual({ folders: true, pickFolder: true, notificationSettings: true, autostart: true });
    expect(systemButtons("linux")).toEqual({ folders: true, pickFolder: true, notificationSettings: false, autostart: true });
    expect(systemButtons("phone")).toEqual({ folders: false, pickFolder: false, notificationSettings: false, autostart: false });
  });
});
