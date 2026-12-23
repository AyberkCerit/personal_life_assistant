import { describe, expect, it } from "vitest";
import { completionQuery, linkAt, linkRest, noteName, snippetParts, snippetRange, tappedLink, wikilinks } from "./links";

describe("links helpers", () => {
  it("names a note by its path or file name", () => {
    expect(noteName("notes/Proje Planı.md")).toBe("Proje Planı");
    expect(noteName("Günlük.MD")).toBe("Günlük");
  });

  it("lists the wikilinks of a text in order, one line each", () => {
    const text = "a [[Not|takma]] b ![[resim.png]] [[açık";
    expect(wikilinks(text)).toEqual([
      { start: 2, end: 15, inner: "Not|takma" },
      { start: 19, end: 32, inner: "resim.png" },
    ]);
    expect(wikilinks("[[bir\niki]]")).toEqual([]);
    expect(wikilinks("[[]]").map((l) => l.inner)).toEqual([""]);
  });

  it("finds the wikilink under the cursor", () => {
    const line = "Bugün [[Proje Planı|planı]] ve [[Günlük#Sabah]] okudum.";
    expect(linkAt(line, 10)).toBe("Proje Planı");
    expect(linkAt(line, 6)).toBe("Proje Planı"); // on the opening brackets
    expect(linkAt(line, 36)).toBe("Günlük#Sabah");
    expect(linkAt(line, 2)).toBeNull();
    expect(linkAt("resim ![[a.png]]", 10)).toBeNull(); // an embed is not a link to open
    expect(linkAt("[[]] boş", 1)).toBeNull();
    expect(linkAt("[[#Başlık]] aynı notta", 3)).toBeNull(); // a heading of this note: no note to open
  });

  it("opens a link the user taps, unless it is the one being edited (user test Y3)", () => {
    const line = "Bugün [[Proje Planı|planı]] ve [[Günlük]] okudum."; // links at 6–27 and 31–41
    const cursor = (at: number) => ({ from: at, to: at });
    expect(tappedLink(line, 10, null)).toBe("Proje Planı"); // the editor has no focus
    expect(tappedLink(line, 10, cursor(2))).toBe("Proje Planı"); // the cursor is elsewhere in the line
    expect(tappedLink(line, 10, cursor(33))).toBe("Proje Planı"); // or in another link
    expect(tappedLink(line, 10, cursor(-40))).toBe("Proje Planı"); // or lines above
    expect(tappedLink(line, 10, cursor(15))).toBeNull(); // inside it: the tap places the cursor
    expect(tappedLink(line, 10, cursor(6))).toBeNull(); // its edges are inside too
    expect(tappedLink(line, 10, cursor(27))).toBeNull();
    expect(tappedLink(line, 10, { from: 0, to: line.length })).toBeNull(); // a selection over it
    expect(tappedLink(line, 2, null)).toBeNull();
    expect(tappedLink("resim ![[a.png]]", 10, null)).toBeNull(); // what linkAt opens, no more
  });

  it("knows when the user is typing a link name", () => {
    expect(completionQuery("Bugün [[Pro")).toEqual({ query: "Pro", offset: 8 });
    expect(completionQuery("[[")).toEqual({ query: "", offset: 2 });
    expect(completionQuery("[[Bitti]] sonra")).toBeNull();
    expect(completionQuery("tek [ köşeli")).toBeNull();
  });

  it("knows how much of an existing link a completion replaces", () => {
    // links final review M3: picking inside [[Pro|je]] must not leave "je]]" behind
    expect(linkRest("je]] sonra")).toEqual({ length: 2, closed: true });
    expect(linkRest("|takma]]")).toEqual({ length: 0, closed: true });
    expect(linkRest(" sonra yazı")).toEqual({ length: 0, closed: false });
    expect(linkRest("x [[başka]]")).toEqual({ length: 0, closed: false });
  });

  it("splits a snippet into plain and matched parts without any markup", () => {
    // Review Focus 5: the parts are rendered as text
    expect(snippetParts("…yarın \u0002Dişçi\u0003 <b>var</b>…")).toEqual([
      { text: "…yarın ", hit: false },
      { text: "Dişçi", hit: true },
      { text: " <b>var</b>…", hit: false },
    ]);
    expect(snippetParts("")).toEqual([]);
  });
});

describe("the line a search result opens (user test O15)", () => {
  const line = (file: string, snippet: string) => {
    const r = snippetRange(file, snippet);
    return r && file.replace(/\r\n/g, "\n").slice(r.anchor, r.head);
  };
  const hit = (word: string) => `\u0002${word}\u0003`;

  it("is the line the result shows, not the first one holding a word", () => {
    const file = "süt al\nsonra eve dön\nyarın dişçi için süt yok";
    expect(line(file, `…yarın ${hit("dişçi")} için ${hit("süt")} yok`)).toBe("yarın dişçi için süt yok");
  });
  it("is the whole line of the first marked word when the snippet runs over two", () => {
    const file = "bir iki üç\ndört beş";
    expect(line(file, `…iki ${hit("üç")}\ndört…`)).toBe("bir iki üç");
  });
  it("is not found in the front matter, which is not searched", () => {
    const file = "---\r\naliases: [Dişçi]\r\n---\r\nDişçi\r\n";
    expect(snippetRange(file, hit("Dişçi"))).toEqual({ anchor: 25, head: 30 });
    expect(line(file, hit("Dişçi"))).toBe("Dişçi");
  });
  it("falls back to the marked word when the note has changed since it was indexed", () => {
    expect(line("yeni satır\nsüt aldım", `eski ${hit("süt")} al`)).toBe("süt aldım");
    expect(snippetRange("başka", hit("süt"))).toBeNull();
  });
});
