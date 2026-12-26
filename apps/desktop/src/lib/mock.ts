// Browser-only stand-in for the Rust commands, so the UI can be checked with `npm run dev`.
const files = new Map<string, string>([
  ["daily/2026/2026-10-06.md", "Yarın 9'da dişçi var.\n\nDün 7 saat uyudum.\n"],
  ["notes/Fikirler.md", "# Fikirler\n\n- [ ] Blog yazısı #yazı\n\nDişçi notu: [[2026-10-06]] günü.\n"],
  ["inbox/Hoş geldin.md", "Bu, PLA'nın tarayıcıdaki deneme kasası.\n"],
]);
import type { Task } from "./tasks";
import type { Routine } from "./routines";
import { todayIso } from "./tasks";
import { noteName } from "./links";
import type { ThemePref } from "../theme/mode";

/** The vault's own folders and no restore offer, as the Rust commands answer them. */
const FOLDERS = { daily: "daily", inbox: "inbox", notes: "notes", reports: "reports", attachments: "attachments", templates: "templates", memory: "memory", sources: "sources" };
const vaultInfo = (path: string | null) => ({ path, inbox: "inbox", folders: FOLDERS, restore_offer: null });

export const mockListeners = new Map<string, Array<(payload: unknown) => void>>();

// Model manager stand-in: a fake 2.4 GB download that advances 10 % every 300 ms.
const RECOMMENDED = { id: "gemma-4-e2b-it-q4-0", name: "Gemma 4 E2B (Q4_0)", file_name: "gemma-4-E2B-it-Q4_0.gguf", size: 3_041_378_400, sha256: "31d3…", url: "https://huggingface.co/…", source: "Hugging Face · unsloth", licence: "Apache-2.0", licence_url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF" };
let installed: { name: string; size: number; path: string; local: boolean } | null = null;
let download: unknown = null;
let timer = 0;
let received = 0;
const emit = (event: string, payload: unknown) => { for (const cb of mockListeners.get(event) ?? []) cb(payload); };

const day = (offset: number) => {
  const d = new Date();
  d.setDate(d.getDate() + offset);
  return todayIso(d);
};
const base = { details: null, time: null, notify_at: null, status: "open" as const, note_path: null, block_text: null, source_missing: false, user_modified: false, routine_id: null };
let tasks: Task[] = [
  { ...base, task_id: "t1", title: "Dişçi", date: day(1), time: "09:00", origin: "extracted", note_path: "daily/2026/2026-10-06.md", block_text: "Yarın 9'da dişçi var." },
  { ...base, task_id: "t2", title: "Fatura öde", date: day(-1), origin: "manual" },
  { ...base, task_id: "t3", title: "Kitap oku", date: null, origin: "manual" },
];
let routines: Routine[] = [
  {
    routine_id: "rt1", title: "Spor", days: [{ day: "mon", time: "20:00" }, { day: "wed", time: "20:00" }, { day: "fri", time: "20:00" }],
    paused: false, origin: "extracted", note_path: "daily/2026/2026-10-06.md", block_text: "Pazartesi, çarşamba, cuma 20'de spor.",
    source_missing: false, user_modified: false, week_done: 1, week_due: 3,
  },
];
let review = [
  {
    review_id: "r1", reason: "reminder without a date", title: "Annemi ara", is_action: true,
    payload_json: '{"type":"reminder","title":"Annemi ara"}', note_path: "daily/2026/2026-10-06.md",
    block_text: "Dün 7 saat uyudum.", created_at: "",
  },
];
let nextId = 10;

function listTasks(list: string): Task[] {
  const today = todayIso();
  const byDate = (a: Task, b: Task) => (a.date ?? "9999").localeCompare(b.date ?? "9999") || (a.time ?? "99").localeCompare(b.time ?? "99");
  if (list === "today") return tasks.filter((t) => t.status === "open" && t.date !== null && t.date <= today).sort(byDate);
  if (list === "upcoming") return tasks.filter((t) => t.status === "open" && (t.date === null || t.date > today)).sort(byDate);
  return tasks.filter((t) => t.status === "done");
}

type MockInput = { title: string; date?: string | null; time?: string | null; details?: string | null; remind?: boolean | null };

function addMockTask(input: MockInput, origin: Task["origin"]): Task {
  const task: Task = { ...base, task_id: `t${nextId++}`, title: input.title.trim(), date: input.date || null, time: input.time || null, details: input.details || null, origin };
  if (input.remind && task.date) task.notify_at = `${task.date}T${task.time ?? "09:00"}`; // same rule as the Rust core
  tasks = [...tasks, task];
  return task;
}

// Dev helper for the browser check: simulates the worker adding an item.
(globalThis as Record<string, unknown>).__plaMockAdd = (title: string) => {
  const task = addMockTask({ title, date: day(1) }, "extracted");
  for (const cb of mockListeners.get("items-added") ?? []) cb([{ kind: "task", id: task.task_id, title }]);
};
let vault: string | null = null;
let setupDone = false;
// The phone preview's storage (mobile_storage.rs): access not yet given.
// the browser preview plays a phone that allows neither until asked
let mockAlarms = { notifications: false, exact: false };
let mockStorage = { all_files: false, documents_dir: "/storage/emulated/0/Documents", app_dir: "/storage/emulated/0/Android/data/dev.ayberkcerit.pla/files" };
let mockLang: "tr" | "en" | null = null;
let mockTheme: ThemePref = "system";
let mockCaptureTarget: "today" | "inbox" = "today";
let mockNotesOnly = false;
let mockOnlyCharging = false;
let mockTryAnyway = false;
function mockParam(name: string): string | null {
  return new URLSearchParams(location.search).get(name);
}
let mockOtherDeviceAnswered = false;
// M5 sync (sync_cmds.rs): off, a desktop in the vault, one daily conflict copy to merge
let mockSync: import("./sync").SyncView = {
  enabled: false,
  last_sync_ms: null,
  unseen_skipped_lines: 0,
  waiting: 0,
  writer: false,
  other_devices: 1,
  conflicts: [{ note: "daily/2026-12-09.md", copy: "daily/2026-12-09.sync-conflict-20261209-101010-ABCDEF1.md" }],
};
let mockAutostart = false;
const mockPersona: { name: string; address: string; formality: "informal" | "formal" } = { name: "", address: "", formality: "informal" };
let lastBackup: string | null = null;
let mockWeekly = { enabled: true, weekday: 6, time: "20:00" };

function hash(s: string): string {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) | 0;
  return String(h);
}

