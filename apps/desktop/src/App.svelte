<script lang="ts">
  import { onMount, tick } from "svelte";
  import AddedToast from "./lib/AddedToast.svelte";
  import ReminderBanner from "./lib/ReminderBanner.svelte";
  import ModelBanner from "./lib/ModelBanner.svelte";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import FileText from "@lucide/svelte/icons/file-text";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import Logo from "./lib/ui/Logo.svelte";
  import Button from "./lib/ui/Button.svelte";
  import Banner from "./lib/ui/Banner.svelte";
  import RecoveredBanner from "./lib/RecoveredBanner.svelte";
  import EmptyState from "./lib/ui/EmptyState.svelte";
  import { pick } from "./lib/dialog";
  import { api, inTauri, type DownloadState, type TreeEntry, type WorkerStatus } from "./lib/api";
  import { ACTIVITY_EVENTS, activityReporter } from "./lib/activity";
  import FileTree from "./lib/FileTree.svelte";
  import CalendarDays from "@lucide/svelte/icons/calendar-days";
  import { returnFocus, shortcutFor } from "./lib/shortcuts";
  import { followMove, type Folders, type TreeActions } from "./lib/tree";
  import TaskPanel from "./lib/TaskPanel.svelte";
  import Editor from "./lib/Editor.svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import StatusBar from "./lib/StatusBar.svelte";
  import Wizard from "./lib/Wizard.svelte";
  import Settings from "./lib/Settings.svelte";
  import MetricsView from "./lib/metrics/MetricsView.svelte";
  import QuickMetric from "./lib/metrics/QuickMetric.svelte";
  import ChartLine from "@lucide/svelte/icons/chart-line";
  import Network from "@lucide/svelte/icons/network";
  import Brain from "@lucide/svelte/icons/brain";
  import GraphView from "./lib/GraphView.svelte";
  import SearchIcon from "@lucide/svelte/icons/search";
  import Backlinks from "./lib/Backlinks.svelte";
  import QuickOpen from "./lib/QuickOpen.svelte";
  import AssistantPanel from "./lib/AssistantPanel.svelte";
  import MemoryBanner from "./lib/MemoryBanner.svelte";
  import OtherDeviceBanner from "./lib/OtherDeviceBanner.svelte";
  import { otherDeviceWarning } from "./lib/otherDevices.svelte";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import { fold } from "./lib/media";
  import SearchPanel from "./lib/SearchPanel.svelte";
  import Splitter from "./lib/ui/Splitter.svelte";
  import { DEFAULT_WIDTHS, LIMITS, clampWidth, loadWidths, saveWidths } from "./lib/panes";
  import type { MetricKind } from "./lib/metrics";
  import type { MetricRecord } from "./lib/api";
  import { applyTheme, type ThemePref } from "./theme/mode";
  import { describeError, type Section } from "./lib/settings";
  import type { Progress } from "./lib/wizard";
  import { failure, sayAgain, splitError, t, tf, lang, setLang, type Failure, type Lang } from "./lib/i18n";
  import ErrorBanner from "./lib/ui/ErrorBanner.svelte";
  import RestoreDialog from "./lib/RestoreDialog.svelte";
  import type { RestoreOffer } from "./lib/settings";
  import type { VaultInfo } from "./lib/api";

  let loaded = $state(false);
  let wizard = $state(false);
  let recovered = $state(false); // FR-SET-018: said until the user closes it
  let wizardProgress = $state<Progress>({ step: "language", path: "", opened: null });
  let uiLang = $state<Lang>(lang); // the app is keyed on it: switching re-renders every text
  let vaultPath = $state<string | null>(null);
  let entries = $state<TreeEntry[]>([]);
  let current = $state<string | null>(null);
  let inbox = $state("inbox");
  /** FR-I18N-004: the vault's own folders, which the tree says in the interface language. */
  let folders = $state<Folders | null>(null);
  let tasksVersion = $state(0);
  let panelEdits = $state(0); // changes made in the task panel itself
  let modelDownload = $state<DownloadState | null>(null);
  let showModel = $state(false);
  let reveal = $state<string | null>(null);
  let editor: ReturnType<typeof Editor> | undefined = $state();
  let error = $state<string | Failure | null>(null);
  /** FR-BKP-004/008, FR-LOG-007: a backup offered when the vault opened. */
  let restoreOffer = $state<RestoreOffer | null>(null);
  let vaultInAppData = $state(false);
  let settingsOpen = $state(false);
  // The middle pane: the note editor or the metrics view (SRS S-06).
  let center = $state<"editor" | "metrics" | "graph">("editor");
  let metricKind = $state<MetricKind | null>(null);
  let metricsVersion = $state(0);
  let quickMetric = $state<{ record: MetricRecord | null } | null>(null);
  // M3: the left sidebar shows the folders or the search; the right panel tasks or backlinks.
  let leftView = $state<"tree" | "search">("tree");
  // Owner decision (2026-10-07): the assistant is the right panel's first tab and its default.
  let sideTab = $state<"assistant" | "tasks" | "links">("assistant");
  let assistant: ReturnType<typeof AssistantPanel> | undefined = $state();
  /** Settings > AI: the assistant's own name, shown on its tab ("" = the default title). */
  let assistantName = $state("");
  let notesOnly = $state(false); // MOB-VLT-006: no AI and no reminders on this computer
  const readSettings = () => void api.settingsGet().then((v) => ((assistantName = v.persona.name), (notesOnly = v.notes_only))).catch(() => {});
  /** MOB-VLT-006: another device uses this vault and sync is off. Read again when the window comes to the front: the phone may have joined since. */
  const otherDevices = otherDeviceWarning((e) => (error = failure(e)), readSettings);
  let quickOpen = $state(false);
  let treeDialog = $state(false); // a tree dialog (move, delete, template…) is open
  let memory = $state<{ pending: number; total: number } | null>(null); // FR-MEM-003 progress
  // The side panels are as wide as the user dragged them; the assistant tab keeps its own width.
  let widths = $state(loadWidths());
  let windowWidth = $state(window.innerWidth);
  let resizing = $state(false);
  const rightKey = $derived(sideTab === "assistant" ? "rightWide" : "right");
  // Shown widths: what was chosen, narrowed when the window is too small for it.
  const leftW = $derived(clampWidth("left", widths.left, widths[rightKey], windowWidth));
  const rightW = $derived(clampWidth("right", widths[rightKey], leftW, windowWidth));

  function resizeLeft(w: number) {
    resizing = true;
    widths.left = clampWidth("left", w, rightW, windowWidth);
  }

  function resizeRight(w: number) {
    resizing = true;
    widths[rightKey] = clampWidth("right", w, leftW, windowWidth);
  }

  function resized() {
    resizing = false;
    saveWidths(widths);
  }

  let searchPanel: ReturnType<typeof SearchPanel> | undefined = $state();
  let settingsSection = $state<Section>("general"); // kept here: a language switch re-mounts the window
  let settingsRefocus = $state<string | null>(null);
  let settingsOpener: HTMLElement | null = null;
  let status = $state<WorkerStatus>({ queued: 0, model: "off", busy: false, last_error: null, added: 0, paused: false });

  async function refresh() {
    entries = await api.listTree();
  }

  function switchLanguage(l: Lang) {
    setLang(l);
    uiLang = l;
    error = sayAgain(error); // the banner lives outside the re-keyed views (FR-SET-012)
  }

  function anyWindowOpen() {
    return settingsOpen || quickMetric !== null || quickOpen || treeDialog || restoreOffer !== null;
  }

  function openSearch() {
    if (wizard || vaultPath === null || anyWindowOpen()) return; // never behind an open window (I3)
    leftView = "search";
    void tick().then(() => searchPanel?.focus());
  }

  /** FR-QA-001: Ctrl+K shows the assistant tab and puts the cursor in its question box. */
  function openAssistant() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    sideTab = "assistant";
    void tick().then(() => assistant?.focus());
  }

  /** A note the answer cites: opened when it exists (an answer never creates notes). */
  async function openCited(target: string) {
    const hits = await api.quickOpen(target).catch(() => []);
    const hit = hits.find((h) => fold(h.title) === fold(target) || (h.alias !== null && fold(h.alias) === fold(target))) ?? hits[0];
    if (hit) await openNote(hit.note_path);
  }

  async function searchTag(tag: string) {
    if (anyWindowOpen()) return;
    leftView = "search";
    await tick();
    searchPanel?.showTag(tag);
  }

  let switcherOpener: HTMLElement | null = null;

  function openQuickOpen() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    switcherOpener = document.activeElement as HTMLElement | null;
    quickOpen = true;
  }

  /** FR-EDT-008/009: follow a wikilink in the open note; a missing target note is created in the inbox. */
  async function followLink(target: string) {
    try {
      const opened = await api.openLink(target, current);
      if (opened.created) await refresh();
      await openNote(opened.path);
    } catch (e) {
      const { code, detail } = splitError(String(e));
      error = code === "not_a_note" ? tf("links.notANote", { target: detail || target }) : failure(e);
    }
  }

  /** FR-EDT-010: titles (or the alias that matched) for `[[` completion. */
  async function suggestLinks(query: string) {
    const hits = (await api.quickOpen(query).catch(() => [])).slice(0, 8);
    // A title two notes share is written with its path, so the link reaches the chosen one (M3).
    const shared = (h: (typeof hits)[number]) => hits.filter((o) => fold(o.title) === fold(h.title)).length > 1;
    return hits.map((h) => ({
      label: h.alias ?? h.title,
      detail: h.note_path.split("/").slice(0, -1).join("/") || null,
      insert: h.alias ?? (shared(h) ? h.note_path.replace(/\.md$/i, "") : h.title),
    }));
  }

  /** Ctrl+N: the tree's name field, which creates in the selected folder, else the inbox. */
  async function newNote() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    leftView = "tree";
    await tick();
    document.querySelector<HTMLInputElement>(".tree form input")?.focus();
  }

  /** Ctrl+T: the task panel, with the cursor in its add field. */
  async function openTasks() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    sideTab = "tasks";
    await tick();
    document.querySelector<HTMLInputElement>(".side-panel form.add input")?.focus();
  }

  /** A note chosen in the switcher gets the cursor, not the page. */
  async function openPicked(path: string) {
    await openNote(path);
    await tick();
    editor?.focus();
  }

  function openSettings() {
    if (wizard || anyWindowOpen()) return; // one window at a time: Esc and Tab belong to it
    settingsOpener = document.activeElement as HTMLElement | null;
    settingsOpen = true;
  }

  function closeSettings() {
    settingsOpen = false;
    readSettings();
    void otherDevices.read(); // sync may be on now
    // A language switch re-renders the app, so the element that opened the window may be gone.
    const back = returnFocus(settingsOpener, document.body);
    if (back) back.focus();
    else if (center === "editor" && current) editor?.focus();
    else document.querySelector<HTMLElement>(".status .end button")?.focus();
  }

  // FR-SET-012: the open note is saved before the app re-renders in the new language; if it cannot
  // be saved, the language stays and the section shows why.
  async function settingsLanguage(l: Lang) {
    await editor?.close();
    await api.settingsSet("language", l);
    settingsRefocus = "language";
    switchLanguage(l);
  }

  async function settingsTheme(theme: ThemePref) {
    await api.settingsSet("theme", theme);
    applyTheme(theme);
  }

  // FR-SET-014: the note is saved into the old vault before it closes.
  async function settingsSwitchVault(path: string) {
    await editor?.close();
    const open = current;
    current = null;
    try {
      await vaultOpened(await api.setupVault(path, lang));
      tasksVersion++;
    } catch (e) {
      if (String(e).startsWith("vault_lost|")) {
        vaultPath = null; // nothing is open any more: the welcome screen lets the user pick one
      } else {
        current = open; // still the old vault: the note comes back (settings final review M2)
      }
      throw e;
    }
  }

  async function wizardFinished(info: VaultInfo) {
    wizard = false;
    await vaultOpened(info);
  }

  async function vaultOpened(info: VaultInfo) {
    vaultPath = info.path;
    inbox = info.inbox;
    folders = info.folders;
    restoreOffer = info.restore_offer;
    status = await api.workerStatus(); // the first status may have been sent before we listened
    error = null;
    void otherDevices.read();
    await refresh();
  }

  async function chooseVault() {
    try {
      const picked = inTauri ? await pick({ directory: true }) : "C:/Deneme Kasası";
      if (typeof picked !== "string") return;
      await vaultOpened(await api.openVault(picked));
    } catch (e) {
      error = describeError(e); // `app_data|<path>` in a sentence, as in the settings (architecture review A2)
    }
  }

  async function showCenter(view: "metrics" | "graph") {
    try {
      await editor?.close(); // the note is saved before the editor leaves the middle pane
    } catch (e) {
      error = failure(e);
      return;
    }
    center = view;
  }

  const showMetrics = () => showCenter("metrics");

  let quickOpener: HTMLElement | null = null;

  function openQuickMetric(record: MetricRecord | null = null) {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    quickOpener = document.activeElement as HTMLElement | null;
    quickMetric = { record };
  }

  function closeQuickMetric() {
    quickMetric = null;
    if (quickOpener?.isConnected) quickOpener.focus();
  }

  async function openNote(path: string, text: string | null = null) {
    center = "editor";
    if (path === current && text === null) return; // already open: keep cursor, scroll and undo history
    try {
      await editor?.close(); // save, queue if edited (FR-EXT-002); text is never dropped
    } catch (e) {
      error = failure(e); // stay on the note rather than lose what could not be saved
      return;
    }
    reveal = text;
    if (path === current) {
      current = null; // re-create the editor so the selection is applied
      await tick();
    }
    current = path;
  }


  function openSource(path: string, blockText: string | null) {
    void openNote(path, blockText);
  }


  function treeFailed(e: unknown) {
    error = failure(e, "tree");
  }

  /**
   * FR-EDT-004: the open note is saved before a tree action can move, rename or rewrite it, and the
   * editor re-opens it afterwards from wherever it is now (a link update may have changed its text).
   */
  async function treeChange(work: () => Promise<{ from: string; to: string | null } | null>) {
    try {
      await editor?.close();
    } catch (e) {
      error = failure(e); // never lose what could not be saved
      return;
    }
    const open = current;
    current = null;
    await tick();
    try {
      const moved = await work();
      error = null;
      await refresh();
      if (moved === null) current = open;
      else current = moved.to === null ? (open === moved.from || open?.startsWith(`${moved.from}/`) ? null : open) : followMove(open, moved.from, moved.to);
    } catch (e) {
      current = open;
      treeFailed(e);
    }
  }

  const treeActions: TreeActions = {
    createNote: async (folder, title, template) => {
      try {
        const rel = template === null ? await api.createNote(folder, title) : await api.createNoteIn(folder, title, template);
        error = null;
        await refresh();
        await openNote(rel);
      } catch (e) {
        treeFailed(e);
      }
    },
    createFolder: async (parent, name) => {
      try {
        await api.createFolder(parent, name);
        error = null;
        await refresh();
      } catch (e) {
        treeFailed(e);
      }
    },
    renameNote: (path, name, updateLinks) =>
      treeChange(async () => ({ from: path, to: await api.renameNote(path, name, updateLinks) })),
    renameFolder: (path, name) => treeChange(async () => ({ from: path, to: await api.renameFolder(path, name) })),
    move: (path, folder) => treeChange(async () => ({ from: path, to: await api.moveEntry(path, folder) })),
    remove: (path) =>
      treeChange(async () => {
        await api.deleteEntry(path);
        return { from: path, to: null };
      }),
    linkCount: (path) => api.linkCount(path),
    templates: () => api.listTemplates(),
  };

  /** FR-EDT-015: today's daily note, created from the daily template when it is missing. */
  async function openToday() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    try {
      const rel = await api.openToday(lang);
      await refresh();
      await openPicked(rel);
    } catch (e) {
      treeFailed(e);
    }
  }

  async function openMemory() {
    if (wizard || vaultPath === null || anyWindowOpen()) return;
    try {
      const rel = await api.openMemory();
      await refresh();
      await openNote(rel);
    } catch (e) {
      treeFailed(e);
    }
  }

  onMount(() => {
    document.documentElement.lang = lang;
    const started = (async () => {
      try {
        const info = await api.startup();
        if (info.language) switchLanguage(info.language);
        wizard = info.show_wizard;
        recovered = info.settings_recovered;
        applyTheme(info.theme);
        error = info.error ? failure(info.error) : null;
        vaultInAppData = info.vault_in_app_data;
        restoreOffer = info.restore_offer;
        vaultPath = info.vault_path;
        inbox = info.inbox ?? "inbox";
        folders = info.folders;
        if (vaultPath) {
          void otherDevices.read();
          await refresh();
          status = await api.workerStatus(); // F4a M2: do not miss the first status
        }
      } catch (e) {
        error = failure(e); // a failed start says why instead of leaving an empty window
      } finally {
        loaded = true;
      }
    })();
    const unStatus = api.onStatus((s) => {
      const finished = status.busy && !s.busy;
      status = s;
      if (finished) tasksVersion++;
    });
    const unTree = api.onTreeChanged(() => void refresh());
    const unMemory = api.onMemoryProgress((p) => (memory = p));
    const unTasks = api.onTasksChanged(() => tasksVersion++);
    const unNew = api.onNewNote(() => document.querySelector<HTMLInputElement>(".tree input")?.focus());
    // Quit from the tray: the note being written is saved before PLA ends (code review 2026-11-14)
    const unQuit = api.onQuitRequested(async () => {
      try {
        await editor?.close();
      } finally {
        await api.quitApp();
      }
    });
    const unPaused = api.onPausedChanged((p) => (status = { ...status, paused: p }));
    const unModel = api.onModelDownload((s) => (modelDownload = s));
    const unSettings = api.onOpenSettings(openSettings);
    readSettings();
    // FR-SCH-007: the weekly report's notification opens the report
    // (only in the vault it was written in: another may be open since, final review M6)
    const unOpen = api.onOpenNote((note) => {
      if (vaultPath && note.vault.replace(/[\\/]+$/, "").toLowerCase() === vaultPath.replace(/[\\/]+$/, "").toLowerCase()) void openNote(note.path);
    });
    const unQuick = api.onOpenQuickMetric(() => openQuickMetric());
    // a window made from the tray or a notification hears now what it was asked for (NFR-PERF-006:
    // in the tray there is no window, so the asking came before this page)
    if (inTauri) {
      void (async () => {
        // a failed start still listens: the queue is taken either way (M6 final review)
        await Promise.all([started.catch(() => {}), unNew, unSettings, unOpen, unQuick]);
        const { emit } = await import("@tauri-apps/api/event");
        for (const [event, payload] of await api.takeUiEvents()) void emit(event, payload);
      })();
    }
    const unAdded = api.onItemsAdded((items) => {
      if (items.some((i) => i.kind === "metric")) metricsVersion++;
    });
    // FR-SCH-015: Windows shows it as a notification; the window says it too (architecture review M9)
    const unProblem = api.onBackgroundProblem((message) => (error = failure(message, "background")));
    const shortcut = (e: KeyboardEvent) => {
      const what = shortcutFor(e);
      if (!what) return;
      e.preventDefault();
      if (what === "settings") openSettings();
      else if (what === "newNote") void newNote();
      else if (what === "quickOpen") openQuickOpen(); // FR-EDT-005
      else if (what === "search") openSearch(); // FR-EDT-014
      else if (what === "assistant") openAssistant(); // FR-QA-001
      else if (what === "today") void openToday(); // FR-EDT-015
      else if (what === "tasks") void openTasks(); // FR-TSK
      else openQuickMetric(); // FR-MET-003
    };
    window.addEventListener("keydown", shortcut);
    // A file dropped anywhere outside the editor would make the window open it (media review I3).
    const noFileDrop = (e: DragEvent) => {
      if (e.dataTransfer?.types.includes("Files")) e.preventDefault();
    };
    window.addEventListener("dragover", noFileDrop);
    window.addEventListener("drop", noFileDrop);
    // Off Windows the backend cannot see the user's input, so the window tells it (daily maintenance).
    const active = activityReporter(() => void api.userActive().catch(() => {}));
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, active, { capture: true, passive: true });
    const unClose = inTauri
      ? getCurrentWindow().onCloseRequested(async (event) => {
          // No vault open: nothing runs in the background, so closing quits (deferred F4c minor).
          if (vaultPath === null) return;
          event.preventDefault();
          await editor?.close();
          await api.hideToTray();
        })
      : Promise.resolve(() => {});
    return () => {
      void unStatus.then((f) => f());
      void unTree.then((f) => f());
      void unMemory.then((f) => f());
      void unClose.then((f) => f());
      void unTasks.then((f) => f());
      void unNew.then((f) => f());
      void unQuit.then((f) => f());
      void unPaused.then((f) => f());
      void unModel.then((f) => f());
      void unSettings.then((f) => f());
      void unOpen.then((f) => f());
      void unQuick.then((f) => f());
      void unAdded.then((f) => f());
      void unProblem.then((f) => f());
      window.removeEventListener("keydown", shortcut);
      window.removeEventListener("dragover", noFileDrop);
      window.removeEventListener("drop", noFileDrop);
      for (const name of ACTIVITY_EVENTS) window.removeEventListener(name, active, { capture: true });
    };
  });
