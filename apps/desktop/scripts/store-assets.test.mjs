// Mobile M4: the Android icons are PLA's own, and the Play graphics meet Play's size rules.
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const desktop = join(dirname(fileURLToPath(import.meta.url)), "..");
const main = join(desktop, "src-tauri/gen/android/app/src/main");
const play = join(desktop, "../../store/play");
const read = (path) => readFileSync(path, "utf8");

/** Width, height and colour type (2 = RGB, 6 = RGBA) from a PNG's header. */
function png(path) {
  const b = readFileSync(path);
  return { width: b.readUInt32BE(16), height: b.readUInt32BE(20), depth: b[24], color: b[25] };
}

describe("Android icons", () => {
  const letter = read(join(desktop, "src-tauri/icons/source/logo.svg")).match(/<path d="([^"]+)"/)[1];

  it.each(["ic_launcher_foreground", "ic_stat_pla"])("%s draws the logo's P", (name) => {
    expect(read(join(main, `res/drawable/${name}.xml`))).toContain(`android:pathData="${letter}"`);
  });

  it("has no per-density launcher PNG (Tauri's template logo came that way)", () => {
    const pngs = readdirSync(join(main, "res"), { recursive: true }).filter((f) => /ic_launcher.*\.png$/.test(f));
    expect(pngs).toEqual([]);
  });

  it("never uses the launcher icon in the status bar", () => {
    const kotlin = readdirSync(join(main, "java"), { recursive: true }).filter((f) => f.endsWith(".kt"));
    const icons = kotlin.flatMap((f) => read(join(main, "java", f)).match(/setSmallIcon\([^)]*\)/g) ?? []);
    expect(new Set(icons)).toEqual(new Set(["setSmallIcon(R.drawable.ic_stat_pla)"]));
  });
});

describe("Play graphics", () => {
  it("store icon: 512 x 512, 32-bit, at most 1024 KB", () => {
    const path = join(play, "icon-512.png");
    expect(png(path)).toEqual({ width: 512, height: 512, depth: 8, color: 6 });
    expect(statSync(path).size).toBeLessThanOrEqual(1024 * 1024);
  });

  it.each(["tr", "en"])("feature graphic (%s): 1024 x 500 without alpha", (lang) => {
    expect(png(join(play, `feature-graphic-${lang}.png`))).toEqual({ width: 1024, height: 500, depth: 8, color: 2 });
  });

  it("screenshots, once taken, are within Play's limits", () => {
    const dir = join(play, "screenshots");
    const shots = existsSync(dir) ? readdirSync(dir, { recursive: true }).filter((f) => f.endsWith(".png")) : [];
    for (const shot of shots) {
      const { width, height, color } = png(join(dir, shot));
      const [short, long] = [Math.min(width, height), Math.max(width, height)];
      expect(color, shot).toBe(2);
      expect(short, shot).toBeGreaterThanOrEqual(320);
      expect(long, shot).toBeLessThanOrEqual(Math.min(3840, 2.3 * short));
    }
  });
});
