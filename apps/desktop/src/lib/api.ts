import type { SyncView } from "./sync";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { mockBackend, mockListeners } from "./mock";
import type { FolderReport } from "./wizard";
import type { StorageMode, StorageStatus } from "./storageChoice";
import type { Capture } from "./captures";
import type { JobStatus, RestoreOffer } from "./settings";
import type { Folders } from "./tree";
import type { DayValue, MetricKind } from "./metrics";

export interface TaskInput { title: string; details?: string | null; date?: string | null; time?: string | null; remind?: boolean | null }
export interface ReviewItem {
  review_id: string;
  reason: string;
  title: string | null;
  is_action: boolean;
  payload_json: string;
  note_path: string | null;
  block_text: string | null;
  created_at: string;
}
/** `memory`: a line the assistant wrote to the memory files from the chat. */
export interface AddedItem { kind: "task" | "metric" | "routine" | "memory"; id: string; title: string }
/** `restore_offer`: a backup to offer before the vault is used (FR-BKP-004/008, FR-LOG-007). */
export interface VaultInfo { path: string; inbox: string; folders: Folders; restore_offer: RestoreOffer | null }
export type { Task } from "./tasks";
export type { Routine, RoutineDay, RoutineInput } from "./routines";
import type { Routine, RoutineInput } from "./routines";
import type { Task, TaskList } from "./tasks";
import type { AlarmStatus } from "./alarmPermission";
import type { ThemePref } from "../theme/mode";

export interface TreeEntry { path: string; name: string; is_dir: boolean; depth: number }
export interface NoteFile { text: string; hash: string; read_only: boolean }
export type SaveResult = { kind: "saved"; hash: string } | { kind: "conflict"; current_hash: string } | { kind: "missing" };
export interface StartupInfo {
  vault_path: string | null;
  first_run: boolean;
  /** FR-SET-001: show the first-run wizard. */
  show_wizard: boolean;
  /** The language chosen in the wizard; null = follow the OS. */
  language: "tr" | "en" | null;
  settings_recovered: boolean;
  theme: ThemePref;
  error: string | null;
  inbox: string | null;
  folders: Folders | null;
  /** The vault lies in PLA's own data folders, which uninstalling may delete (NFR-SEC-010). */
  vault_in_app_data: boolean;
  restore_offer: RestoreOffer | null;
}
export interface WorkerStatus {
  queued: number;
  model: "not_installed" | "off" | "starting" | "running" | "failed";
  busy: boolean;
  last_error: string | null;
  added: number;
  paused: boolean;
}

export interface DueReminder { task_id: string; title: string; notify_at: string }
export interface CatalogEntry { id: string; name: string; file_name: string; size: number; sha256: string; url: string; source: string; licence: string; licence_url: string }
export interface InstalledModel { name: string; size: number; path: string; local: boolean }
export interface Progress { received: number; total: number; bytes_per_sec: number; eta_secs: number | null }
export interface Failure { kind: string; needed: number | null; available: number | null; status: number | null; detail: string }
export type DownloadState =
  | { state: "running"; progress: Progress }
  /** `metered`: paused because the phone left Wi-Fi (MOB-MDL-003); going on needs the user's yes. */
  | { state: "paused"; received: number; total: number; metered: boolean }
  | { state: "failed"; failure: Failure; received: number; total: number }
  | { state: "done"; path: string };
