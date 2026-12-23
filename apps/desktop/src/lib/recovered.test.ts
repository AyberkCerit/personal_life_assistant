import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import Wizard from "./Wizard.svelte";
import MobileWizard from "./mobile/MobileWizard.svelte";
import RecoveredBanner from "./RecoveredBanner.svelte";
import { t } from "./i18n";

describe("a broken settings file (user test B-12, FR-SET-018)", () => {
  const props = { onLang: () => {}, onFinish: () => {}, progress: { step: "language" as const, path: "", opened: null } };

  it("says what happened, with a button to close it", () => {
    const body = render(RecoveredBanner, { props: { onClose: () => {} } }).body;
    expect(body).toContain("settings.broken.json");
    expect(body).toContain(t("banner.close"));
  });

  it("is said in the first-run wizard of both shells, and only then", () => {
    for (const wizard of [Wizard, MobileWizard]) {
      expect(render(wizard, { props: { ...props, recovered: true } }).body).toContain("settings.broken.json");
      expect(render(wizard, { props }).body).not.toContain("settings.broken.json");
    }
  });
});
