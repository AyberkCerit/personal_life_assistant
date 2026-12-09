// The phone editor's Markdown strip (MOB-UI-002, mobile plan Task 2.6): line prefixes switched on
// and off, and wikilinks. Pure text in, text out, so it is tested without an editor.

export type MdAction = "heading" | "bullet" | "checkbox" | "link";
export interface MdEdit { doc: string; from: number; to: number }

type Prefix = "heading" | "bullet" | "checkbox";
const MARK: Record<Prefix, string> = { heading: "# ", bullet: "- ", checkbox: "- [ ] " };
// leading spaces, then the prefix the line has now (checkbox before bullet: it starts the same)
const PREFIX = /^(\s*)(- \[[ xX]\] |[-*+] |#{1,6} )?/;

function prefixOf(line: string): { indent: number; mark: string; kind: Prefix | null } {
  const [, indent, mark = ""] = PREFIX.exec(line)!;
  const kind: Prefix | null = !mark ? null : mark.startsWith("#") ? "heading" : mark.startsWith("- [") ? "checkbox" : "bullet";
  return { indent: indent.length, mark, kind };
}

/** Applies `action` to the lines (or, for a link, the text) between `from` and `to`. */
export function applyMd(doc: string, from: number, to: number, action: MdAction): MdEdit {
  if (from > to) [from, to] = [to, from];
  if (action === "link") {
    if (from === to) return { doc: doc.slice(0, from) + "[[" + doc.slice(to), from: from + 2, to: from + 2 };
    return { doc: `${doc.slice(0, from)}[[${doc.slice(from, to)}]]${doc.slice(to)}`, from: from + 2, to: to + 2 };
  }
  const start = doc.lastIndexOf("\n", from - 1) + 1;
  const endNl = doc.indexOf("\n", to);
  const end = endNl === -1 ? doc.length : endNl;
  const lines = doc.slice(start, end).split("\n");
  // a selection over several lines leaves its blank lines blank
  const touched = lines.map((l) => lines.length === 1 || l.trim() !== "");
  const prefixes = lines.map(prefixOf);
  const off = prefixes.every((p, i) => !touched[i] || p.kind === action);

  // one shift per line: where its old prefix stood and how much longer the new one is
  const shifts: { at: number; old: number; delta: number }[] = [];
  let lineStart = start;
  const out = lines.map((line, i) => {
    const p = prefixes[i];
    const at = lineStart + p.indent;
    lineStart += line.length + 1;
    if (!touched[i]) return line;
    const mark = off ? "" : MARK[action];
    shifts.push({ at, old: p.mark.length, delta: mark.length - p.mark.length });
    return line.slice(0, p.indent) + mark + line.slice(p.indent + p.mark.length);
  });
  const map = (pos: number) => {
    let moved = pos;
    for (const s of shifts) {
      if (pos >= s.at + s.old) moved += s.delta;
      else if (pos > s.at) moved += s.at + s.old + s.delta - pos; // inside the old prefix: to the new one's end
    }
    return moved;
  };
  return { doc: doc.slice(0, start) + out.join("\n") + doc.slice(end), from: map(from), to: map(to) };
}

/** The smallest replacement that turns `a` into `b`, so undo and the cursor stay where they were. */
export function diff(a: string, b: string): { from: number; to: number; insert: string } {
  let s = 0;
  while (s < a.length && s < b.length && a[s] === b[s]) s++;
  let e = 0;
  while (e < a.length - s && e < b.length - s && a[a.length - 1 - e] === b[b.length - 1 - e]) e++;
  return { from: s, to: a.length - e, insert: b.slice(s, b.length - e) };
}
