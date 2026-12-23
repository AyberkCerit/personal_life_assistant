import { describe, expect, it } from "vitest";
import { t } from "./i18n";
import { answerParts, apply, qaError, started, toolLine, warmDue, type ToolRecord } from "./qa";

const added: ToolRecord = {
  tool: "add_task",
  args: { title: "Doktor randevusu" },
  ok: true,
  result: { task_id: "t1", title: "Doktor randevusu", date: "2026-10-07", time: "10:00", remind: true },
  error: null,
  undo: { kind: "task", id: "t1" },
};

describe("assistant panel helpers", () => {
  it("builds the live turn from its events", () => {
    // FR-QA-003/008
    let t = started("a", "Yarın 10'da doktor", false);
    t = apply(t, { kind: "working", turn_id: "a", tool: "add_task" });
    expect(t.working).toBe("add_task");
    t = apply(t, { kind: "tool", turn_id: "a", record: added });
    t = apply(t, { kind: "token", turn_id: "a", text: "Ekledim" });
    t = apply(t, { kind: "token", turn_id: "b", text: " başka" });
    t = apply(t, { kind: "token", turn_id: "a", text: "." });
    expect([t.answer, t.tools.length, t.working, t.status]).toEqual(["Ekledim.", 1, undefined, "running"]);
    const turn = { turn_id: "a", question: "q", answer: "Ekledim.", tools: [added], created_at: "x", status: "done" as const, new_topic: false };
    t = apply(t, { kind: "done", turn_id: "a", turn, sources: ["notes/a.md"] });
    expect([t.status, t.sources]).toEqual(["done", ["notes/a.md"]]);
    const f = apply(started("c", "q", false), { kind: "failed", turn_id: "c", code: "no_model", detail: "" });
    expect([f.status, f.error?.code]).toEqual(["failed", "no_model"]);
  });

  it("shows the final text in place of what was streamed", () => {
    // user test 2026-12-23, B-03: an answer that claimed a change nobody made is corrected at its end
    let t = apply(started("a", "raporu tamamla", false), { kind: "token", turn_id: "a", text: "Görevi tamamladım." });
    const turn = { turn_id: "a", question: "raporu tamamla", answer: "Bir değişiklik yapmadım.", tools: [], created_at: "x", status: "done" as const, new_topic: false };
    t = apply(t, { kind: "done", turn_id: "a", turn, sources: [] });
    expect(t.answer).toBe("Bir değişiklik yapmadım.");
  });

  it("keeps no unchecked words of a failed answer", () => {
    // review 1, I5: "Görevi tamamladım." stayed on screen when the model failed after it; the stored turn has no text
    let t = apply(started("a", "raporu tamamla", false), { kind: "tool", turn_id: "a", record: added });
    t = apply(t, { kind: "token", turn_id: "a", text: "Görevi tamamladım." });
    t = apply(t, { kind: "failed", turn_id: "a", code: "model", detail: "" });
    expect([t.answer, t.tools.length, t.status]).toEqual(["", 1, "failed"]);
  });

  it("finds the links in an answer", () => {
    // FR-QA-010
    expect(answerParts("Bkz. [[PLA]] ve [[PLA Kararları#Hedef|kararlar]].")).toEqual([
      { text: "Bkz. ", link: null },
      { text: "PLA", link: "PLA" },
      { text: " ve ", link: null },
      { text: "kararlar", link: "PLA Kararları" },
      { text: ".", link: null },
    ]);
  });

  it("says what each tool did", () => {
    expect(toolLine(added)).toEqual({ key: "qa.tool.reminder", values: { title: "Doktor randevusu", when: "2026-10-07 10:00" } });
    expect(toolLine({ ...added, ok: false, error: "a time needs a date" }).key).toBe("qa.tool.failed");
    // M6 final review: the tool's own English check and its internal name stay out of the line
    const refused = toolLine({ ...added, ok: false, error: "a time needs a date" });
    expect(Object.values(refused.values).join(" ")).not.toContain("a time needs a date");
    expect(refused.values.tool).toBe(t("qa.toolName.add_task"));
    // the owner's decision a: a note is offered, and written only on Save
    const offer = { tool: "suggest_note", args: {}, ok: true, result: { suggested: true, title: "Ders notu", body: "x" }, error: null, undo: null };
    expect(toolLine(offer)).toEqual({ key: "qa.tool.suggest", values: { title: "Ders notu" } });
    expect(toolLine({ ...offer, result: { ...offer.result, saved: "notes/Ders notu.md" } }).key).toBe("qa.tool.suggestSaved");
    // B-08: a week or month the user named is not "7 days"
    const metrics = { tool: "query_metrics", args: { kind: "sleep", days: 7 }, ok: true, result: { kind: "sleep" }, error: null, undo: null };
    expect(toolLine(metrics)).toEqual({ key: "qa.tool.metrics", values: { kind: t("metrics.kind.sleep"), days: "7" } });
    const lastWeek = toolLine({ ...metrics, result: { kind: "sleep", period: "last week" } });
    expect(lastWeek).toEqual({ key: "qa.tool.metricsPeriod", values: { kind: t("metrics.kind.sleep"), period: t("qa.period.last_week") } });
    expect(qaError("no_model")).toBe("qa.error.no_model");
    expect(qaError("weird")).toBe("qa.error.model");
  });
});

describe("read-ahead (FR-QA-017)", () => {
  it("asks again only after a while: the model stops after a minute idle", () => {
    expect(warmDue(null, 1_000)).toBe(true);
    expect(warmDue(1_000, 20_000)).toBe(false);
    expect(warmDue(1_000, 31_000)).toBe(true);
  });
});