function tree() {
  const dirs = new Set<string>();
  for (const p of files.keys()) {
    const parts = p.split("/");
    for (let i = 1; i < parts.length; i++) dirs.add(parts.slice(0, i).join("/"));
  }
  const entries: { path: string; name: string; is_dir: boolean; depth: number }[] = [];
  const children = (prefix: string) => {
    const depth = prefix ? prefix.split("/").length : 0;
    const under = (p: string) => (prefix ? p.startsWith(prefix + "/") : true) && p.split("/").length === depth + 1;
    const byName = (a: string, b: string) => a.toLowerCase().localeCompare(b.toLowerCase());
    for (const d of [...dirs].filter(under).sort(byName)) {
      entries.push({ path: d, name: d.split("/").pop()!, is_dir: true, depth });
      children(d);
    }
    for (const f of [...files.keys()].filter(under).sort(byName)) {
      entries.push({ path: f, name: f.split("/").pop()!, is_dir: false, depth });
    }
  };
  children("");
  return entries;
}

// Metrics stand-in for the browser check. The real merge rules and statistics live in Rust; this
// only imitates their shape with simple rules (last value per day, water summed, workouts counted).
type MockMetric = { metric_id: string; kind: string; date: string; value: number | null; unit: string | null; exercise: string | null; sets: number | null; reps: number | null; origin: string; user_modified: boolean; note_path: string | null; block_text: string | null; created_at: string };
let metricsDb: MockMetric[] = (() => {
  const out: MockMetric[] = [];
  const rec = (kind: string, offset: number, value: number | null, extra: Partial<MockMetric> = {}) =>
    out.push({ metric_id: `m${out.length}`, kind, date: day(-offset), value, unit: null, exercise: null, sets: null, reps: null, origin: offset % 3 === 0 ? "extracted" : "manual", user_modified: false, note_path: offset % 3 === 0 ? "daily/2026/2026-10-06.md" : null, block_text: offset % 3 === 0 ? "Dün 7 saat uyudum." : null, created_at: `${day(-offset)}T08:00:00+03:00`, ...extra });
  for (let i = 0; i < 40; i++) {
    if (i % 5 !== 4) rec("sleep", i, 6 + ((i * 7) % 5) / 2);
    if (i % 2 === 0) rec("weight", i, 80 - i * 0.05);
    rec("steps", i, 4000 + ((i * 1337) % 7000));
    if (i < 12) rec("water", i, 250 * (2 + (i % 4)));
    if (i % 3 === 1) rec("workout", i, null, { exercise: "şınav", sets: 3, reps: 12 });
  }
  rec("sleep", 2, 5, { origin: "extracted", created_at: `${day(-2)}T09:00:00+03:00` }); // a conflict
  out[out.length - 1].origin = "extracted";
  return out;
})();

function mockDaily(kind: string, from: string, to: string) {
  const days = new Map<string, { date: string; value: number; sets: number | null; conflict: boolean }>();
  for (const r of [...metricsDb].filter((r) => r.kind === kind && r.date >= from && r.date <= to).sort((a, b) => a.created_at.localeCompare(b.created_at))) {
    const d = days.get(r.date);
    if (kind === "water") days.set(r.date, { date: r.date, value: (d?.value ?? 0) + (r.value ?? 0), sets: null, conflict: false });
    else if (kind === "workout") days.set(r.date, { date: r.date, value: (d?.value ?? 0) + 1, sets: (d?.sets ?? 0) + (r.sets ?? 0), conflict: false });
    else days.set(r.date, { date: r.date, value: r.value ?? 0, sets: null, conflict: !!d && d.value !== r.value });
  }
  return [...days.values()].sort((a, b) => a.date.localeCompare(b.date));
}
const avg = (xs: number[]) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : null);

