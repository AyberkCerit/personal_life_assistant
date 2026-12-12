import type { Failure, Progress } from "./api";
import { fill, langOf, t, tIn, type Key } from "./i18n";

const GB = 1024 ** 3;
const MB = 1024 ** 2;

/** Binary units, labelled GB/MB like Windows Explorer; one decimal for GB. */
export function formatBytes(n: number, lang: string): string {
  const fmt = (v: number, digits: number) => new Intl.NumberFormat(lang, { maximumFractionDigits: digits, minimumFractionDigits: digits }).format(v);
  return n >= GB ? `${fmt(n / GB, 1)} GB` : `${fmt(Math.floor(n / MB), 0)} MB`;
}

export function formatEta(secs: number | null, lang: string): string {
  if (secs === null) return "";
  if (secs < 60) return tIn(langOf(lang), "fmt.eta.soon");
  return fill(tIn(langOf(lang), "fmt.eta.minutes"), { n: Math.ceil(secs / 60) });
}

export function progressLine(p: Progress, lang: string): string {
  const speed = new Intl.NumberFormat(lang, { maximumFractionDigits: 1, minimumFractionDigits: 1 }).format(p.bytes_per_sec / MB);
  const unit = tIn(langOf(lang), "fmt.speed");
  return `${formatBytes(p.received, lang)} / ${formatBytes(p.total, lang)} · ${speed} ${unit} · ${formatEta(p.eta_secs, lang)}`;
}

const KINDS = ["network", "host", "https", "space", "checksum", "io", "http", "metered"];

/** A failed download in the user's words: what failed, with the sizes or HTTP status it names. */
export function downloadFailureText(failure: Failure, lang: string): string {
  return fill(t(failureKey(failure.kind) as Key), {
    needed: formatBytes(failure.needed ?? 0, lang),
    available: formatBytes(failure.available ?? 0, lang),
    status: String(failure.status ?? ""),
  });
}

/** i18n key for a download failure kind (IR-UI-006 texts live in i18n.ts). */
export function failureKey(kind: string): `model.error.${string}` {
  return `model.error.${KINDS.includes(kind) ? kind : "io"}`;
}
