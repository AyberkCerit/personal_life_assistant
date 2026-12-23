import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import About from "./settings/About.svelte";
import { lookup, setLang, t } from "./i18n";

describe("About", () => {
  it("says where the data stays on the phone, in the words of Settings > Privacy (user test O16)", () => {
    const line = lookup("settings.privacy.statement")!;
    expect(render(About, { props: { phone: true } }).body).toContain(line);
    expect(render(About, { props: {} }).body).not.toContain(line);
  });

  it("does not say the notes stay on one device: with sync on they do not", () => {
    setLang("en");
    expect(t("settings.privacy.statement")).toMatch(/PLA sends .* nowhere.*sync.*between your own devices/);
    setLang("tr");
    expect(t("settings.privacy.statement")).toMatch(/hiçbir yere göndermez.*[Ee]şitleme.*kendi cihazların arasında/);
  });
});
