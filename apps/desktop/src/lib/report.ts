// "Report" on an AI item or answer (mobile M3 Task 3.9, MOB-PRV-004, PLAY-9): an e-mail draft to
// the developer, handed to the user's own mail app by `api.openMail` (a WebView cannot follow a
// `mailto:` link: on Android it replaced the page). Nothing is sent by PLA. The draft holds only
// what is reported: the item, its kind and the one source line it came from, never the rest of
// the note (plan decision 4).

import type { Lang } from "./i18n";

/** The developer's address; empty hides the action. */
export const REPORT_ADDRESS = "a2407231005@gmail.com";

/** The app version the draft names, from package.json (vite `define`). */
export const APP_VERSION: string = typeof __APP_VERSION__ === "string" ? __APP_VERSION__ : "";

export type ReportKind = "task" | "metric" | "routine" | "memory" | "answer";

export interface Report {
  kind: ReportKind;
  text: string;
  sourceLine?: string | null;
  appVersion: string;
  lang: Lang;
}

const WORDS = {
  tr: {
    subject: { item: "PLA: yanlış öğe", answer: "PLA: yanlış yanıt" },
    kind: { task: "Görev", metric: "Ölçüm", routine: "Rutin", memory: "Hafıza", answer: "Asistan yanıtı" },
    source: "Kaynak satırı",
    wrong: "Ne yanlıştı?",
    version: "PLA sürümü",
  },
  en: {
    subject: { item: "PLA: wrong item", answer: "PLA: wrong answer" },
    kind: { task: "Task", metric: "Metric", routine: "Routine", memory: "Memory", answer: "Assistant answer" },
    source: "Source line",
    wrong: "What was wrong?",
    version: "PLA version",
  },
} as const;

const MAX_TEXT = 1000;

/** Whether reporting is offered at all. */
export function canReport(address: string = REPORT_ADDRESS): boolean {
  return address.trim() !== "";
}

/** The `mailto:` draft for one reported item or answer. */
export function reportMail(r: Report, address: string = REPORT_ADDRESS): string {
  const w = WORDS[r.lang];
  const text = r.text.trim();
  // a long answer is cut: mail apps take a link of a few thousand characters at most
  const lines = [`${w.kind[r.kind]}: ${text.length > MAX_TEXT ? `${text.slice(0, MAX_TEXT)}…` : text}`];
  const source = r.sourceLine?.trim();
  if (source) lines.push(`${w.source}: ${source}`);
  lines.push("", `${w.wrong} `, "", "", `${w.version}: ${r.appVersion || "?"}`);
  const subject = r.kind === "answer" ? w.subject.answer : w.subject.item;
  // RFC 6068: every field percent-encoded, line breaks as CRLF
  return `mailto:${encodeURIComponent(address)}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(lines.join("\r\n"))}`;
}
