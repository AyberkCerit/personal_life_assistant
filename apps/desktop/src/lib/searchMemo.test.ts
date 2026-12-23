import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import SearchPanel from "./SearchPanel.svelte";
import { freshSearch } from "./searchMemo";

describe("the phone's search (user test O15)", () => {
  it("shows again what was searched and found before a result was opened", () => {
    const memo = { ...freshSearch(), query: "süt", hits: [{ note_path: "notes/a.md", title: "Alışveriş", snippet: "süt al", line_text: "süt al" }] };
    const body = render(SearchPanel, { props: { entries: [], onOpen: () => {}, onClose: () => {}, memo } }).body;
    expect(body).toContain('value="süt"');
    expect(body).toContain("Alışveriş");
  });
});
