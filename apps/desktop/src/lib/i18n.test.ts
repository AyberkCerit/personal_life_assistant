import { afterEach, describe, expect, it, vi } from "vitest";
import { errorText, fill, lookup, sayAgain, setLang, splitError, textsFor, type Key, type Lang } from "./i18n";

// M6 translations (FR-I18N-001/002/007): a command's `code|detail|reason` said in the chosen language
describe("shared helpers", () => {
  it("split an error once and fill placeholders", () => {
    expect(splitError("not_removed|C:/m.gguf|a|b")).toEqual({ code: "not_removed", detail: "C:/m.gguf", reason: "a|b" });
    expect(splitError("busy")).toEqual({ code: "busy", detail: "", reason: "" });
    expect(fill("{a} ve {b}{c}", { a: 1, b: "iki" })).toBe("1 ve iki");
  });
});

describe("errorText", () => {
  afterEach(() => setLang("tr"));

  it("says a known code with its detail; the reason is only for copying", () => {
    setLang("tr");
    const e = errorText("read_only|notes/a.md|Access is denied. (os error 5)");
    expect(e.text).toContain("notes/a.md");
    expect(e.text).not.toContain("Access is denied");
    expect(e.details).toBe("Access is denied. (os error 5)");
  });

  it("prefers the area's own message", () => {
    setLang("tr");
    expect(errorText("missing||", "tree").text).toBe(lookup("tree.error.missing"));
    expect(errorText("missing||", "nowhere").text).toBe(lookup("error.missing")!.replace(" ({detail})", ""));
  });

  it("an unknown code or plain text is unexpected, and copied whole", () => {
    setLang("en");
    const e = errorText("llama-server exited during startup: exit code 1");
    expect(e.text).toBe(lookup("error.unexpected"));
    expect(e.details).toBe("llama-server exited during startup: exit code 1");
    expect(errorText("weird_code|x|y").text).toBe(lookup("error.unexpected"));
  });

  it("the language changes what it says, not what it copies", () => {
    setLang("tr");
    const tr = errorText("disk_full||No space left on device");
    setLang("en");
    const en = errorText("disk_full||No space left on device");
    expect(tr.text).not.toBe(en.text);
    expect(tr.details).toBe(en.details);
  });
});

describe("lookup", () => {
  it("falls back to English and says so when a key is missing", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    setLang("tr");
    expect(lookup("error.no_such_key_anywhere")).toBeNull();
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });
});

describe("errorText detail", () => {
  it("names the folder when there is one, and reads well when there is none", () => {
    setLang("tr");
    expect(errorText("missing|C:/Notlar|os error 2").text).toContain("(C:/Notlar)");
    expect(errorText("missing||os error 2").text).not.toContain("()");
  });
});

describe("final review (M6 translations)", () => {
  it("knows an area's code that has no detail and no pipe", () => {
    setLang("tr");
    expect(errorText("not_found", "metrics").text).toBe(lookup("metrics.error.not_found"));
  });

  it("says an open message again in the new language", () => {
    setLang("tr");
    const tr = errorText("disk_full||x");
    setLang("en");
    expect(sayAgain(tr)).toEqual(errorText("disk_full||x"));
    expect(sayAgain("already said")).toBe("already said");
    setLang("tr");
  });
});

describe("assistant tools", () => {
  // code review 2026-11-14: suggest_note had no "using" line, and the panel showed `undefined`
  // (the list is pla-core's qa::tools::TOOLS)
  const TOOLS = ["search_notes", "query_tasks", "query_metrics", "add_task", "complete_task", "log_metric", "create_note", "suggest_note"];

  it("every tool says what it is doing, in both languages", () => {
    for (const l of ["tr", "en"] as const) {
      setLang(l);
      for (const tool of TOOLS) expect(lookup(`qa.using.${tool}`), `${l} qa.using.${tool}`).toBeTruthy();
    }
    setLang("tr");
  });
});

describe("the system's words (user test, small findings B, O9, Y6)", () => {
  const LANGS: Lang[] = ["tr", "en"];
  // names PLA refuses everywhere, so that a vault can move to a Windows computer
  const TRUE_EVERYWHERE: Key[] = ["error.reserved", "tree.error.reserved"];

  it("only Windows talks of Windows and its Recycle Bin", () => {
    for (const system of ["linux", "phone"] as const) {
      for (const language of LANGS) {
        const wrong = Object.entries(textsFor(system, language)).filter(([key, text]) => !TRUE_EVERYWHERE.includes(key as Key) && /Windows|Geri Dönüşüm|Recycle/.test(text));
        expect(wrong, `${system} ${language}`).toEqual([]);
      }
    }
    expect(textsFor("windows", "tr")["settings.autostart"]).toBe("Windows ile başlat");
    expect(textsFor("windows", "tr")["tree.delete.confirm"]).toBe("Geri Dönüşüm Kutusu'na taşı");
  });

  it("says where a deleted note goes", () => {
    expect(textsFor("linux", "tr")["tree.delete.note"]).toContain("çöp kutusuna taşınsın mı?");
    expect(textsFor("phone", "tr")["tree.delete.note"]).toContain("PLA'nın çöp klasörüne (.pla/trash) taşınsın mı?");
    expect(textsFor("phone", "en")["error.recycle_bin"]).toContain(".pla/trash");
  });

  it("the phone's settings do not call it a computer", () => {
    for (const language of LANGS) {
      const texts = textsFor("phone", language);
      // this one does mean the computer: it says where exporting is
      const wrong = Object.entries(texts).filter(([key, text]) => key !== "settings.privacy.exportOnComputer" && /^(settings|restore|tree|mobile)\./.test(key) && /bilgisayar|\bPC\b|this computer/.test(text));
      expect(wrong.map(([key]) => key)).toEqual([]);
    }
  });

  it("each system changes the same texts in both languages, and keeps their blanks", () => {
    const blanks = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();
    for (const system of ["linux", "phone"] as const) {
      const changed = LANGS.map((l) => Object.keys(textsFor("windows", l)).filter((k) => textsFor(system, l)[k as Key] !== textsFor("windows", l)[k as Key]));
      expect(changed[0]).toEqual(changed[1]);
      for (const key of changed[0] as Key[]) for (const l of LANGS) expect(blanks(textsFor(system, l)[key]), key).toEqual(blanks(textsFor("windows", l)[key]));
    }
  });
});

describe("the pause of background AI (user test O4)", () => {
  it("is said to last until the user resumes, also when PLA starts again (FR-SCH-014)", () => {
    for (const on of ["windows", "linux", "phone"] as const) {
      expect(textsFor(on, "tr")["settings.ai.pause.hint"]).toBe("Sen devam ettirene kadar notlar kuyrukta bekler; PLA kapanıp yeniden açılsa da duraklatma sürer.");
      expect(textsFor(on, "en")["settings.ai.pause.hint"]).toBe("Notes wait in the queue until you resume; the pause stays on when PLA closes and starts again.");
    }
  });
});

describe("the weekly report on the phone", () => {
  // `notify::report_ready` shows nothing on Android; the report is a note (Task 4 review)
  it("promises no notification and says where the report is", () => {
    const hint = (on: "windows" | "phone", language: Lang) => textsFor(on, language)["settings.report.hint"];
    expect(hint("phone", "tr")).not.toContain("bildirim gelir");
    expect(hint("phone", "tr")).toContain("Raporlar");
    expect(hint("phone", "en")).not.toContain("a notification comes");
    expect(hint("phone", "en")).toContain("Reports");
    expect(hint("windows", "tr")).toContain("hazır olunca bildirim gelir");
  });
});