/** FR-MDL-008: a language model another tool (or an earlier PLA) left on this PC. */
export interface FoundModel { path: string; name: string; source: "pla" | "ollama" | "lm_studio" | "hugging_face" | "gpt4_all" | "jan" | "llama_cpp"; size: number; architecture: string | null; size_label: string | null; recommended: boolean }
/** `device_class`: the mobile spec's §2.3 class (MOB-MDL-001); desktops are always "a". */
export type DeviceClass = "a" | "b" | "c";
export interface ModelStatus { installed: InstalledModel | null; recommended: CatalogEntry; download: DownloadState | null; models_dir: string | null; device_class: DeviceClass; free_bytes: number | null; search_bytes: number }
export interface WizardDefaults { suggested_vault: string | null }
/** The assistant's name ("" = PLA), what it calls the user ("" = nothing particular), sen or siz. */
export interface Persona { name: string; address: string; formality: "informal" | "formal" }
export type PersonaKey = "assistant_name" | "user_address" | "formality";
export interface SettingsView { language: "tr" | "en" | null; theme: ThemePref; autostart: boolean; paused: boolean; vault_path: string | null; persona: Persona; capture_target: CaptureTarget; notes_only: boolean; model_only_while_charging: boolean; ai_try_anyway: boolean }
export type CaptureTarget = "today" | "inbox";
/** Another PLA device's heartbeat; a device known only by its sync folder has empty fields. */
export interface OtherDevice { device_id: string; name: string; platform: string; last_seen: string }
export interface BackupStatus { job: JobStatus; backups: string[] }
/** FR-SCH-016: 0 = Monday … 6 = Sunday; time "HH:MM". */
export interface WeeklySchedule { enabled: boolean; weekday: number; time: string }
export interface WeeklyReportView { schedule: WeeklySchedule; job: JobStatus }
export interface Component { name: string; licence: string; url: string }
export interface About { version: string; model: string | null; model_licence: string | null; components: Component[] }
export type PlaceKind = "vault" | "backups" | "app_data" | "local_data" | "model_folder" | "notification_settings";
export interface MetricRecord {
  metric_id: string;
  kind: MetricKind;
  date: string;
  value: number | null;
  unit: string | null;
  exercise: string | null;
  sets: number | null;
  reps: number | null;
  origin: "manual" | "extracted" | "assistant";
  user_modified: boolean;
  note_path: string | null;
  block_text: string | null;
  source_missing: boolean;
  created_at: string;
}
export interface Summary {
  kind: MetricKind;
  days: DayValue[];
  average: number | null;
  min: number | null;
  max: number | null;
  trend: number | null;
  weekly: { week_start: string; average: number }[];
  conflicts: number;
}
export interface MetricCard { kind: MetricKind; last: DayValue | null; average7: number | null; spark: (number | null)[]; conflicts: number }
export type MetricUnit = "h" | "min" | "ml" | "l" | "glass" | "count" | "kg" | "lb";
export interface MetricInput {
  kind: MetricKind;
  date: string;
  value: number | null;
  unit: MetricUnit | null;
  exercise: string | null;
  sets: number | null;
  reps: number | null;
  confirmed: boolean;
}
export interface SearchHit { note_path: string; title: string; snippet: string; line_text: string | null; similar?: boolean }
export interface QuickHit { note_path: string; title: string; alias: string | null; similar?: boolean }
export interface Backlink { source_path: string; source_title: string; line: number; line_text: string }
/** Every note and the links between them; an edge is a pair of indexes into `nodes`. */
export interface NoteGraph { nodes: { path: string; title: string }[]; edges: [number, number][] }
export interface TagCount { tag: string; count: number }
/** FR-EDT-006/007: the open note's frontmatter, `lines` with both fences. */
export interface FrontMatter { state: "none" | "ok" | "invalid"; tags: string[]; aliases: string[]; lines: number }
export interface SavedImage { path: string; embed: string }
/** FR-MEM-003/004: the embedding model and how far the notes are embedded. */
export interface MemoryStatus { available: boolean; installed: boolean; entry: CatalogEntry; download: DownloadState | null; pending: number; total: number }
export interface MemoryProgress { pending: number; total: number }
/** FR-MEM-006: a day's summary (cache only). */
export interface DaySummary { date: string; text: string; sources: string[]; generated_at: string; stale: boolean }
/** A daily note's day: `past` days can be summarised; `summary` once one exists. */
export interface DayInfo { date: string; past: boolean; summary: DaySummary | null }
export interface SummaryChanged { date: string; error: "no_model" | "busy" | "no_notes" | "model" | null }
import type { QaEvent, QaTurn } from "./qa";
/** Where an imported PDF went (vault-relative). */
export interface ImportedPdf { pdf: string; note: string; pages: number; chars: number }
export interface PendingReminders { due: DueReminder[]; missed: DueReminder[] }

/** Inside the Tauri window; false in a plain browser (Vite dev server), where a mock backend answers. */
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return inTauri ? invoke<T>(cmd, args) : mockBackend<T>(cmd, args ?? {});
}

