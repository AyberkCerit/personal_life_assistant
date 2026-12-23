import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import TaskPanel from "./TaskPanel.svelte";

describe("the add-task form", () => {
  const form = (phone: boolean) => {
    const body = render(TaskPanel, { props: { version: 0, onOpenSource: () => {}, phone } }).body;
    return body.slice(body.indexOf('<form class="add'), body.indexOf("</form>"));
  };

  it("has a button to press on the phone, where no Enter key is in sight (user test O8)", () => {
    expect(form(true)).toContain('type="submit"');
    expect(form(false)).not.toContain('type="submit"');
  });
});
