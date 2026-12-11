import { describe, expect, it } from "vitest";
import { canReport, reportMail } from "./report";

function parts(url: string) {
  const [to, query] = url.slice("mailto:".length).split("?");
  const params = new URLSearchParams(query.replace(/\+/g, "%2B"));
  return { to: decodeURIComponent(to), subject: params.get("subject"), body: params.get("body") ?? "" };
}

describe("reportMail", () => {
  it("report_mail_has_only_the_item_and_its_source_line", () => {
    const url = reportMail(
      { kind: "task", text: "Dişçiyi ara", sourceLine: "Yarın 9'da dişçiyi ara", appVersion: "0.2.0", lang: "tr" },
      "dev@example.com",
    );
    const m = parts(url);
    expect(m.to).toBe("dev@example.com");
    expect(m.subject).toBe("PLA: yanlış öğe");
    expect(m.body).toContain("Görev: Dişçiyi ara");
    expect(m.body).toContain("Kaynak satırı: Yarın 9'da dişçiyi ara");
    expect(m.body).toContain("PLA sürümü: 0.2.0");
    expect(m.body.split("\r\n").filter((l) => l.trim() !== "")).toHaveLength(4);
  });

  it("report_mail_escapes_turkish_and_newlines", () => {
    const url = reportMail({ kind: "metric", text: "ılık İğne ğ ş\nikinci", appVersion: "1", lang: "tr" }, "a@b.c");
    expect(url).not.toMatch(/[ıİğş\n ]/);
    expect(url).toContain("%C4%B1"); // ı
    expect(url).toContain("%0D%0A"); // CRLF between lines
    expect(parts(url).body).toContain("ılık İğne ğ ş\nikinci");
  });

  it("an answer gets its own subject, in English too", () => {
    const m = parts(reportMail({ kind: "answer", text: "42", appVersion: "1", lang: "en" }, "a@b.c"));
    expect(m.subject).toBe("PLA: wrong answer");
    expect(m.body.startsWith("Assistant answer: 42")).toBe(true);
    expect(m.body).not.toContain("Source line");
  });

  it("no_address_hides_the_action", () => {
    expect(canReport("")).toBe(false);
    expect(canReport("  ")).toBe(false);
    expect(canReport("a@b.c")).toBe(true);
    expect(canReport()).toBe(true);
  });

  it("a long answer is cut so the link stays short enough for mail apps", () => {
    const url = reportMail({ kind: "answer", text: "a".repeat(5000), appVersion: "1", lang: "en" }, "a@b.c");
    expect(parts(url).body).toContain(`${"a".repeat(1000)}…`);
    expect(url.length).toBeLessThan(1500);
  });
});
