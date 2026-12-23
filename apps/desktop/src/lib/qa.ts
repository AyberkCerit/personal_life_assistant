// The assistant panel (FR-QA-001…016): turns as the panel shows them, the events that build the
// live one, answer text with its [[links]], and what each tool did in the user's words.
import { lookup, t, type Key } from "./i18n";
import { wikilinks } from "./links";

export interface Undo { kind: string; id: string }
export interface ToolRecord {
  tool: string;
  args: Record<string, unknown>;
  ok: boolean;
  result: Record<string, unknown> | null;
  error: string | null;
  undo: Undo | null;
}
export interface QaTurn {
  turn_id: string;
  question: string;
  answer: string;
  tools: ToolRecord[];
  created_at: string;
  status: "done" | "stopped" | "failed" | "running";
  new_topic: boolean;
}
export type QaEvent =
  | { kind: "working"; turn_id: string; tool: string | null }
  | { kind: "tool"; turn_id: string; record: ToolRecord }
  | { kind: "token"; turn_id: string; text: string }
  | { kind: "done"; turn_id: string; turn: QaTurn; sources: string[] }
  | { kind: "failed"; turn_id: string; code: string; detail: string };

/** A turn on screen: the stored one plus what only the live answer has. */
export interface ShownTurn extends QaTurn {
  sources: string[];
  working: string | null | undefined; // undefined: not working; null: thinking; a tool's name
  error: { code: string; detail: string } | null;
}

export function started(turn_id: string, question: string, new_topic: boolean): ShownTurn {
  return { turn_id, question, answer: "", tools: [], created_at: "", status: "running", new_topic, sources: [], working: null, error: null };
}

export function shown(t: QaTurn): ShownTurn {
  return { ...t, sources: [], working: undefined, error: null };
}

/** The live turn after `e` (events of other turns change nothing). */
export function apply(turn: ShownTurn, e: QaEvent): ShownTurn {
  if (e.turn_id !== turn.turn_id) return turn;
  switch (e.kind) {
    case "working":
      return { ...turn, working: e.tool };
    case "tool":
      return { ...turn, tools: [...turn.tools, e.record] };
    case "token":
      return { ...turn, answer: turn.answer + e.text, working: undefined };
    case "done":
      return { ...shown(e.turn), sources: e.sources };
    case "failed":
      // what was streamed is not checked yet and may claim a change nobody made; it is not stored either
      return { ...turn, answer: "", status: "failed", working: undefined, error: { code: e.code, detail: e.detail } };
  }
}

/** Answer text cut into plain text and `[[link]]`s (the link's shown text is its alias, if any). */
export function answerParts(text: string): { text: string; link: string | null }[] {
  const parts: { text: string; link: string | null }[] = [];
  let at = 0;
  for (const { start, end, inner } of wikilinks(text)) {
    if (inner === "") continue; // `[[]]` stays plain text
    if (start > at) parts.push({ text: text.slice(at, start), link: null });
    const [target, alias] = inner.split("|");
    parts.push({ text: (alias ?? target).trim(), link: target.split("#")[0].trim() });
    at = end;
  }
  if (at < text.length) parts.push({ text: text.slice(at), link: null });
  return parts;
}

const KINDS = ["sleep", "water", "steps", "weight", "workout"];
const kindName = (k: string) => (KINDS.includes(k) ? t(`metrics.kind.${k}` as Key) : k);

/** A calendar period as the tools name it ("last week"), in the panel's language (B-08). */
const periodName = (p: string) => lookup(`qa.period.${p.replace(" ", "_")}`) ?? p;

const s = (v: unknown) => (v === null || v === undefined ? "" : String(v));

/** What a question waits for: the tool at work, the model that is still starting, or its thinking. */
export function workingKey(tool: string | null, modelStarting: boolean): Key {
  if (tool) return `qa.using.${tool}` as Key;
  return modelStarting ? "status.model.starting" : "qa.thinking";
}

/** What a tool call did, as an i18n key and its values (FR-QA-008: shown with Undo). */
export function toolLine(r: ToolRecord): { key: Key; values: Record<string, string> } {
  // the tool's own check is written for the model, in English: the line names the tool only, the
  // check shows as its tooltip (M6 final review)
  if (!r.ok) return { key: "qa.tool.failed", values: { tool: lookup(`qa.toolName.${r.tool}`) ?? r.tool } };
  const res = r.result ?? {};
  const when = [s(res.date), s(res.time)].filter(Boolean).join(" ");
  switch (r.tool) {
    case "add_task":
      return { key: res.remind ? "qa.tool.reminder" : "qa.tool.task", values: { title: s(res.title), when } };
    case "complete_task":
      return { key: "qa.tool.completed", values: { title: s(res.title) } };
    case "log_metric":
      return { key: "qa.tool.metric", values: { kind: kindName(s(res.kind)), value: s(res.value), unit: s(res.unit), date: s(res.date) } };
    case "create_note":
      return { key: "qa.tool.note", values: { title: s(res.title) } };
    case "suggest_note":
      return { key: res.saved ? "qa.tool.suggestSaved" : "qa.tool.suggest", values: { title: s(res.title) } };
    case "search_notes":
      return { key: "qa.tool.searched", values: { query: s(r.args.query), n: s((res.notes as unknown[] | undefined)?.length ?? 0) } };
    case "query_tasks":
      return { key: "qa.tool.tasks", values: { n: s(res.count) } };
    default:
      if (res.period) return { key: "qa.tool.metricsPeriod", values: { kind: kindName(s(res.kind)), period: periodName(s(res.period)) } };
      return { key: "qa.tool.metrics", values: { kind: kindName(s(res.kind)), days: s(r.args.days) } };
  }
}

/** A failed question's message key (FR-QA-002 and the rest). */
export function qaError(code: string): Key {
  if (code === "no_model") return "qa.error.no_model";
  if (code === "busy") return "qa.error.busy";
  if (code === "no_vault") return "qa.error.no_vault";
  return "qa.error.model";
}

/** FR-QA-017: whether to ask the model to read ahead again (at most every 30 s; it stops after
 *  60 s idle, so a long pause while typing starts it again). */
export function warmDue(last: number | null, now: number, gap = 30_000): boolean {
  return last === null || now - last >= gap;
}