function on<T>(event: string, cb: (payload: T) => void): Promise<UnlistenFn> {
  if (inTauri) return listen<T>(event, (e) => cb(e.payload));
  const entry = cb as (payload: unknown) => void;
  mockListeners.set(event, [...(mockListeners.get(event) ?? []), entry]);
  return Promise.resolve(() => mockListeners.set(event, (mockListeners.get(event) ?? []).filter((f) => f !== entry)));
}

export const api = {
  startup: () => call<StartupInfo>("startup"),
  openVault: (path: string) => call<VaultInfo>("open_vault", { path }),
  wizardDefaults: () => call<WizardDefaults>("wizard_defaults"),
  inspectVaultFolder: (path: string) => call<FolderReport>("inspect_vault_folder", { path }),
  /** Errors are `<code>|<path>|<reason>` (see `setupError`). */
  setupVault: (path: string, lang: string) => call<VaultInfo>("setup_vault", { path, lang }),
  /** The phone's storage (mobile_storage.rs). Android only; the browser preview mocks it. */
  storageStatus: () => call<StorageStatus>("mobile_storage_status"),
  requestAllFiles: () => call<StorageStatus>("mobile_request_all_files"),
  mobileSetupVault: (mode: StorageMode, name: string, lang: string) => call<VaultInfo>("mobile_setup_vault", { mode, name, lang }),
  /** MOB-CAP-001…003: shares and shortcuts that arrived since the last call (capture_cmds.rs). */
  takeCaptures: () => call<Capture[]>("mobile_take_captures"),
  /** The keyboard for the text that has the cursor, also on a page nobody has touched yet. */
  showKeyboard: () => call<void>("mobile_show_keyboard"),
  /** Adds the shared text to today's note (or the inbox's); returns the note's path. */
  shareCapture: (text: string, sourceApp: string | null, lang: string) => call<string>("share_capture", { text, sourceApp, lang }),
  /** MOB-VLT-007: the `storage_lost|…` error when the vault at `path` lost its storage, else null. */
  mobileStorageLost: (path: string) => call<string | null>("mobile_storage_lost", { path }),
  /** MOB-VLT-008: rescans after PLA comes back; how many notes went to the queue. */
  rescanOnResume: () => call<number>("rescan_on_resume"),
  setLanguage: (lang: string) => call<void>("set_language", { lang }),
  finishSetup: () => call<void>("finish_setup"),
  /** FR-QA-003: starts an answer; its progress comes as `qa-event`s with the returned turn id. */
  qaAsk: (question: string, newTopic: boolean) => call<string>("qa_ask", { question, newTopic }),
  qaWarm: () => call<void>("qa_warm"),
  qaStop: () => call<void>("qa_stop"),
  qaHistory: () => call<QaTurn[]>("qa_history"),
  qaClear: () => call<void>("qa_clear"),
  qaUndo: (turnId: string, index: number) => call<void>("qa_undo", { turnId, index }),
  qaSaveSuggestion: (turnId: string, index: number) => call<string>("qa_save_suggestion", { turnId, index }),
  onQaEvent: (cb: (e: QaEvent) => void) => on<QaEvent>("qa-event", cb),
  daySummary: (path: string) => call<DayInfo | null>("day_summary", { path }),
  summaryRegenerate: (path: string) => call<void>("summary_regenerate", { path }),
  onSummaryChanged: (cb: (e: SummaryChanged) => void) => on<SummaryChanged>("summary-changed", cb),
  memoryStatus: () => call<MemoryStatus>("memory_status"),
  memoryDownloadStart: (confirmedMetered = false) => call<void>("memory_download_start", { confirmedMetered }),
  memoryDownloadPause: () => call<void>("memory_download_pause"),
  onMemoryDownload: (cb: (s: DownloadState) => void) => on<DownloadState>("memory-download", cb),
  onMemoryProgress: (cb: (p: MemoryProgress) => void) => on<MemoryProgress>("memory-progress", cb),
  onMemoryChanged: (cb: () => void) => on<null>("memory-changed", () => cb()),
  noteMeta: (text: string) => call<FrontMatter>("note_meta", { text }),
  /** FR-EDT-016: the image bytes; rejects `missing|<target>|` when the vault has no such image. */
  imageBytes: (target: string) => (inTauri ? invoke<ArrayBuffer>("image_bytes", { target }) : mockBackend<ArrayBuffer>("image_bytes", { target })),
  /** FR-EDT-017: the bytes go as the raw body, a dropped file's name in a header. */
  saveImage: (bytes: Uint8Array, name: string | null) =>
    inTauri
      ? invoke<SavedImage>("save_image", bytes, { headers: name ? { "x-name": encodeURIComponent(name) } : {} })
      : mockBackend<SavedImage>("save_image", { name }),
  /** Linux only: the picture on the desktop's clipboard, which the page cannot read there. */
  saveClipboardImage: () => call<SavedImage>("save_clipboard_image", {}),
  /** A PDF for the notes: into attachments/, its text into sources/ (same raw-body form as `saveImage`). */
  importPdf: (bytes: Uint8Array, name: string) =>
    inTauri
      ? invoke<ImportedPdf>("import_pdf", bytes, { headers: { "x-name": encodeURIComponent(name) } })
      : mockBackend<ImportedPdf>("import_pdf", { name }),
  linkCount: (path: string) => call<number>("link_count", { path }),
  renameNote: (path: string, name: string, updateLinks: boolean) => call<string>("rename_note", { path, name, updateLinks }),
  moveEntry: (path: string, folder: string) => call<string>("move_entry", { path, folder }),
  renameFolder: (path: string, name: string) => call<string>("rename_folder", { path, name }),
  deleteEntry: (path: string) => call<void>("delete_entry", { path }),
  createFolder: (parent: string, name: string) => call<string>("create_folder", { parent, name }),
  listTemplates: () => call<string[]>("list_templates"),
  createNoteIn: (folder: string, title: string, template: string | null) => call<string>("create_note_in", { folder, title, template }),
  openToday: (lang: string) => call<string>("open_today", { lang }),
  searchNotes: (query: string, folder: string | null, tag: string | null) => call<SearchHit[]>("search_notes", { query, folder, tag }),
  quickOpen: (query: string) => call<QuickHit[]>("quick_open", { query }),
  backlinks: (path: string) => call<Backlink[]>("backlinks", { path }),
  listTags: () => call<TagCount[]>("list_tags"),
  noteGraph: () => call<NoteGraph>("note_graph"),
  /** Resolves a wikilink; a missing target is created in the inbox (FR-EDT-009). */
  /** `from`: the note the link is in, which picks among notes of one name. */
  openLink: (target: string, from: string | null) => call<{ path: string; created: boolean }>("open_link", { target, from }),
  /** The memory's `Durum` file, created as an empty skeleton when missing. */
  openMemory: () => call<string>("open_memory"),
  onIndexChanged: (cb: () => void) => on<unknown>("index-changed", () => cb()),
  metricsOverview: () => call<MetricCard[]>("metrics_overview"),
  metricsSummary: (kind: MetricKind, days: number) => call<Summary>("metrics_summary", { kind, days }),
  metricRecords: (kind: MetricKind, days: number) => call<MetricRecord[]>("metric_records", { kind, days }),
  /** Errors are codes, e.g. `out_of_range|value|450` (see `metricError`). */
  metricLog: (input: MetricInput) => call<string>("metric_log", { input }),
  metricEdit: (id: string, input: MetricInput) => call<void>("metric_edit", { id, input }),
  metricDelete: (id: string) => call<void>("metric_delete", { id }),
  metricResolve: (keepId: string) => call<void>("metric_resolve", { keepId }),
  onMetricsChanged: (cb: () => void) => on<unknown>("metrics-changed", () => cb()),
  onOpenQuickMetric: (cb: () => void) => on<unknown>("open-quick-metric", () => cb()),
  settingsGet: () => call<SettingsView>("settings_get"),
  /** Applies at once; errors are `invalid_setting|<key>|<value>`. */
  settingsSet: (key: "language" | "theme" | "capture_target" | PersonaKey, value: string | null) => call<SettingsView>("settings_set", { key, value }),
  /** MOB-VLT-006: "notes only" on this device; either answer ends the other-device warning. */
  setNotesOnly: (on: boolean) => call<SettingsView>("settings_set", { key: "notes_only", value: on }),
  /** MOB-BG-005 (phone): the model runs only while charging. */
  setOnlyWhileCharging: (on: boolean) => call<SettingsView>("settings_set", { key: "model_only_while_charging", value: on }),
  setTryAnyway: (on: boolean) => call<SettingsView>("settings_set", { key: "ai_try_anyway", value: on }),
  /** MOB-VLT-006: other PLA devices using the open vault; empty once the warning was answered. */
  otherDevices: () => call<OtherDevice[]>("other_devices"),
  /** M5: sync of this vault with the other PLA devices (sync_cmds.rs). */
  syncStatus: () => call<SyncView>("sync_status"),
  syncSet: (enabled: boolean) => call<SyncView>("sync_set", { enabled }),
  syncSkippedSeen: () => call<SyncView>("sync_skipped_seen"),
  syncMergeConflict: (copy: string) => call<SyncView>("sync_merge_conflict", { copy }),
  /** MOB-NTF-005, -006: the phone's reminder permissions (alarm_cmds.rs); always allowed off Android. */
  alarmStatus: () => call<AlarmStatus>("alarm_status"),
  requestNotifications: () => call<AlarmStatus>("request_notification_permission"),
  openExactAlarmSettings: () => call<AlarmStatus>("open_exact_alarm_settings"),
  setAutostart: (enabled: boolean) => call<void>("set_autostart", { enabled }),
  sendTestNotification: () => call<void>("send_test_notification"),
  notificationStatus: () => call<boolean>("notification_status"),
  modelRemove: () => call<void>("model_remove"),
  backupNow: () => call<void>("backup_now"),
  backupList: () => call<string[]>("backup_list"),
  restoreBackup: (name: string) => call<void>("restore_backup", { name }),
  keepEmpty: () => call<void>("keep_empty"),
  backupStatus: () => call<BackupStatus>("backup_status"),
  weeklyReportSettings: () => call<WeeklyReportView>("weekly_report_settings"),
  setWeeklyReport: (schedule: WeeklySchedule) => call<void>("set_weekly_report", { schedule }),
  /** A notification asked for a note (the weekly report): its path, in the vault it belongs to. */
  onOpenNote: (cb: (note: { path: string; vault: string }) => void) => on<{ path: string; vault: string }>("open-note", cb),
  exportData: (dir: string, lang: string) => call<string[]>("export_data", { dir, lang }),
  openPlace: (kind: PlaceKind) => call<void>("open_place", { kind }),
  aboutInfo: () => call<About>("about_info"),
  onOpenSettings: (cb: () => void) => on<unknown>("open-settings", () => cb()),
  onAutostartChanged: (cb: (on: boolean) => void) => on<boolean>("autostart-changed", cb),
  onBackupChanged: (cb: () => void) => on<unknown>("backup-changed", () => cb()),
  onModelRemoved: (cb: () => void) => on<unknown>("model-removed", () => cb()),
  listTree: () => call<TreeEntry[]>("list_tree"),
  readNote: (path: string) => call<NoteFile>("read_note", { path }),
  saveNote: (path: string, text: string, expectedHash: string | null) =>
    call<SaveResult>("save_note", { path, text, expectedHash }),
  saveCopy: (path: string, text: string) => call<string>("save_copy", { path, text }),
  createNote: (folder: string, title: string) => call<string>("create_note", { folder, title }),
  queueNote: (path: string) => call<void>("queue_note", { path }),
  onStatus: (cb: (s: WorkerStatus) => void) => on<WorkerStatus>("worker-status", cb),
  onTreeChanged: (cb: () => void) => on<unknown>("tree-changed", () => cb()),
  /** A note changed outside PLA (Obsidian, OneDrive…). */
  onNoteChanged: (cb: (path: string) => void) => on<string>("note-changed", cb),
  vaultInfo: () => call<VaultInfo>("vault_info"),
  workerStatus: () => call<WorkerStatus>("worker_status"),
  listTasks: (list: TaskList) => call<Task[]>("list_tasks", { list }),
  addTask: (input: TaskInput) => call<string>("add_task", { input }),
  editTask: (id: string, input: TaskInput) => call<void>("edit_task", { id, input }),
  setTaskDone: (id: string, done: boolean) => call<void>("set_task_done", { id, done }),
  deleteTask: (id: string) => call<void>("delete_task", { id }),
  listRoutines: () => call<Routine[]>("list_routines"),
  editRoutine: (id: string, input: RoutineInput) => call<void>("edit_routine", { id, input }),
  setRoutinePaused: (id: string, paused: boolean) => call<void>("set_routine_paused", { id, paused }),
  deleteRoutine: (id: string) => call<void>("delete_routine", { id }),
  undoItem: (kind: string, id: string) => call<void>("undo_item", { kind, id }),
  listReview: () => call<ReviewItem[]>("list_review"),
  acceptReview: (id: string, input: TaskInput) => call<string>("accept_review", { id, input }),
  rejectReview: (id: string) => call<void>("reject_review", { id }),
  onItemsAdded: (cb: (items: AddedItem[]) => void) => on<AddedItem[]>("items-added", cb),
  reminderDone: (id: string) => call<void>("reminder_done", { id }),
  reminderSnooze: (id: string) => call<void>("reminder_snooze", { id }),
  setPaused: (paused: boolean) => call<void>("set_paused", { paused }),
  /** Phone: the page is in front, so the model may run (mobile M3 plan, Task 3.3). */
  runtimeForeground: (on: boolean) => call<void>("runtime_foreground", { on }),
  /** The "Report" draft in the user's mail app (mobile M3 Task 3.9); false: no mail app took it. */
  openMail: (url: string) => call<boolean>("open_mail", { url }),
  /** Reminders shown but not answered yet (kept by the app, so none is lost before the UI listens). */
  pendingReminders: () => call<PendingReminders>("pending_reminders"),
  modelStatus: () => call<ModelStatus>("model_status"),
  /** `confirmedMetered`: the user said yes to a cellular download (MOB-MDL-003). */
  modelDownloadStart: (confirmedMetered = false) => call<void>("model_download_start", { confirmedMetered }),
  /** The phone's network (mobile M3 Task 3.2); a PC is always connected and unmetered. */
  networkStatus: () => call<import("./modelSetup").NetworkStatus>("network_status"),
  modelDownloadPause: () => call<void>("model_download_pause"),
  modelUseLocal: (path: string) => call<InstalledModel>("model_use_local", { path }),
  modelScan: () => call<FoundModel[]>("model_scan"),
  onModelDownload: (cb: (s: DownloadState) => void) => on<DownloadState>("model-download", cb),
  onModelChanged: (cb: (m: InstalledModel) => void) => on<InstalledModel>("model-changed", cb),
  dismissMissed: () => call<void>("dismiss_missed"),
  hideToTray: () => call<void>("hide_to_tray"),
  /** The user touched the window: off Windows, idle time for the daily maintenance starts again. */
  userActive: () => call<void>("user_active"),
  /** What the tray or a notification asked while this window was being made (it hears them now). */
  takeUiEvents: () => call<[string, unknown][]>("take_ui_events"),
  onReminderDue: (cb: (r: DueReminder) => void) => on<DueReminder>("reminder-due", cb),
  onMissedReminders: (cb: (list: DueReminder[]) => void) => on<DueReminder[]>("missed-reminders", cb),
  onTasksChanged: (cb: () => void) => on<unknown>("tasks-changed", () => cb()),
  onNewNote: (cb: () => void) => on<unknown>("new-note", () => cb()),
  /** Quit from the tray: save, then answer with `quitApp` (the tray quits anyway after a few seconds). */
  onQuitRequested: (cb: () => void) => on<unknown>("quit-requested", () => cb()),
  quitApp: () => call<void>("quit_app"),
  onPausedChanged: (cb: (paused: boolean) => void) => on<boolean>("paused-changed", cb),
  /** A background job (backup, weekly report) failed for the second time today (FR-SCH-015). */
  onBackgroundProblem: (cb: (message: string) => void) => on<string>("background-problem", cb),
};
