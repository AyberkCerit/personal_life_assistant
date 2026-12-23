import { describe, expect, it } from "vitest";

// Every component, stylesheet and script outside the theme folder and the tests.
const sources = import.meta.glob(["../**/*.svelte", "../**/*.css", "../**/*.ts", "!../theme/**", "!../**/*.test.ts"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const RULES: [string, RegExp][] = [
  ["colour literal (use a --color-* token)", /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?)\(/],
  ["emoji used as an icon (use <Icon>)", /[🔔⏰✕⚠✦]/u],
  ["legacy variable (use the --color-* token)", /var\(--(?:bg|panel|border|text|muted|accent|danger)\)/],
  ["legacy variable defined (the old aliases are gone)", /^\s*--(?:bg|panel|border|text|muted|accent|danger)\s*:/],
];

describe("style rules", () => {
  it("finds the sources", () => {
    expect(Object.keys(sources)).toContain("../lib/TaskRow.svelte");
  });

  it("keeps colours in the theme and icons in Lucide", () => {
    const problems: string[] = [];
    for (const [file, text] of Object.entries(sources)) {
      text.split("\n").forEach((line, i) => {
        for (const [what, re] of RULES) if (re.test(line)) problems.push(`${file}:${i + 1} ${what}: ${line.trim()}`);
      });
    }
    expect(problems).toEqual([]);
  });

  // User test Y1: the phone's rule moved the windows to the corner but kept the desktop's
  // `translateX(-50%)`, so half of each one was off the screen.
  it("undoes on the phone how the desktop places its windows", () => {
    const body = (css: string, selector: string) => css.split(selector)[1]?.split("}")[0] ?? "";
    const phone = body(sources["../mobile.css"], '[data-shell="mobile"] .dialog {');
    const windows = Object.entries(sources).filter(([file, text]) => file.endsWith(".svelte") && text.includes("\n  .dialog {"));
    expect(windows.length).toBeGreaterThan(3);
    for (const [file, text] of windows) {
      for (const property of ["transform", "width"]) {
        if (new RegExp(`[\\s;]${property}:`).test(body(text, "\n  .dialog {"))) expect(phone, `${file} sets ${property}`).toMatch(new RegExp(`[\\s;]${property}:`));
      }
    }
  });

  // User test: the phone's top bar kept the status bar's height free twice (min-height holding the
  // inset, which is padding too).
  it("counts the status bar once in the phone's top bar", () => {
    const rule = sources["../lib/mobile/TopBar.svelte"].split(".topbar {")[1].split("}")[0];
    expect(rule).toMatch(/padding:\s*var\(--safe-top\)/);
    expect(rule).toMatch(/min-height:\s*calc\(var\(--size-touch\) \+ var\(--safe-top\)\)/);
    expect(rule).toMatch(/box-sizing:\s*border-box/);
  });
});
