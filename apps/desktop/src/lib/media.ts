// Images and frontmatter in the editor (FR-EDT-006/007/016/017): which lines are frontmatter,
// which embeds are images, which files may be pasted, and what a failed save means.
import { errorText, splitError, type Key } from "./i18n";
import { wikilinks } from "./links";

const IMAGE = /\.(png|jpe?g|gif|webp)$/i;
const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/** The largest image PLA stores (the backend refuses more too). */
export const MAX_IMAGE = 20 * 1024 * 1024;

/** Like the index's `fold`: İ is i, then lower case (I is i, ı stays ı). */
export function fold(s: string): string {
  return s.replace(/İ/g, "i").toLowerCase();
}

/** Lines the frontmatter takes, fences included; 0 when the note has none (it must close). */
export function frontmatterLines(lines: string[]): number {
  const first = (lines[0] ?? "").replace(/^﻿/, "").trimEnd();
  if (first !== "---") return 0;
  for (let i = 1; i < lines.length; i++) {
    const l = lines[i].trimEnd();
    if (l === "---" || l === "...") return i + 1;
  }
  return 0;
}

/** The image targets of the `![[…]]` embeds on a line (code spans left out), size/heading cut. */
export function imageEmbeds(line: string): string[] {
  const out: string[] = [];
  for (const { start, inner } of wikilinks(line)) {
    if (line[start - 1] !== "!") continue; // a link, not an embed
    const ticks = line.slice(0, start).split("`").length - 1;
    if (ticks % 2 === 1) continue; // inside inline code
    const target = inner.replace(/\\\|/g, "|").split("|")[0].split("#")[0].trim();
    if (IMAGE.test(target)) out.push(target);
  }
  return out;
}

/** A pasted or dropped file PLA stores (the backend checks the bytes again). */
export function isImageFile(file: { type: string; name: string }): boolean {
  return IMAGE_TYPES.includes(file.type) || IMAGE.test(file.name);
}

/** The pictures of a paste, or none when the editor's own paste handles it. `unreadable`: the
 *  clipboard shows the page nothing at all, as WebKitGTK does with a copied picture (B-07). */
export function pastedImages(data: DataTransfer | null): File[] | "unreadable" {
  // copied cells (Excel, Word) carry text and a picture of it: the text is what was meant (M8)
  if (!data || data.getData("text/plain")) return [];
  const files = [...data.files].filter(isImageFile);
  return files.length === 0 && data.types.length === 0 ? "unreadable" : files;
}

/** One store action for each picture of a paste or drop; it gives what goes inside `![[…]]`. A picture
 *  the page cannot see is read by the app where it can (`saveClipboard`, Linux). */
export function imageSaves(
  files: File[] | "unreadable",
  pasted: boolean,
  { save, saveClipboard }: { save: (bytes: Uint8Array, name: string | null) => Promise<string>; saveClipboard?: () => Promise<string> },
): (() => Promise<string>)[] {
  if (files === "unreadable") return [saveClipboard ?? (() => Promise.reject("clipboard||"))];
  return files.map((file) => async () => {
    if (file.size > MAX_IMAGE) throw "too_big|20|"; // before reading 20 MB into the page (M5)
    return save(new Uint8Array(await file.arrayBuffer()), pasted ? null : file.name);
  });
}

/** Reads `<code>|<detail>|<reason>` from `save_image`. */
export function mediaError(err: string): { key: Key; reason: string } {
  const { code } = splitError(err);
  if (code === "not_image") return { key: "image.error.not_image", reason: "" };
  if (code === "clipboard") return { key: "image.error.clipboard", reason: "" };
  if (code === "too_big") return { key: "image.error.too_big", reason: "" };
  return { key: "image.error.io", reason: errorText(err).text }; // said, not the raw reason (M6)
}

/**
 * Image previews by embed target: each image is fetched once and shown from an object URL; a
 * missing one is `null`. `dispose` lets every URL go when the editor closes.
 */
export class ImageCache {
  private urls = new Map<string, Promise<string | null>>();
  private missing = new Set<string>(); // known at once, not after a promise settles (I5)
  constructor(private fetch: (target: string) => Promise<ArrayBuffer>) {}

  get(target: string): Promise<string | null> {
    const key = fold(target);
    let url = this.urls.get(key);
    if (!url) {
      url = this.fetch(target).then(
        (bytes) => URL.createObjectURL(new Blob([bytes])),
        () => {
          if (this.urls.get(key) === url) this.missing.add(key);
          return null;
        },
      );
      this.urls.set(key, url);
    }
    return url;
  }

  /** Forget the images that were missing (one may just have been saved). */
  forgetMissing(): void {
    for (const key of this.missing) this.urls.delete(key);
    this.missing.clear();
  }

  dispose(): void {
    for (const url of this.urls.values()) void url.then((u) => u && URL.revokeObjectURL(u));
    this.urls.clear();
    this.missing.clear();
  }
}
