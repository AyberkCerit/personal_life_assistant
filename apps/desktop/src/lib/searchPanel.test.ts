import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import SearchPanel from "./SearchPanel.svelte";
import { freshSearch } from "./searchMemo";
import { t, tf } from "./i18n";

const shown = (n: number, similar = false) => {
  const hits = Array.from({ length: n }, (_, i) => ({ note_path: `notes/${i}.md`, title: `${i}`, snippet: "", line_text: null, similar }));
  return render(SearchPanel, { props: { entries: [], onOpen: () => {}, onClose: () => {}, memo: { ...freshSearch(), query: "butce", hits } } }).body;
};

describe("what the search says above its results", () => {
  it("counts them", () => {
    expect(shown(3)).toContain(tf("search.count", { n: 3 }));
    expect(shown(3)).not.toContain(t("search.similar"));
  });

  it("says when it stopped at fifty (user test: it said 50 results)", () => {
    expect(shown(50)).toContain(tf("search.first", { n: 50 }));
    expect(shown(50)).not.toContain(`>${tf("search.count", { n: 50 })}<`);
  });

  it("says when these are only similar results (user test B-16)", () => {
    expect(shown(1, true)).toContain(t("search.similar"));
  });
});
