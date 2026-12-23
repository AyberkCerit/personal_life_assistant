import { afterEach, describe, expect, it, vi } from "vitest";

/** A settings section as it is drawn on `platform` (`TAURI_ENV_PLATFORM`), before its data is there. */
async function section(platform: string, name: "Notifications" | "Privacy" | "Vault") {
  vi.resetModules();
  vi.stubEnv("TAURI_ENV_PLATFORM", platform);
  const load = { Notifications: () => import("./settings/Notifications.svelte"), Privacy: () => import("./settings/Privacy.svelte"), Vault: () => import("./settings/Vault.svelte") };
  const { default: Section } = await load[name]();
  const { t } = await import("./i18n");
  const { render } = await import("svelte/server"); // the same fresh copy of Svelte the section got
  const props = { onBeforeRestore: async () => {}, onSwitchVault: async () => {} };
  return { html: render(Section as never, { props } as never).body, t };
}

describe("exporting (user test Y7)", () => {
  afterEach(() => vi.unstubAllEnvs());

  it("is said to be on the computer where a phone cannot choose a folder", async () => {
    for (const [platform, there] of [["windows", true], ["linux", true], ["android", false]] as const) {
      const { html, t } = await section(platform, "Privacy");
      expect(/<button.*<\/button>/s.test(html), platform).toBe(there);
      expect(html.includes(t("settings.privacy.exportOnComputer")), platform).toBe(!there);
    }
  });
});

describe("the settings on each system (user test O9, Y6, Y7)", () => {
  afterEach(() => vi.unstubAllEnvs());

  it("offers a system's own screens only where they open", async () => {
    for (const [platform, there] of [["windows", true], ["linux", false], ["android", false]] as const) {
      const { html, t } = await section(platform, "Notifications");
      expect(html.includes(t("settings.notify.openWindows")), platform).toBe(there);
    }
    for (const [platform, there] of [["windows", true], ["linux", true], ["android", false]] as const) {
      const notify = await section(platform, "Notifications");
      expect(notify.html.includes(notify.t("settings.notify.test")), platform).toBe(there);
      const { html, t } = await section(platform, "Privacy");
      expect(html.includes(t("settings.privacy.appData")), platform).toBe(there);
    }
  });
});