function mockMetrics(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case "metrics_overview":
      return ["sleep", "weight", "steps", "water", "workout"].map((kind) => {
        const values = mockDaily(kind, day(-13), day(0));
        const spark = Array.from({ length: 14 }, (_, i) => values.find((v) => v.date === day(i - 13))?.value ?? null);
        return { kind, last: values.at(-1) ?? null, average7: avg(values.filter((v) => v.date >= day(-6)).map((v) => v.value)), spark, conflicts: values.filter((v) => v.conflict).length };
      });
    case "metrics_summary": {
      const n = Number(args.days);
      const values = mockDaily(String(args.kind), day(1 - n), day(0));
      const nums = values.map((v) => v.value);
      return { kind: args.kind, days: values, average: avg(nums), min: nums.length ? Math.min(...nums) : null, max: nums.length ? Math.max(...nums) : null, trend: 0.3, weekly: [{ week_start: day(-6), average: avg(nums) ?? 0 }], conflicts: values.filter((v) => v.conflict).length };
    }
    case "metric_records": {
      const n = Number(args.days);
      return metricsDb.filter((r) => r.kind === args.kind && r.date >= day(1 - n)).sort((a, b) => b.date.localeCompare(a.date) || b.created_at.localeCompare(a.created_at));
    }
    case "metric_log":
    case "metric_edit": {
      const input = args.input as { kind: string; date: string; value: number | null; unit: string | null; exercise: string | null; sets: number | null; reps: number | null; confirmed: boolean };
      const value = input.kind === "water" && input.unit === "glass" ? (input.value ?? 0) * 250 : input.value;
      if (input.kind !== "workout" && value === null) throw "missing_value||";
      if (input.kind === "weight" && value !== null && value > 400 && !input.confirmed) throw `out_of_range|value|${value}`;
      const fields = { kind: input.kind, date: input.date, value, exercise: input.exercise, sets: input.sets, reps: input.reps };
      if (cmd === "metric_edit") {
        metricsDb = metricsDb.map((r) => (r.metric_id === args.id ? { ...r, ...fields, user_modified: true } : r));
      } else {
        metricsDb.push({ metric_id: `m${metricsDb.length + 100}`, unit: null, origin: "manual", user_modified: false, note_path: null, block_text: null, created_at: new Date().toISOString(), ...fields });
      }
      emit("metrics-changed", null);
      return "ok";
    }
    case "metric_delete":
      metricsDb = metricsDb.filter((r) => r.metric_id !== args.id);
      emit("metrics-changed", null);
      return undefined;
    case "metric_resolve": {
      const keep = metricsDb.find((r) => r.metric_id === args.keepId);
      metricsDb = metricsDb.filter((r) => !(keep && r.kind === keep.kind && r.date === keep.date && r.metric_id !== keep.metric_id && r.origin === "extracted"));
      emit("metrics-changed", null);
      return undefined;
    }
  }
  return undefined;
}

