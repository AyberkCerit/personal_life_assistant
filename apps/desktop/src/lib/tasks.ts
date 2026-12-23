// Task grouping and labels for the task panel (FR-TSK-001, -007, -008). No framework code.
import { splitError, type Key } from "./i18n";

export interface Task {
  task_id: string;
  title: string;
  details: string | null;
  date: string | null;
  time: string | null;
  notify_at: string | null;
  status: "open" | "done" | "cancelled";
  origin: "manual" | "extracted" | "assistant";
  note_path: string | null;
  block_text: string | null;
  source_missing: boolean;
  user_modified: boolean;
  routine_id: string | null;
}

export type TaskList = "today" | "upcoming" | "completed";
export type OriginFilter = "all" | "manual" | "extracted";

export interface Labels {
  today: string;
  tomorrow: string;
  noDate: string;
  overdue: string;
}

export interface Group {
  key: string;
  label: string;
  tasks: Task[];
}

const pad = (n: number) => String(n).padStart(2, "0");

/** The user's local date as YYYY-MM-DD. */
export function todayIso(d: Date = new Date()): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** `iso` (YYYY-MM-DD) moved by `days`, in the local calendar. */
export function addDays(iso: string, days: number): string {
  const [y, m, d] = iso.split("-").map(Number);
  return todayIso(new Date(y, m - 1, d + days));
}

export function isOverdue(task: Task, today: string): boolean {
  return task.status === "open" && task.date !== null && task.date < today;
}

export function filterByOrigin(tasks: Task[], filter: OriginFilter): Task[] {
  return filter === "all" ? tasks : tasks.filter((t) => t.origin === filter);
}

export function dayLabel(iso: string, today: string, labels: Labels, lang: string): string {
  if (iso === today) return labels.today;
  if (iso === addDays(today, 1)) return labels.tomorrow;
  const [y, m, d] = iso.split("-").map(Number);
  return new Intl.DateTimeFormat(lang, { weekday: "short", day: "numeric", month: "short" }).format(new Date(y, m - 1, d));
}

/** When a reminder rings, as the banner shows it: the time alone today, the day too otherwise (a missed one may be days old). */
export function reminderWhen(notifyAt: string, today: string, labels: Labels, lang: string): string {
  const [date, time] = [notifyAt.slice(0, 10), notifyAt.slice(11, 16)];
  return date === today ? time : `${dayLabel(date, today, labels, lang)} ${time}`;
}

export function groupTasks(tasks: Task[], list: TaskList, today: string, labels: Labels, lang: string): Group[] {
  if (list === "completed") return tasks.length ? [{ key: "completed", label: "", tasks }] : [];
  if (list === "today") {
    const overdue = tasks.filter((t) => isOverdue(t, today));
    const due = tasks.filter((t) => !isOverdue(t, today));
    return [
      ...(overdue.length ? [{ key: "overdue", label: labels.overdue, tasks: overdue }] : []),
      ...(due.length ? [{ key: "today", label: labels.today, tasks: due }] : []),
    ];
  }
  const groups = new Map<string, Task[]>();
  for (const t of tasks) {
    const key = t.date ?? "no-date";
    groups.set(key, [...(groups.get(key) ?? []), t]);
  }
  const keys = [...groups.keys()].filter((k) => k !== "no-date").sort();
  if (groups.has("no-date")) keys.push("no-date");
  return keys.map((key) => ({
    key,
    label: key === "no-date" ? labels.noDate : dayLabel(key, today, labels, lang),
    tasks: groups.get(key)!,
  }));
}

/** Milliseconds until the local date changes (the panel refreshes "today" then, Final review I4). */
export function msUntilNextDay(now: Date = new Date()): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
  return next.getTime() - now.getTime();
}

/**
 * Where a source block sits in the editor's text. CodeMirror shows CRLF files with LF line breaks
 * and blocks are stored with LF, so the search runs on LF text (Final review I3).
 */
export function revealRange(fileText: string, block: string): { anchor: number; head: number } | null {
  const text = fileText.replace(/\r\n?/g, "\n");
  const at = text.indexOf(block);
  return at < 0 ? null : { anchor: at, head: at + block.length };
}

const ERROR_CODES = ["bad_title", "bad_date", "bad_time", "not_found", "not_an_action", "no_vault"];

/** Reads the task commands' `<code>|<detail>|<reason>` errors (architecture review A2). */
export function taskError(err: string): { key: Key; detail: string } {
  const { code, detail, reason } = splitError(err);
  if (ERROR_CODES.includes(code)) return { key: `tasks.error.${code}` as Key, detail };
  return { key: "tasks.error.other", detail: code === "io" ? reason : err };
}

/**
 * What the add form has to say: a title is needed, or an undated task added on Today went to
 * Upcoming, where FR-TSK-008 keeps undated tasks (user test O12).
 */
export function addNotice(tab: TaskList, title: string, date: string): Key | null {
  if (!title.trim()) return "tasks.needTitle";
  return tab === "today" && !date ? "tasks.addedUndated" : null;
}

/**
 * The Review box's reason in the interface language (FR-I18N). pla-core stores the reason as its own
 * English text, old rows included; these are its wordings (pinned by a test in validate.rs), and
 * anything else is an answer the model left unreadable.
 */
const REVIEW_REASONS: [RegExp, Key][] = [
  [/^reminder without a date$/, "review.reason.no_date"],
  [/^block too long for the model$/, "review.reason.too_long"],
  [/^this paragraph may hold more tasks/, "review.reason.may_hold_more"],
  [/^(llama-server |unexpected response from llama-server)/, "review.reason.model"],
  [/is outside its plausible range$/, "review.reason.out_of_range"],
  [/^(invalid time|invalid calendar date|day offset out of range|more than one of day_offset)/, "review.reason.bad_date"],
  [/^repeat /, "review.reason.bad_repeat"],
  [/^task or reminder without a title$/, "review.reason.no_title"],
  [/^(task or reminder carrying a metric|metric without a kind|metric without a value|workout without sets)/, "review.reason.incomplete"],
];

export function reviewReason(reason: string): Key {
  return REVIEW_REASONS.find(([pattern]) => pattern.test(reason))?.[1] ?? "review.reason.unreadable";
}

/** Whether the entry is a measurement; a paragraph's own problem ({"problem": …}) is none. */
export function isMetricReview(item: { payload_json: string }): boolean {
  try {
    return (JSON.parse(item.payload_json) as { type?: string }).type === "metric";
  } catch {
    return false;
  }
}

export function isReminder(task: Task): boolean {
  return task.notify_at !== null;
}

/**
 * AI-made items carry the AI badge wherever they are listed (IR-UI-007). `user_modified` is not
 * used: ticking off and snoozing set it too, so it does not mean "edited" (final review I2).
 */
export function aiMark(task: Pick<Task, "origin">): "ai" | null {
  return task.origin === "extracted" ? "ai" : null;
}
