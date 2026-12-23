import { describe, expect, it } from "vitest";
import { fold, frontmatterLines, ImageCache, imageEmbeds, imageSaves, isImageFile, MAX_IMAGE, mediaError, pastedImages } from "./media";
import { errorText } from "./i18n";

describe("media helpers", () => {
  it("finds the frontmatter block only when it closes", () => {
    // FR-EDT-006/007
    expect(frontmatterLines(["---", "tags: [a]", "---", "# Not"])).toBe(3);
    expect(frontmatterLines(["﻿---", "...", "metin"])).toBe(2);
    expect(frontmatterLines(["---", "kapanmıyor: evet"])).toBe(0);
    expect(frontmatterLines(["# Not", "---"])).toBe(0);
  });

  it("finds image embeds on a line, not links or code", () => {
    // FR-EDT-016
    expect(imageEmbeds("Bkz ![[şema.png]] ve ![[img/foto.JPG|300]]")).toEqual(["şema.png", "img/foto.JPG"]);
    expect(imageEmbeds("[[şema.png]] ![[Not]] `![[kod.png]]` ![[a.webp#x]]")).toEqual(["a.webp"]);
    expect(imageEmbeds("| ![[t.gif\\|100]] |")).toEqual(["t.gif"]);
  });

  it("takes image files only", () => {
    expect(isImageFile({ type: "image/png", name: "" })).toBe(true);
    expect(isImageFile({ type: "", name: "Foto.JPEG" })).toBe(true);
    expect(isImageFile({ type: "application/pdf", name: "a.pdf" })).toBe(false);
  });

  it("says so when a paste brings nothing it can read", () => {
    // user test finding B-07: WebKitGTK hides a pasted picture from the page (no type, no file)
    const png = { type: "image/png", name: "image.png" } as File;
    const clip = (types: string[], files: File[] = [], text = "") => ({ types, files, getData: () => text }) as unknown as DataTransfer;
    expect(pastedImages(clip(["Files"], [png]))).toEqual([png]);
    expect(pastedImages(clip([]))).toBe("unreadable");
    // the editor's own paste handles these
    expect(pastedImages(clip(["text/plain", "Files"], [png], "hücre"))).toEqual([]);
    expect(pastedImages(clip(["text/html"]))).toEqual([]);
    expect(pastedImages(null)).toEqual([]);
    expect(mediaError("clipboard||")).toEqual({ key: "image.error.clipboard", reason: "" });
  });

  it("asks the app for a picture the page cannot see, where it can read it", async () => {
    // user test finding B-07: on Linux Rust reads the desktop's clipboard
    const save = async (_: Uint8Array, name: string | null) => name ?? "Pasted image 1.png";
    const all = (files: File[] | "unreadable", saveClipboard?: () => Promise<string>) =>
      Promise.allSettled(imageSaves(files, true, { save, saveClipboard }).map((s) => s()));
    expect(await all("unreadable", async () => "Pasted image 2.png")).toEqual([{ status: "fulfilled", value: "Pasted image 2.png" }]);
    expect(await all("unreadable")).toEqual([{ status: "rejected", reason: "clipboard||" }]);
    const file = (size: number) => ({ size, name: "a.png", arrayBuffer: async () => new ArrayBuffer(0) }) as unknown as File;
    // a file too big to take is refused before it is read (M5)
    expect(await all([file(1), file(MAX_IMAGE + 1)])).toEqual([
      { status: "fulfilled", value: "Pasted image 1.png" },
      { status: "rejected", reason: "too_big|20|" },
    ]);
  });

  it("folds like the index (Turkish İ and I are i)", () => {
    expect(fold("Işık")).toBe("işık");
    expect(fold("İş")).toBe("iş");
    expect(fold("I.png") === fold("ı.png")).toBe(false);
  });

  it("reads save errors", () => {
    expect(mediaError("too_big|20|")).toEqual({ key: "image.error.too_big", reason: "" });
    expect(mediaError("not_image||")).toEqual({ key: "image.error.not_image", reason: "" });
    // M6 final review: the reason is the general message, never the raw code or English text
    expect(mediaError("io||disk dolu")).toEqual({ key: "image.error.io", reason: errorText("io||").text });
    expect(mediaError("permission||Access is denied.")).toEqual({ key: "image.error.io", reason: errorText("permission||").text });
  });

  it("fetches each image once and forgets the missing ones", async () => {
    const asked: string[] = [];
    const cache = new ImageCache(async (t) => {
      asked.push(t);
      if (t.startsWith("yok")) throw "missing";
      return new ArrayBuffer(4);
    });
    const a = await cache.get("a.png");
    expect(a).toMatch(/^blob:/);
    expect(await cache.get("A.png")).toBe(a);
    expect(await cache.get("yok.png")).toBeNull();
    cache.forgetMissing(); // at once: the next preview asks again
    await cache.get("yok.png");
    expect(asked).toEqual(["a.png", "yok.png", "yok.png"]);
    cache.dispose();
  });
});
