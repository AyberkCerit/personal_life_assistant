import { describe, expect, it } from "vitest";
import { oneDialog } from "./dialog";

describe("the system's file dialogs (user test)", () => {
  it("ignores the button while a dialog is open", async () => {
    let shown = 0;
    let close = (_: string) => {};
    const show = () => (shown++, new Promise<string>((done) => (close = done)));
    const first = oneDialog(show);
    expect(await oneDialog(show)).toBeNull();
    expect(shown).toBe(1);
    close("/kasa");
    expect(await first).toBe("/kasa");
    const next = oneDialog(show);
    expect(shown).toBe(2);
    close("/b");
    expect(await next).toBe("/b");
  });

  it("can be opened again after one that failed", async () => {
    await expect(oneDialog(() => Promise.reject(new Error("no portal")))).rejects.toThrow("no portal");
    expect(await oneDialog(async () => "ok")).toBe("ok");
  });
});