</script>

<svelte:window bind:innerWidth={windowWidth} onfocus={() => void (vaultPath && otherDevices.read())} />
{#key uiLang}
{#if !loaded}
  <!-- startup: nothing to flash before we know whether the wizard is due -->
{:else if wizard}
  <Wizard bind:progress={wizardProgress} onLang={switchLanguage} onFinish={(v) => void wizardFinished(v)} {recovered} onDismiss={() => (recovered = false)} />
{:else if vaultPath === null}
  <main class="welcome">
    <Logo size={64} />
    <h1>{t("welcome.title")}</h1>
    <p class="pitch">{t("welcome.pitch")}</p>
    <p class="body">{t("welcome.body")}</p>
    {#if recovered}<RecoveredBanner onClose={() => (recovered = false)} />{/if}
    {#if error}<ErrorBanner {error} />{/if}
    <Button variant="primary" icon={FolderOpen} onclick={chooseVault}>{t("welcome.open")}</Button>
  </main>
{:else}
  <div class="layout" class:resizing style:--left-w="{leftW}px" style:--right-w="{rightW}px">
    <Splitter side="left" width={leftW} min={LIMITS.left[0]} max={LIMITS.left[1]} label={t("pane.resizeLeft")} onResize={resizeLeft} onDone={resized} onReset={() => (widths.left = DEFAULT_WIDTHS.left)} />
    <Splitter side="right" width={rightW} min={LIMITS.right[0]} max={LIMITS.right[1]} label={t("pane.resizeRight")} onResize={resizeRight} onDone={resized} onReset={() => (widths[rightKey] = DEFAULT_WIDTHS[rightKey])} />
    <aside class="sidebar">
      <nav class="shortcuts" aria-label={t("metrics.title")}>
        <button class:on={center === "metrics"} aria-current={center === "metrics" ? "page" : undefined} onclick={showMetrics}>
          <ChartLine size={16} strokeWidth={1.75} aria-hidden="true" />{t("metrics.title")}
        </button>
        <button class:on={center === "graph"} aria-current={center === "graph" ? "page" : undefined} onclick={() => showCenter("graph")}>
          <Network size={16} strokeWidth={1.75} aria-hidden="true" />{t("graph.title")}
        </button>
        <button title={t("recall.hint")} onclick={() => void openMemory()}>
          <Brain size={16} strokeWidth={1.75} aria-hidden="true" />{t("recall.title")}
        </button>
        <button class:on={leftView === "search"} title={t("search.open")} onclick={() => (leftView === "search" ? (leftView = "tree") : openSearch())}>
          <SearchIcon size={16} strokeWidth={1.75} aria-hidden="true" />{t("search.title")}
        </button>
        <button title={t("tree.todayHint")} onclick={() => void openToday()}>
          <CalendarDays size={16} strokeWidth={1.75} aria-hidden="true" />{t("tree.today")}
        </button>
      </nav>
      {#if leftView === "search"}
        <SearchPanel bind:this={searchPanel} {entries} onOpen={(p, line) => void openNote(p, line)} onClose={() => (leftView = "tree")} />
      {:else}
        <FileTree {entries} selected={center === "editor" ? current : null} {inbox} {folders} vault={vaultPath ?? ""} onOpen={openNote} actions={treeActions} bind:windowOpen={treeDialog} />
      {/if}
    </aside>
    <section class="main">
      <ModelBanner worker={status} forceOpen={showModel} onOpened={() => (showModel = false)} />
      <MemoryBanner languageModel={status.model !== "not_installed"} />
      <ReminderBanner version={tasksVersion + panelEdits} onChanged={() => tasksVersion++} />
      {#if recovered}<RecoveredBanner onClose={() => (recovered = false)} />{/if}
      {#if error}<ErrorBanner {error} onClose={() => (error = null)} />{/if}
      <OtherDeviceBanner warning={otherDevices} />
      {#if vaultInAppData}<Banner kind="warning" icon={CircleAlert} role="alert">{t("vault.inAppData")}</Banner>{/if}
      {#if center === "metrics"}
        <MetricsView
          bind:selected={metricKind}
          version={metricsVersion + tasksVersion}
          onQuick={() => openQuickMetric()}
          onEdit={(r) => openQuickMetric(r)}
          onOpenSource={openSource}
        />
      {:else if center === "graph"}
        <GraphView {current} onOpen={(p) => void openNote(p)} />
      {:else if current}
        {#key current}
          <Editor bind:this={editor} path={current} {reveal} onSavedCopy={() => void refresh()} onOpenLink={(target) => void followLink(target)} suggest={suggestLinks} onTag={(tag) => void searchTag(tag)} onOpenNote={(p) => void openNote(p)} onOpenCited={(target) => void openCited(target)} />
        {/key}
      {:else}
        <EmptyState icon={FileText} title={t("editor.empty")} />
      {/if}
    </section>
    <aside class="side-panel" class:chat={sideTab === "assistant"}>
      <!-- owner choice B: one segmented control; the assistant segment is wider, with an icon -->
      <div class="segments" role="tablist" aria-label={t("links.panel")}>
        <button role="tab" class="ai" aria-selected={sideTab === "assistant"} class:on={sideTab === "assistant"} title={t("qa.open")} onclick={openAssistant}>
          <Sparkles size={14} strokeWidth={2} aria-hidden="true" /><span class="ai-name">{assistantName || t("qa.title")}</span>
        </button>
        <button role="tab" aria-selected={sideTab === "tasks"} class:on={sideTab === "tasks"} title={t("tasks.open")} onclick={() => (sideTab = "tasks")}>{t("links.tab.tasks")}</button>
        <button role="tab" aria-selected={sideTab === "links"} class:on={sideTab === "links"} onclick={() => (sideTab = "links")}>{t("links.tab.links")}</button>
      </div>
      {#key vaultPath}<!-- another vault: its own history, its own undo -->
        <div class="tab-body" hidden={sideTab !== "assistant"}>
          <AssistantPanel
            bind:this={assistant}
            modelMissing={status.model === "not_installed"}
            {notesOnly}
            paused={status.paused}
            modelStarting={status.model === "starting"}
            {assistantName}
            onOpenNote={(p) => void openNote(p)}
            onOpenLink={(target) => void openCited(target)}
            onShowModel={() => (showModel = true)}
          />
        </div>
      {/key}
      {#if sideTab === "tasks"}
        <TaskPanel version={tasksVersion} onOpenSource={openSource} onChanged={() => panelEdits++} />
      {:else if sideTab === "links"}
        <Backlinks path={center === "editor" ? current : null} onOpen={(p, line) => void openNote(p, line)} />
      {/if}
    </aside>
    <StatusBar {status} {notesOnly} onResume={() => void api.setPaused(false).catch((e) => (error = failure(e)))} download={modelDownload} onShowModel={() => (showModel = true)} onSettings={openSettings} {memory} />
    <AddedToast onChanged={() => tasksVersion++} onRefused={(e) => (error = e)} />
  </div>
{/if}
{#if quickOpen && !wizard}
  <QuickOpen
    onOpen={(p) => void openPicked(p)}
    onClose={() => (quickOpen = false)}
    onCancel={() => {
      const back = returnFocus(switcherOpener, document.body);
      if (back) back.focus();
      else editor?.focus();
    }}
  />
{/if}
{#if quickMetric && !wizard}
  <QuickMetric record={quickMetric.record} onClose={closeQuickMetric} onSaved={() => metricsVersion++} />
{/if}
{#if settingsOpen && !wizard}
  <Settings
    bind:section={settingsSection}
    bind:refocus={settingsRefocus}
    onClose={closeSettings}
    onLanguage={settingsLanguage}
    onTheme={settingsTheme}
    onSwitchVault={settingsSwitchVault}
    onBeforeRestore={async () => void (await editor?.close())}
  />
{/if}
{#if restoreOffer && vaultPath && !wizard}
  <RestoreDialog offer={restoreOffer} onDone={() => (restoreOffer = null)} onBeforeRestore={async () => void (await editor?.close())} />
{/if}
{/key}

<style>
  .shortcuts { padding: var(--space-2) var(--space-2) 0; display: flex; flex-direction: column; gap: 2px; }
  .segments {
    display: grid; grid-template-columns: 1.4fr 1fr 1fr; gap: 2px; padding: 2px; margin-bottom: var(--space-2);
    background: var(--color-surface-reading); border: 1px solid var(--color-border); border-radius: var(--radius-md);
  }
  .segments button {
    display: flex; align-items: center; justify-content: center; gap: var(--space-1); min-width: 0; padding: var(--space-1) var(--space-2);
    border: 0; border-radius: var(--radius-sm); background: none; color: var(--color-text-muted); font: inherit; font-size: var(--text-md);
    white-space: nowrap; cursor: pointer; transition: background-color var(--duration-fast) var(--ease-standard), color var(--duration-fast) var(--ease-standard);
  }
  .segments button:hover { color: var(--color-text); background: var(--color-surface-hover); }
  .segments button.on { color: var(--color-text); background: var(--color-surface-selected); }
  .segments button.ai { color: var(--color-accent); font-weight: 600; }
  .segments button.ai.on { background: var(--color-accent-subtle); color: var(--color-accent); }
  .ai-name { overflow: hidden; text-overflow: ellipsis; }
  .segments button:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -2px; }
  .tab-body { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .tab-body[hidden] { display: none; }
  .shortcuts button {
    width: 100%; display: flex; align-items: center; gap: var(--space-2); padding: var(--space-1) var(--space-2);
    border: 0; border-radius: var(--radius-md); background: none; color: var(--color-text); font: inherit; font-size: var(--text-md); cursor: pointer;
  }
  .shortcuts button:hover { background: var(--color-surface-hover); }
  .shortcuts button.on { background: var(--color-accent-subtle); }
  .shortcuts button:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -2px; }
  .welcome { margin: auto; max-width: 26rem; padding: var(--space-8) var(--space-4); display: flex; flex-direction: column; align-items: center; gap: var(--space-3); text-align: center; }
  h1 { margin: var(--space-2) 0 0; font-size: var(--text-2xl); font-weight: 600; }
  p { margin: 0; }
  .pitch { font-size: var(--text-lg); color: var(--color-text); }
  .body { color: var(--color-text-muted); }
</style>
