import { describe, expect, it } from "vitest";
import { applyMd, diff } from "./mdToolbar";

describe("applyMd", () => {
  it("heading_toggles_on_and_off", () => {
    const on = applyMd("Alışveriş", 3, 3, "heading");
    expect(on).toEqual({ doc: "# Alışveriş", from: 5, to: 5 });
    expect(applyMd(on.doc, on.from, on.to, "heading")).toEqual({ doc: "Alışveriş", from: 3, to: 3 });
  });

  it("bullet_on_a_checkbox_line_replaces_the_prefix", () => {
    expect(applyMd("- [ ] süt al", 8, 8, "bullet")).toEqual({ doc: "- süt al", from: 4, to: 4 });
    expect(applyMd("- [x] süt al", 0, 0, "bullet").doc).toBe("- süt al");
  });

  it("checkbox_keeps_turkish_text_intact", () => {
    const r = applyMd("ığşçöü İ", 8, 8, "checkbox");
    expect(r).toEqual({ doc: "- [ ] ığşçöü İ", from: 14, to: 14 });
    expect(applyMd(r.doc, r.from, r.to, "checkbox").doc).toBe("ığşçöü İ");
  });

  it("link_wraps_the_selection", () => {
    expect(applyMd("bak: Ankara notu", 5, 16, "link")).toEqual({ doc: "bak: [[Ankara notu]]", from: 7, to: 18 });
    expect(applyMd("bak: ", 5, 5, "link")).toEqual({ doc: "bak: [[", from: 7, to: 7 });
  });

  it("works on every non-blank line of a selection and keeps the indent", () => {
    const doc = "a\n\n  - b\nc";
    expect(applyMd(doc, 0, doc.length, "checkbox").doc).toBe("- [ ] a\n\n  - [ ] b\n- [ ] c");
    const all = "- [ ] a\n- [ ] b";
    expect(applyMd(all, 0, all.length, "checkbox").doc).toBe("a\nb");
  });

  it("only touches the lines the selection reaches", () => {
    expect(applyMd("x\ny\nz", 2, 3, "bullet").doc).toBe("x\n- y\nz");
  });

  it("a cursor inside the old prefix lands after the new one", () => {
    expect(applyMd("## Başlık", 1, 1, "bullet")).toEqual({ doc: "- Başlık", from: 2, to: 2 });
  });
});

describe("diff", () => {
  it("replaces only what changed", () => {
    expect(diff("x\n- [ ] süt\ny", "x\n- süt\ny")).toEqual({ from: 4, to: 8, insert: "" });
    expect(diff("ab", "ab")).toEqual({ from: 2, to: 2, insert: "" });
  });
});