// Links and search stand-in: plain substring search over the mock files, same shapes as Rust.
function mockLinks(cmd: string, args: Record<string, unknown>): unknown {
  const title = noteName;
  const fold = (s: string) => s.toLocaleLowerCase("tr");
  switch (cmd) {
    case "search_notes": {
      const words = fold(String(args.query)).split(/\s+/).filter(Boolean);
      if (!words.length && !args.tag) return [];
      return [...files.entries()]
        .filter(([p, text]) => (!args.folder || p.startsWith(`${args.folder}/`)) && (!args.tag || fold(text).includes(`#${fold(String(args.tag))}`)) && words.every((w) => fold(text + " " + title(p)).includes(w)))
        .map(([p, text]) => {
          const line = text.split("\n").find((l) => words.some((w) => fold(l).includes(w))) ?? null;
          const snippet = words.reduce((s, w) => s.replace(new RegExp(w, "i"), (m) => `\u0002${m}\u0003`), (line ?? text).slice(0, 100));
          return { note_path: p, title: title(p), snippet, line_text: line };
        });
    }
    case "quick_open": {
      const q = fold(String(args.query));
      return [...files.keys()].filter((p) => fold(p).includes(q)).slice(0, 20).map((p) => ({ note_path: p, title: title(p), alias: null }));
    }
    case "backlinks": {
      const name = fold(title(String(args.path)));
      const out: unknown[] = [];
      for (const [p, text] of files) {
        if (p === args.path) continue;
        text.split("\n").forEach((l, i) => {
          if (fold(l).includes(`[[${name}`)) out.push({ source_path: p, source_title: title(p), line: i + 1, line_text: l });
        });
      }
      return out;
    }
    case "note_graph": {
      const paths = [...files.keys()];
      const edges = new Set<string>();
      paths.forEach((p, from) =>
        [...files.get(p)!.matchAll(/(?<!!)\[\[([^\]|#]+)/g)].forEach((m) => {
          const to = paths.findIndex((q) => fold(title(q)) === fold(m[1].trim()));
          if (to >= 0 && to !== from) edges.add(`${Math.min(from, to)},${Math.max(from, to)}`);
        }),
      );
      return { nodes: paths.map((path) => ({ path, title: title(path) })), edges: [...edges].map((e) => e.split(",").map(Number)) };
    }
    case "list_tags": {
      const counts = new Map<string, number>();
      for (const text of files.values()) for (const m of new Set(text.match(/#[\p{L}\p{N}_/-]+/gu) ?? [])) counts.set(fold(m.slice(1)), (counts.get(fold(m.slice(1))) ?? 0) + 1);
      return [...counts].sort().map(([tag, count]) => ({ tag, count }));
    }
    case "open_link": {
      const target = fold(String(args.target).split("#")[0]);
      const hit = [...files.keys()].find((p) => fold(title(p)) === target || fold(p.replace(/\.md$/i, "")) === target);
      if (hit) return { path: hit, created: false };
      const path = `inbox/${String(args.target).split("#")[0].split("/").pop()}.md`;
      files.set(path, "");
      emit("tree-changed", null);
      return { path, created: true };
    }
    case "open_memory": {
      const hit = ["memory/Durum.md", "memory/Current.md"].find((p) => files.has(p));
      if (hit) return hit;
      const [path, heading] = mockLang === "en" ? ["memory/Current.md", "Current"] : ["memory/Durum.md", "Durum"];
      files.set(path, `---
pla_generated: true
---
# ${heading}

`);
      emit("tree-changed", null);
      return path;
    }
  }
  return undefined;
}

// Tree actions stand-in: moves keys in the mock file map.
function mockTree(cmd: string, args: Record<string, unknown>): unknown {
  const join = (f: string, n: string) => (f ? `${f}/${n}` : n);
  const parent = (p: string) => p.split("/").slice(0, -1).join("/");
  const moveKeys = (from: string, to: string) => {
    for (const [p, text] of [...files]) {
      if (p === from || p.startsWith(`${from}/`)) {
        files.delete(p);
        files.set(to + p.slice(from.length), text);
      }
    }
    emit("tree-changed", null);
  };
  switch (cmd) {
    case "link_count":
      return [...files.values()].filter((t) => t.includes(`[[${String(args.path).split("/").pop()!.replace(/\.md$/i, "")}`)).length;
    case "rename_note": {
      const to = join(parent(String(args.path)), `${args.name}.md`);
      if (/[\[\]#^|\\/:*"?<>]/.test(String(args.name))) throw `bad_name|${String(args.name).match(/[\[\]#^|\\/:*"?<>]/)![0]}|`;
      if (files.has(to)) throw `exists|${to}|`;
      moveKeys(String(args.path), to);
      return to;
    }
    case "move_entry": {
      const to = join(String(args.folder), String(args.path).split("/").pop()!);
      moveKeys(String(args.path), to);
      return to;
    }
    case "rename_folder": {
      const to = join(parent(String(args.path)), String(args.name));
      moveKeys(String(args.path), to);
      return to;
    }
    case "delete_entry":
      if (["inbox", "daily", "notes"].includes(String(args.path))) throw `bad_path|${args.path}|`;
      for (const p of [...files.keys()]) if (p === args.path || p.startsWith(`${args.path}/`)) files.delete(p);
      emit("tree-changed", null);
      return undefined;
    case "create_folder": {
      const rel = join(String(args.parent), String(args.name));
      files.set(`${rel}/.keep`, "");
      emit("tree-changed", null);
      return rel;
    }
    case "list_templates":
      return ["Günlük", "Toplantı"];
    case "create_note_in": {
      const rel = join(String(args.folder), `${args.title}.md`);
      files.set(rel, args.template ? `# ${args.title}\n\n` : "");
      emit("tree-changed", null);
      return rel;
    }
    case "open_today": {
      const d = todayIso();
      const rel = `daily/${d.slice(0, 4)}/${d}.md`;
      if (!files.has(rel)) files.set(rel, `# ${d}\n\n## Yapılacaklar\n\n`);
      emit("tree-changed", null);
      return rel;
    }
  }
  return undefined;
}

// Assistant stand-in: answers in a few tokens; "hatırlat" adds a task the panel can undo. A
// statement that says "-im"/"I …" about the user is remembered after the answer, as the worker's
// memory step would, so the "Remembered" toast and its Undo can be tried.
const mockTurns: unknown[] = [];
const mockMemory: { id: string; text: string }[] = [];
const soundsPersonal = (q: string) => !q.includes("?") && (/\b(I|my)\b/i.test(q) || /(im|ım|um|üm)[.!]?$/i.test(q.trim()));
let mockStop = false;
function mockQa(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case "qa_ask": {
      const id = `t${Date.now()}`;
      const q = String(args.question);
      mockStop = false;
      const tools = /hatırlat|remind/i.test(q)
        ? [{ tool: "add_task", args: { title: "Doktor randevusu" }, ok: true, result: { task_id: "m1", title: "Doktor randevusu", date: todayIso(), time: "10:00", remind: true }, error: null, undo: { kind: "task", id: "m1" } }]
        : [];
      const words = (tools.length ? "Hatırlatıcıyı ekledim. Ayrıntılar [[Hoş geldin]] notunda." : "Notlarında bunu bulamadım.").split(/(?<= )/);
      let t = 0;
      const at = (ms: number, f: () => void) => setTimeout(f, (t += ms));
      at(150, () => emit("qa-event", { kind: "working", turn_id: id, tool: tools.length ? "add_task" : null }));
      for (const r of tools) at(300, () => emit("qa-event", { kind: "tool", turn_id: id, record: r }));
      let answer = "";
      for (const w of words)
        at(80, () => {
          if (mockStop) return;
          answer += w;
          emit("qa-event", { kind: "token", turn_id: id, text: w });
        });
      at(100, () => {
        const turn = { turn_id: id, question: q, answer, tools, created_at: new Date().toISOString(), status: mockStop ? "stopped" : "done", new_topic: Boolean(args.newTopic) };
        mockTurns.push(turn);
        emit("qa-event", { kind: "done", turn_id: id, turn, sources: tools.length ? ["Hoş geldin.md"] : [] });
        if (!mockStop && !tools.length && soundsPersonal(q)) {
          const line = { id: `mem${nextId++}`, text: q.trim() };
          mockMemory.push(line);
          setTimeout(() => emit("items-added", [{ kind: "memory", id: line.id, title: line.text }]), 600);
        }
      });
      return id;
    }
    case "qa_stop":
      mockStop = true;
      return undefined;
    case "qa_history":
      return [...mockTurns];
    case "qa_clear":
      mockTurns.length = 0;
      return undefined;
    case "qa_undo":
      return undefined;
    case "qa_save_suggestion":
      return "notes/Mock not.md";
  }
  return undefined;
}

export async function mockBackend<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const path = String(args.path ?? "");
  switch (cmd) {
    case "startup":
      return { vault_path: vault, first_run: vault === null, show_wizard: !setupDone, language: mockLang, settings_recovered: false, theme: mockTheme, error: null, inbox: vault ? "inbox" : null, folders: vault ? FOLDERS : null, vault_in_app_data: false, restore_offer: null } as T;
    case "wizard_defaults":
      return { suggested_vault: String.raw`C:\Users\ayse\OneDrive\Belgeler\PLA Vault` } as T;
    case "inspect_vault_folder": {
      // Browser check: the name picks the state ("notlar" = notes, "\\\\" = network, ".txt" = file).
      const p = String(args.path).trim();
      const state = p.startsWith("\\\\") ? "network" : !/^([A-Za-z]:[\\/]|\/)/.test(p) ? "relative" : /appdata[\\/](roaming|local)[\\/]pla([\\/]|$)/i.test(p) ? "app_data" : p.endsWith(".txt") ? "not_folder" : /notlar/i.test(p) ? "notes" : "missing";
      return { check: { state, md_files: state === "notes" ? 128 : 0, more: false }, in_onedrive: /onedrive/i.test(p) } as T;
    }
    case "setup_vault":
      if (String(args.path).includes("Program Files")) throw `not_writable|${args.path}|Erişim engellendi. (os error 5)`;
      vault = String(args.path).trim();
      return vaultInfo(vault) as T;
    case "mobile_storage_status":
      return mockStorage as T;
    case "mobile_request_all_files":
      mockStorage = { ...mockStorage, all_files: true };
      return mockStorage as T;
    case "mobile_take_captures":
      return [] as T;
    case "mobile_show_keyboard":
      return undefined as T;
    case "share_capture":
      return "daily/2026/2026-12-10.md" as T;
    case "mobile_storage_lost":
      return null as T;
    case "rescan_on_resume":
      return 0 as T;
    case "mobile_setup_vault": {
      const base = args.mode === "device" ? mockStorage.documents_dir : mockStorage.app_dir;
      vault = `${base}/${String(args.name).trim() || "PLA Vault"}`;
      return vaultInfo(vault) as T;
    }
    case "set_language":
      mockLang = args.lang as "tr" | "en";
      return undefined as T;
    case "metrics_overview":
    case "metrics_summary":
    case "metric_records":
    case "metric_log":
    case "metric_edit":
    case "metric_delete":
    case "metric_resolve":
      return mockMetrics(cmd, args) as T;
    case "search_notes":
    case "quick_open":
    case "backlinks":
    case "list_tags":
    case "note_graph":
    case "open_link":
    case "open_memory":
      return mockLinks(cmd, args) as T;
    case "qa_ask":
    case "qa_stop":
    case "qa_history":
    case "qa_clear":
    case "qa_undo":
    case "qa_save_suggestion":
      return mockQa(cmd, args) as T;
    case "note_meta": {
      const text = String(args.text);
      const m = /^---\n([\s\S]*?)\n---/.exec(text);
      if (!m) return { state: "none", tags: [], aliases: [], lines: 0 } as T;
      const list = (key: string) => (new RegExp(`^${key}:\\s*\\[(.*)\\]`, "m").exec(m[1])?.[1] ?? "").split(",").map((s) => s.trim()).filter(Boolean);
      const invalid = m[1].includes("[") && !m[1].includes("]");
      return { state: invalid ? "invalid" : "ok", tags: list("tags"), aliases: list("aliases"), lines: m[0].split("\n").length } as T;
    }
    case "image_bytes":
      throw `missing|${args.target}|`;
    case "import_pdf": {
      const base = String(args.name ?? "PDF").replace(/\.pdf$/i, "");
      return { pdf: `attachments/${base}.pdf`, note: `sources/${base}.md`, pages: 3, chars: 4200 } as T;
    }
    case "save_clipboard_image":
    case "save_image":
      return { path: `attachments/${args.name ?? "Pasted image"}`, embed: String(args.name ?? "Pasted image.png") } as T;
    case "link_count":
    case "rename_note":
    case "move_entry":
    case "rename_folder":
    case "delete_entry":
    case "create_folder":
    case "list_templates":
    case "create_note_in":
    case "open_today":
      return mockTree(cmd, args) as T;
    case "settings_get":
      return { language: mockLang, theme: mockTheme, autostart: mockAutostart, paused: false, vault_path: vault, persona: { ...mockPersona }, capture_target: mockCaptureTarget, notes_only: mockNotesOnly, model_only_while_charging: mockOnlyCharging, ai_try_anyway: mockTryAnyway } as T;
    case "settings_set":
      if (args.key === "language") mockLang = args.value as "tr" | "en" | null;
      else if (args.key === "theme") mockTheme = args.value as ThemePref;
      else if (args.key === "assistant_name") mockPersona.name = String(args.value).trim().slice(0, 40);
      else if (args.key === "user_address") mockPersona.address = String(args.value).trim().slice(0, 40);
      else if (args.key === "formality") mockPersona.formality = args.value as "informal" | "formal";
      else if (args.key === "capture_target") mockCaptureTarget = args.value as "today" | "inbox";
      else if (args.key === "notes_only") [mockNotesOnly, mockOtherDeviceAnswered] = [Boolean(args.value), true];
      else if (args.key === "model_only_while_charging") mockOnlyCharging = Boolean(args.value);
      else if (args.key === "ai_try_anyway") mockTryAnyway = Boolean(args.value);
      return { language: mockLang, theme: mockTheme, autostart: mockAutostart, paused: false, vault_path: vault, persona: { ...mockPersona }, capture_target: mockCaptureTarget, notes_only: mockNotesOnly, model_only_while_charging: mockOnlyCharging, ai_try_anyway: mockTryAnyway } as T;
    case "alarm_status":
      return mockAlarms as T;
    case "request_notification_permission":
      mockAlarms = { ...mockAlarms, notifications: true };
      return mockAlarms as T;
    case "open_exact_alarm_settings":
      mockAlarms = { ...mockAlarms, exact: true };
      return mockAlarms as T;
    case "other_devices":
      // the browser preview shows the warning once: a desktop that uses the same vault
      return (vault && !mockOtherDeviceAnswered
        ? [{ device_id: "0123456789abcdef0123456789abcdef", name: "MASAUSTU", platform: "windows", last_seen: "2026-12-09T22:00:00+03:00" }]
        : []) as T;
    case "sync_status":
      return mockSync as T;
    case "sync_set":
      mockSync = { ...mockSync, enabled: Boolean(args.enabled), last_sync_ms: args.enabled ? Date.now() : mockSync.last_sync_ms };
      if (args.enabled) mockOtherDeviceAnswered = true;
      return mockSync as T;
    case "sync_skipped_seen":
      mockSync = { ...mockSync, unseen_skipped_lines: 0 };
      return mockSync as T;
    case "sync_merge_conflict":
      mockSync = { ...mockSync, conflicts: mockSync.conflicts.filter((c) => c.copy !== args.copy) };
      return mockSync as T;
    case "set_autostart":
      mockAutostart = Boolean(args.enabled);
      emit("autostart-changed", mockAutostart);
      return undefined as T;
    case "send_test_notification":
      return undefined as T;
    case "notification_status":
      return mockAlarms.notifications as T;
    case "model_remove":
      installed = null;
      emit("model-removed", null);
      emit("worker-status", mockWorkerStatus());
      return undefined as T;
    case "backup_now":
      setTimeout(() => {
        lastBackup = new Date().toISOString();
        emit("backup-changed", null);
      }, 600);
      return undefined as T;
    case "backup_status":
      return { job: { last_success_at: lastBackup, last_attempt_at: lastBackup, last_error: null }, backups: lastBackup ? ["pla-2026-10-05.db"] : [] } as T;
    case "weekly_report_settings":
      return { schedule: mockWeekly, job: { last_success_at: "2026-10-04T20:03:00+03:00", last_attempt_at: "2026-10-04T20:03:00+03:00", last_error: null } } as T;
    case "set_weekly_report":
      mockWeekly = args.schedule as typeof mockWeekly;
      return undefined as T;
    case "export_data":
      return [`${args.dir}/PLA-gorevler.csv`, `${args.dir}/PLA-olcumler.csv`] as T;
    case "open_place":
      return undefined as T;
    case "about_info":
      return { version: "0.1.0", model: installed?.name ?? null, model_licence: installed ? "Apache-2.0" : null, components: [{ name: "llama.cpp", licence: "MIT", url: "https://github.com/ggml-org/llama.cpp" }, { name: "Svelte", licence: "MIT", url: "https://svelte.dev" }] } as T;
    case "finish_setup":
      setupDone = true;
      return undefined as T;
    case "open_vault":
      vault = path;
      return vaultInfo(vault) as T;
    case "list_tree":
      return tree() as T;
    case "read_note": {
      const text = files.get(path) ?? "";
      return { text, hash: hash(text), read_only: false } as T;
    }
    case "save_note": {
      const text = String(args.text);
      files.set(path, text);
      return { kind: "saved", hash: hash(text) } as T;
    }
    case "save_copy": {
      const copy = path.replace(/\.md$/i, " (conflict).md");
      files.set(copy, String(args.text));
      return copy as T;
    }
    case "create_note": {
      const rel = `${args.folder}/${args.title}.md`;
      files.set(rel, "");
      return rel as T;
    }
    case "queue_note":
      return undefined as T;
    case "vault_info":
      return vaultInfo(vault) as T;
    case "worker_status":
      return mockWorkerStatus() as T;
    case "list_tasks":
      return listTasks(String(args.list)) as T;
    case "add_task":
      return addMockTask(args.input as MockInput, "manual").task_id as T;
    case "edit_task": {
      const input = args.input as MockInput;
      tasks = tasks.map((t) =>
        t.task_id !== args.id
          ? t
          : {
              ...t,
              title: input.title,
              date: input.date || null,
              time: input.time || null,
              details: input.details || null,
              // the Rust rule: `remind` switches the reminder on or off, a missing one keeps it
              notify_at: (input.remind ?? t.notify_at !== null) && input.date ? `${input.date}T${input.time || "09:00"}` : null,
              user_modified: true,
            },
      );
      return undefined as T;
    }
    case "set_task_done":
      tasks = tasks.map((t) => (t.task_id === args.id ? { ...t, status: args.done ? "done" : "open", user_modified: true } : t));
      return undefined as T;
    case "list_routines":
      return routines as T;
    case "edit_routine": {
      const input = args.input as { title: string; days: Routine["days"] };
      if (!input.title.trim()) throw "bad_title||";
      if (!input.days.length) throw "no_days||";
      routines = routines.map((r) => (r.routine_id === args.id ? { ...r, title: input.title.trim(), days: input.days, user_modified: true } : r));
      return undefined as T;
    }
    case "set_routine_paused":
      routines = routines.map((r) => (r.routine_id === args.id ? { ...r, paused: Boolean(args.paused) } : r));
      return undefined as T;
    case "delete_routine":
      routines = routines.filter((r) => r.routine_id !== args.id);
      return undefined as T;
    case "undo_item":
      if (args.kind === "memory") {
        const at = mockMemory.findIndex((m) => m.id === args.id);
        if (at >= 0) mockMemory.splice(at, 1);
        return undefined as T;
      }
      if (args.kind === "routine") {
        routines = routines.filter((r) => r.routine_id !== args.id);
        return undefined as T;
      }
      tasks = tasks.filter((t) => t.task_id !== args.id);
      return undefined as T;
    case "delete_task":
      tasks = tasks.filter((t) => t.task_id !== args.id);
      return undefined as T;
    case "list_review":
      return review as T;
    case "accept_review":
      review = review.filter((r) => r.review_id !== args.id);
      return addMockTask(args.input as MockInput, "extracted").task_id as T;
    case "reject_review":
      review = review.filter((r) => r.review_id !== args.id);
      return undefined as T;
    case "reminder_done":
      tasks = tasks.map((t) => (t.task_id === args.id ? { ...t, status: "done" } : t));
      return undefined as T;
    case "reminder_snooze":
      pending.due = pending.due.filter((r) => r.task_id !== args.id);
      pending.missed = pending.missed.filter((r) => r.task_id !== args.id);
      return undefined as T;
    case "hide_to_tray":
    case "user_active":
      return undefined as T;
    case "pending_reminders": {
      const open = (r: { task_id: string }) => !tasks.some((t) => t.task_id === r.task_id && t.status === "done");
      pending = { due: pending.due.filter(open), missed: pending.missed.filter(open) };
      return { due: [...pending.due], missed: [...pending.missed] } as T;
    }
    case "dismiss_missed":
      pending.missed = [];
      return undefined as T;
    case "open_mail":
      window.open(String(args.url), "_blank");
      return true as T;
    case "runtime_foreground":
      return undefined as T;
    case "set_paused":
      for (const cb of mockListeners.get("paused-changed") ?? []) cb(Boolean(args.paused));
      return undefined as T;
    case "day_summary":
      return (/daily\/\d{4}\/\d{4}-\d{2}-\d{2}\.md$/.test(String(args.path))
        ? { date: "2026-10-06", past: true, summary: { date: "2026-10-06", text: "- Asistan paneli bitti [[PLA]]\n- Akşam spor [[2026-10-06]]", sources: [String(args.path)], generated_at: new Date().toISOString(), stale: false } }
        : null) as T;
    case "summary_regenerate":
      return undefined as T;
    case "memory_status":
      // on a phone only class A searches by meaning (memory_cmds::semantic_allowed)
      return { available: mockParam("shell") !== "mobile" || (mockParam("device") ?? "a") === "a", installed: false, entry: { id: "embeddinggemma-300m-q8", name: "EmbeddingGemma 300M (Q8_0)", file_name: "embeddinggemma-300M-Q8_0.gguf", size: 333590944, sha256: "", url: "", source: "Hugging Face · ggml-org", licence: "Gemma Terms of Use", licence_url: "https://ai.google.dev/gemma/terms" }, download: null, pending: 0, total: 0 } as T;
    case "memory_download_start":
      if (mockParam("net") === "cell" && !args.confirmedMetered) throw "metered||";
      return undefined as T;
    case "memory_download_pause":
      return undefined as T;
    case "model_status":
      // `?device=b|c`, `?net=cell|off`, `?free=<bytes>`: the phone's setup steps in a browser (Task 3.2)
      return { installed, recommended: RECOMMENDED, download, models_dir: "C:/Users/me/AppData/Local/PLA/models", device_class: mockParam("device") ?? "a", free_bytes: Number(mockParam("free") ?? 64 * 1024 ** 3), search_bytes: (mockParam("device") ?? "a") === "a" ? 333590944 : 0 } as T;
    case "network_status":
      return { connected: mockParam("net") !== "off", metered: mockParam("net") === "cell" } as T;
    case "model_download_start":
      if (mockParam("net") === "cell" && !args?.confirmedMetered) throw new Error("metered||");
      clearInterval(timer);
      timer = window.setInterval(() => {
        received = Math.min(RECOMMENDED.size, received + RECOMMENDED.size / 10);
        download = { state: "running", progress: { received, total: RECOMMENDED.size, bytes_per_sec: 8_703_180, eta_secs: Math.round((RECOMMENDED.size - received) / 8_703_180) } };
        emit("model-download", download);
        if (received >= RECOMMENDED.size) {
          clearInterval(timer);
          download = { state: "done", path: "C:/Users/me/AppData/Local/PLA/models/gemma-4-E2B-it-Q4_0.gguf" };
          emit("model-download", download);
          installed = { name: RECOMMENDED.name, size: RECOMMENDED.size, path: "C:/…/gemma-4-E2B-it-Q4_0.gguf", local: false };
          emit("model-changed", installed);
          emit("worker-status", mockWorkerStatus());
        }
      }, 300);
      return undefined as T;
    case "model_download_pause":
      clearInterval(timer);
      download = { state: "paused", received, total: RECOMMENDED.size, metered: false };
      emit("model-download", download);
      return undefined as T;
    case "model_scan":
      // Browser check: what the wizard lists when Ollama and LM Studio already have models
      return (installed ? [] : [
        { path: String.raw`C:\Users\ayse\.ollama\models\blobs\sha256-${"a".repeat(64)}`, name: "gemma3:4b", source: "ollama", size: 3_338_801_804, architecture: "gemma3", size_label: "4.3B", recommended: false },
        { path: String.raw`C:\Users\ayse\.lmstudio\models\lmstudio-community\Qwen2.5-7B-Instruct-GGUF\Qwen2.5-7B-Instruct-Q4_K_M.gguf`, name: "Qwen2.5 7B Instruct", source: "lm_studio", size: 4_683_073_184, architecture: "qwen2", size_label: "7.6B", recommended: false },
      ]) as T;
    case "model_use_local": {
      const path = String(args.path);
      if (!/\.gguf$|[\\/]blobs[\\/]sha256-/i.test(path)) throw new Error("not_gguf||");
      const scanned = (await mockBackend<{ path: string; name: string }[]>("model_scan", {})).find((f) => f.path === path);
      installed = { name: scanned?.name ?? path.split(/[\\/]/).pop() ?? path, size: 2_536_786_016, path, local: true };
      emit("model-changed", installed);
      emit("worker-status", mockWorkerStatus());
      return installed as T;
    }
    default:
      throw new Error(`mock: unknown command ${cmd}`);
  }
}

/** The worker's status as the status bar and the assistant panel read it: a model once one is set up. */
function mockWorkerStatus() {
  return { queued: 0, model: installed ? "off" : "not_installed", busy: false, last_error: null, added: 0, paused: false };
}

// Dev helpers for the browser check: simulate the scheduler.
type MockReminder = { task_id: string; title: string; notify_at: string };
let pending: { due: MockReminder[]; missed: MockReminder[] } = { due: [], missed: [] };
(globalThis as Record<string, unknown>).__plaMockDue = (title: string) => {
  const r = { task_id: "t1", title, notify_at: "2026-10-06T09:00" };
  pending.due = [...pending.due.filter((x) => x.task_id !== r.task_id), r];
  for (const cb of mockListeners.get("reminder-due") ?? []) cb(r);
};
(globalThis as Record<string, unknown>).__plaMockMissed = () => {
  const list = [
    { task_id: "t2", title: "Fatura öde", notify_at: "2026-10-05T09:00" },
    { task_id: "t3", title: "Kitap oku", notify_at: "2026-10-05T20:00" },
  ];
  pending.missed = list;
  for (const cb of mockListeners.get("missed-reminders") ?? []) cb(list);
};
(globalThis as Record<string, unknown>).__plaMockFail = (kind: string) => { clearInterval(timer); download = { state: "failed", failure: { kind, needed: 6_700_000_000, available: 4_400_000_000, status: 503, detail: kind }, received, total: RECOMMENDED.size }; emit("model-download", download); };
