import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import About from "./settings/About.svelte";
import { lookup } from "./i18n";

describe("About", () => {
  it("says where the data stays on the phone (user test O16)", () => {
    const line = lookup("settings.about.privacy.phone")!.replaceAll("'", "&#39;");
    expect(render(About, { props: { phone: true } }).body).toContain(line);
    expect(render(About, { props: {} }).body).not.toContain(line);
  });
});
