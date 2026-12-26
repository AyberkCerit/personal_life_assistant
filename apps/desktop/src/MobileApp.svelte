<script lang="ts">
  // The phone shell (mobile spec § 11, İK-14): one column, bottom tabs, the shared lib/ components.
  // App.svelte stays the desktop shell; main.ts picks one of the two.
  import { onMount, tick } from "svelte";
  import "./mobile.css";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import PenLine from "@lucide/svelte/icons/pen-line";
  import { onBackButtonPress } from "@tauri-apps/api/app";
  import type { PluginListener } from "@tauri-apps/api/core";
  import { api, inTauri, type MetricRecord, type TreeEntry, type VaultInfo, type WorkerStatus } from "./lib/api";
  import { failure, lang, sayAgain, setLang, splitError, t, tf, type Failure, type Key, type Lang } from "./lib/i18n";
  import { applyTheme, type ThemePref } from "./theme/mode";
  import type { RestoreOffer, Section } from "./lib/settings";
  import { DEFAULT_VAULT_NAME, lostAtStart, onResume, storageLostSuspect, storageModeOf, type MobileProgress, type StorageMode } from "./lib/storageChoice";
  import type { MetricKind } from "./lib/metrics";
  import { fold } from "./lib/media";
  import type { Folders, TreeActions } from "./lib/tree";
  import { TabHistory, fromState, sourceTarget, toState, type MobileTab, type Screen } from "./lib/mobileNav";
  import { assistantOn, backStep, editorPath, keepsBackEntry, leaveNote, openWindows, tabsFor, topWindow, type ShellWindow } from "./lib/mobileShell";
  import MobileWizard from "./lib/mobile/MobileWizard.svelte";
  import RecoveredBanner from "./lib/RecoveredBanner.svelte";
  import { captureSteps, newNoteTitle } from "./lib/captures";
  import ModelBanner from "./lib/ModelBanner.svelte";
  import StorageLost from "./lib/mobile/StorageLost.svelte";
  import OtherDeviceBanner from "./lib/OtherDeviceBanner.svelte";
  import { otherDeviceWarning } from "./lib/otherDevices.svelte";
  import AlarmPermission from "./lib/mobile/AlarmPermission.svelte";
  import { alarmAsk, readAnswered, withAnswered, type AlarmAsk } from "./lib/alarmPermission";
  import Settings from "./lib/Settings.svelte";
  import RestoreDialog from "./lib/RestoreDialog.svelte";
  import Editor from "./lib/Editor.svelte";
  import Backlinks from "./lib/Backlinks.svelte";
  import QuickOpen from "./lib/QuickOpen.svelte";
  import TaskPanel from "./lib/TaskPanel.svelte";
  import MetricsView from "./lib/metrics/MetricsView.svelte";
  import QuickMetric from "./lib/metrics/QuickMetric.svelte";
  import ReminderBanner from "./lib/ReminderBanner.svelte";
  import AddedToast from "./lib/AddedToast.svelte";
  import Logo from "./lib/ui/Logo.svelte";
  import Button from "./lib/ui/Button.svelte";
  import Banner from "./lib/ui/Banner.svelte";
  import ErrorBanner from "./lib/ui/ErrorBanner.svelte";
  import TopBar from "./lib/mobile/TopBar.svelte";
  import TabBar from "./lib/mobile/TabBar.svelte";
  import MarkdownToolbar from "./lib/mobile/MarkdownToolbar.svelte";
  import { KeyboardWatch, shortOfRoom, pageFocused, raiseKeyboard } from "./lib/keyboard";
  import { ACTIVITY_EVENTS, activityReporter } from "./lib/activity";
  import type { MdAction } from "./lib/mdToolbar";
  import TodayTasks from "./lib/mobile/TodayTasks.svelte";
  import NotesTab from "./lib/mobile/NotesTab.svelte";
  import { freshSearch } from "./lib/searchMemo";
  import AssistantPanel from "./lib/AssistantPanel.svelte";

  let loaded = $state(false);
  let wizard = $state(false);
  let recovered = $state(false); // FR-SET-018: said until the user closes it
  /** The wizard was opened from the settings, over a vault that is open. */
  let changingVault = $state(false);
  // MOB-UI-003: while the keyboard is up, the tab bar and the capture button make way for the
  // Markdown strip, which then sits right on top of the keyboard.
  let keyboard = $state(false);
  const keyboardWatch = new KeyboardWatch();
  /** The keyboard on a phone lying on its side: everything but the text and the strip steps aside. */
  let cramped = $state(false);
  const measureKeyboard = () => {
    const height = window.visualViewport?.height ?? window.innerHeight;
    keyboard = keyboardWatch.update(window.innerWidth, height);
    cramped = shortOfRoom(keyboard, height);
  };
  let wizardProgress = $state<MobileProgress>({ step: "language", mode: null, name: DEFAULT_VAULT_NAME, opened: null });
  // App storage: the notes go with the app, so the phone says so for as long as it lasts (§6.2-2).
  let storageMode = $state<StorageMode | null>(null);
  /** MOB-VLT-007: the vault whose all-files access went away; the storage screen covers the app. */
  let lostVault = $state<string | null>(null);
  let regranting = $state(false);
  let regrantDenied = $state(false);
  let uiLang = $state<Lang>(lang);
  let vaultPath = $state<string | null>(null);
  let entries = $state<TreeEntry[]>([]);
  let inbox = $state("inbox");
  let folders = $state<Folders | null>(null);
  let error = $state<string | Failure | null>(null);
  let restoreOffer = $state<RestoreOffer | null>(null);
  // MOB-VLT-006: other PLA devices using this vault, until the user answers the warning
  const otherDevices = otherDeviceWarning((e) => (error = failure(e)));
  // MOB-NTF-005, -006: what the reminders still need from the phone, once one exists
  let alarmCard = $state<AlarmAsk | null>(null);
  let answeringAlarm = $state(false);
  const ALARM_ASKS = "pla.alarmAsks";
  let vaultInAppData = $state(false);
  let tasksVersion = $state(0);
  let panelEdits = $state(0);
  let metricsVersion = $state(0);
  let metricKind = $state<MetricKind | null>(null);
  let quickMetric = $state<{ record: MetricRecord | null } | null>(null);
  let quickOpen = $state(false);
  let treeDialog = $state(false);
  let treeMenu = $state(false);
  let blockMenu = $state(false);
  let searchOpen = $state(false);
  let searchMemo = $state(freshSearch()); // the Notes tab's search, kept while a result is open
  let settingsOpen = $state(false);
  let settingsSection = $state<Section>("general");
  let settingsRefocus = $state<string | null>(null);
  let showLinks = $state(false);

  // Navigation: each tab keeps its own history of opened notes (mobileNav.ts).
  const nav = new TabHistory();
  let screen = $state<Screen>(nav.current());
  /** Today's daily note, created from the daily template when missing (FR-EDT-015). */
  let todayPath = $state<string | null>(null);
  let editor: ReturnType<typeof Editor> | undefined = $state();
  let notesTab: ReturnType<typeof NotesTab> | undefined = $state();
  let wizardPage: ReturnType<typeof MobileWizard> | undefined = $state();
  /** Re-creates the editor for the same note: a selection to show, or the quick capture. */
  let epoch = $state(0);
  /** The block the open note shows selected: a source line or a backlink's line (MOB-UI-005). */
  const reveal = $derived(screen.reveal);
  let atEnd = $state(false);
  // Task 3.12: the assistant tab, on a class A phone once the model is installed (mobileShell.ts)
  let assistantEnabled = $state(false);
  let modelMissing = $state(true);
  let worker = $state<WorkerStatus>({ queued: 0, model: "off", busy: false, last_error: null, added: 0, paused: false });
  let assistantName = $state("");
  let aiPaused = $state(false);
  const tabs = $derived(tabsFor(assistantEnabled));
  const notePath = $derived(editorPath(screen, todayPath));
  const title = $derived(
    screen.note !== null
      ? (screen.note.split("/").pop() ?? screen.note).replace(/\.md$/i, "")
      : screen.tab === "assistant" && assistantName
        ? assistantName
        : t(`mobile.tab.${screen.tab}` as Key),
  );

  /** The tabs are on the screen: not the wizard, the storage screen or the welcome page. */
  const tabsShown = $derived(loaded && !wizard && lostVault === null && vaultPath !== null);
  const openNow = $derived(
    openWindows(
      {
        restore: restoreOffer !== null && vaultPath !== null,
        settings: settingsOpen,
        metric: quickMetric !== null,
        quickOpen,
        tree: treeDialog,
        menu: treeMenu,
        block: blockMenu,
        links: showLinks,
        search: searchOpen,
      },
      { notes: tabsShown && notePath === null && screen.tab === "notes", note: tabsShown && notePath !== null },
    ),
  );
  const onTop = $derived(topWindow(openNow));
  const backDoes = $derived(backStep(onTop, tabsShown ? screen : null, wizard ? wizardProgress.step : null));

  /**
   * Back (MOB-UI-006). In the app, Android's back gesture comes as Tauri's back-button event, which
   * PLA takes only while it has something to do: a window to close or a step back. On Today's root
   * with nothing open nobody listens and the system leaves the app as usual. (The web view's own
   * history is not used: Android's WebView skipped the entries the shell added, so back left the
   * app from inside a tab.) A browser preview with the mock backend uses the page history instead,
   * keeping one entry to go back to.
   */
  let backListener: PluginListener | null = null;
  let backWanted = false;
  async function listenForBack(wanted: boolean) {
    backWanted = wanted;
    if (wanted && !backListener) {
      const l = await onBackButtonPress(() => void stepBack());
      if (backWanted && !backListener) backListener = l;
      else await l.unregister();
    } else if (!wanted && backListener) {
      const l = backListener;
      backListener = null;
      await l.unregister();
    }
  }

  /** The preview's page history holds the entry to go back to. */
  let backEntry = false;
  /** A popstate the shell caused itself (dropping its back entry), not the user's back gesture. */
  let ownPop = false;

  function keepBack(wanted: boolean) {
    if (inTauri) void listenForBack(wanted);
    else if (wanted && backEntry) history.replaceState(toState(screen), "");
    else if (wanted) {
      backEntry = true;
      history.pushState(toState(screen), "");
    } else if (backEntry) {
      backEntry = false;
      ownPop = true;
      history.back();
    }
  }

  // in step with the screen and with the windows that open and close over it
  $effect(() => keepBack(backDoes !== "leave"));

  /** Shows a screen; the back handling follows it. */
  function apply(next: Screen) {
    screen = next;
    showLinks = false;
  }

  /** Every move saves the open note first; a note that cannot be saved keeps the screen. */
  async function navigate(step: () => Screen, again = false): Promise<boolean> {
    const before = screen;
    const saved = nav.snapshot();
    const next = step();
    if (again || editorPath(next, todayPath) !== editorPath(before, todayPath)) {
      if (!(await leaveNote(editor?.close, (e) => (error = failure(e))))) {
        nav.rollback(saved);
        return false;
      }
    }
    atEnd = false;
    if (again) epoch++;
    apply(next);
    return true;
  }

  /** A tab's root, whatever was open in it. */
  function rootOf(tab: MobileTab): Screen {
    const s = nav.select(tab);
    return s.note === null ? s : nav.select(tab);
  }

  function selectTab(tab: MobileTab) {
    void navigate(() => nav.select(tab));
  }

  async function openNote(path: string, text: string | null = null) {
    await navigate(() => nav.push(path, text), text !== null && path === notePath);
  }

  /** An AI item's source line: the note in the Notes tab, block selected; back returns here. */
  async function openSource(path: string, text: string | null) {
    const target = sourceTarget({ note_path: path, block_text: text });
    if (!target) return;
    await navigate(() => nav.openSource(target.note, target.reveal), target.reveal !== null && target.note === notePath);
  }

  /** The top bar's back arrow: the same step as the system gesture. */
  function goBack() {
    if (backDoes === "leave") return;
    if (inTauri) void stepBack();
    else history.back(); // popstate takes the step
  }

  /** Closes a window as its own Esc does. */
  function closeWindow(w: ShellWindow) {
    if (w === "settings") closeSettings();
    else if (w === "metric") quickMetric = null;
    else if (w === "quickOpen") quickOpen = false;
    else if (w === "links") showLinks = false;
    else if (w === "block") editor?.closeMenu();
    else if (w === "tree" || w === "menu" || w === "search") notesTab?.closeWindow();
  }

  /** One step back; none is taken when the open note could not be saved. */
  async function stepBack(): Promise<void> {
    if (backDoes === "wizard") return wizardPage?.back();
    if (backDoes === "close" && onTop) return closeWindow(onTop);
    if (backDoes !== "navigate") return;
    const before = screen;
    const saved = nav.snapshot();
    const r = nav.back();
    if (r === "exit") return;
    if (editorPath(r, todayPath) !== editorPath(before, todayPath) && !(await leaveNote(editor?.close, (err) => (error = failure(err))))) {
      nav.rollback(saved);
      return;
    }
    atEnd = false;
    apply(r);
  }

  async function onPop() {
    if (ownPop) {
      ownPop = false;
      return;
    }
    backEntry = false; // the page is now on the base entry
    await stepBack();
    keepBack(backDoes !== "leave"); // also when nothing changed (a note that could not be saved)
  }

  /** MOB-CAP-002: today's note at its end, keyboard open. */
  async function capture() {
    await pageFocused(); // from the widget or a shortcut the page is not in focus yet
    const moved = await navigate(() => rootOf("today"), true);
    if (moved) atEnd = true;
  }

  async function loadToday() {
    try {
      const rel = await api.openToday(lang);
      if (rel === todayPath) return;
      // a new day while today's note is open: save the old one before the editor moves on
      if (editorPath(screen, todayPath) === todayPath && !(await leaveNote(editor?.close, (e) => (error = failure(e))))) return;
      todayPath = rel;
    } catch (e) {
      error = failure(e, "tree");
    }
  }

  async function refresh() {
    entries = await api.listTree();
  }

  // MOB-CAP-001…003: text shared from another app and the launcher shortcuts wait in the plugin
  // until asked; asked at start and each time PLA comes to the front (a share brings it there).
  let taking = false;
  async function takeCaptures() {
    if (taking || !vaultPath || wizard || lostVault !== null) return;
    taking = true;
    try {
      const { shares, show } = captureSteps(await api.takeCaptures());
      if (shares.length > 0) {
        // the open note may be today's: saved first, so the share is added after what was typed
        if (!(await leaveNote(editor?.close, (e) => (error = failure(e))))) return;
        for (const s of shares) {
          if (s.do !== "share") continue;
          try {
            await api.shareCapture(s.text, s.source, uiLang);
          } catch (e) {
            error = failure(e);
          }
        }
        await loadToday();
      }
      if (show === "today") await navigate(() => rootOf("today"), true);
      else if (show === "capture") await capture();
      else if (show === "new" && folders && (await navigate(() => rootOf("notes")))) {
        await treeActions.createNote(inbox, newNoteTitle(t("mobile.capture.newTitle"), new Date()), null);
      }
    } catch {
      // not on a phone (the desktop build of this page), or the plugin is missing: nothing arrived
    } finally {
      taking = false;
    }
  }

  async function vaultOpened(info: VaultInfo) {
    if (info.path !== vaultPath) searchMemo = freshSearch(); // another vault's results
    vaultPath = info.path;
    inbox = info.inbox;
    folders = info.folders;
    restoreOffer = info.restore_offer;
    error = null;
    void readStorageMode();
    void otherDevices.read();
    void readAssistant();
    await refresh();
    await loadToday();
    void takeCaptures();
  }

  /** Whether the assistant tab shows, and the name it goes by; again when the model or settings change. */
  async function readAssistant() {
    try {
      const [model, settings] = await Promise.all([api.modelStatus(), api.settingsGet()]);
      modelMissing = model.installed === null;
      assistantEnabled = assistantOn(model.device_class, !modelMissing);
      assistantName = settings.persona.name;
    } catch {
      assistantEnabled = false; // no model information: the four tabs, as before
    }
  }

  // the model was removed while the assistant showed: back to Today
  $effect(() => {
    if (!assistantEnabled && screen.tab === "assistant") void navigate(() => rootOf("today"));
  });

  async function checkAlarms() {
    try {
      const status = await api.alarmStatus();
      if (status.notifications && status.exact) {
        alarmCard = null;
        return;
      }
      const lists = await Promise.all([api.listTasks("today"), api.listTasks("upcoming")]);
      const hasReminder = lists.flat().some((task) => task.status === "open" && task.notify_at !== null);
      alarmCard = alarmAsk(status, hasReminder, readAnswered(localStorage.getItem(ALARM_ASKS)));
    } catch {
      alarmCard = null; // the reminders still work as far as the phone lets them; nothing to say
    }
  }

  // a task saved here, or one the scheduler changed: the first reminder brings the question
  $effect(() => {
    void (tasksVersion + panelEdits);
    if (vaultPath) void checkAlarms();
  });

  async function answerAlarm(allow: boolean) {
    const ask = alarmCard;
    if (!ask) return;
    answeringAlarm = true;
    try {
      if (allow) await (ask === "notifications" ? api.requestNotifications() : api.openExactAlarmSettings());
      localStorage.setItem(ALARM_ASKS, withAnswered(readAnswered(localStorage.getItem(ALARM_ASKS)), ask));
      await checkAlarms();
    } catch (e) {
      error = failure(e);
    } finally {
      answeringAlarm = false;
    }
  }

  async function readStorageMode() {
    try {
      storageMode = storageModeOf(vaultPath, await api.storageStatus());
    } catch {
      storageMode = null; // only the banner depends on it
    }
  }

  // A refused file operation, or a start that could not read the vault: ask whether the all-files
  // access went away (MOB-VLT-007) and show the way back instead of the error.
  $effect(() => {
    const raw = error && typeof error !== "string" ? error.raw : undefined;
    const path = storageLostSuspect(raw, vaultPath);
    if (!path || lostVault !== null) return;
    void api.mobileStorageLost(path).then((lost) => {
      if (lost) lostVault = path;
    }, () => {});
  });

  async function regrant() {
    if (lostVault === null) return;
    regranting = true;
    regrantDenied = false;
    try {
      const status = await api.requestAllFiles();
      if (!status.all_files) {
        regrantDenied = true;
        return;
      }
      const path = lostVault;
      lostVault = null;
      error = null;
      // a running vault only needs its tree again; one that failed to start is opened now
      if (vaultPath) {
        await resume();
        void otherDevices.read();
        void takeCaptures(); // a share that came while the storage screen was up
      }
      else await vaultOpened(await api.openVault(path));
    } catch (e) {
      error = failure(e);
    } finally {
      regranting = false;
    }
  }

  // The notes stay where they are; a new, empty vault is made in PLA's own storage (the screen says so).
  function switchToAppStorage() {
    lostVault = null;
    error = null;
    wizardProgress = { step: "vault", mode: "app", name: DEFAULT_VAULT_NAME, opened: null };
    wizard = true;
  }

  async function resume() {
    await onResume(editor?.flush, async () => {
      await api.rescanOnResume();
      await refresh();
    }, (e) => (error = failure(e)));
    await loadToday();
  }

  // A phone's folder picker hands back a content:// address, not a folder PLA can read, so the
  // vault is chosen again the wizard's way (mobile plan Task 2.4).
  function chooseVault() {
    wizardProgress = { step: "storage", mode: null, name: DEFAULT_VAULT_NAME, opened: null };
    wizard = true;
  }

  // Settings > Vault > Browse (user test finding Y7): the same way, with the open vault to go back to.
  async function chooseOtherVault() {
    await editor?.close(); // a note that cannot be saved keeps the settings open, with the reason
    closeSettings();
    changingVault = true;
    chooseVault();
  }

  function wizardDone(info: VaultInfo) {
    wizard = false;
    changingVault = false;
    nav.rollback({ tab: "today", stacks: [] }); // every tab's notes may be of the vault before
    apply(nav.current());
    void vaultOpened(info).then(() => tasksVersion++, (e) => (error = failure(e)));
  }

  function wizardCancelled() {
    wizard = false;
    changingVault = false;
    void takeCaptures(); // a share that came meanwhile
  }

  function switchLanguage(l: Lang) {
    setLang(l);
    uiLang = l;
    error = sayAgain(error);
  }

  function anyWindowOpen() {
    return settingsOpen || quickMetric !== null || quickOpen || openNow.tree;
  }

  function openSettings() {
    if (wizard || anyWindowOpen()) return;
    settingsOpen = true;
  }

  function closeSettings() {
    settingsOpen = false;
    void readAssistant(); // the model or the assistant's name may have changed there
  }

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

  async function settingsSwitchVault(path: string) {
    await editor?.close();
    const info = await api.setupVault(path, lang);
    apply(rootOf("today"));
    await vaultOpened(info);
    tasksVersion++;
  }

  async function followLink(target: string) {
    try {
      const opened = await api.openLink(target, notePath);
      if (opened.created) await refresh();
      await openNote(opened.path);
    } catch (e) {
      const { code, detail } = splitError(String(e));
      error = code === "not_a_note" ? tf("links.notANote", { target: detail || target }) : failure(e);
    }
  }

  async function openCited(target: string) {
    const hits = await api.quickOpen(target).catch(() => []);
    const hit = hits.find((h) => fold(h.title) === fold(target) || (h.alias !== null && fold(h.alias) === fold(target))) ?? hits[0];
    if (hit) await openNote(hit.note_path);
  }

  async function suggestLinks(query: string) {
    const hits = (await api.quickOpen(query).catch(() => [])).slice(0, 8);
    const shared = (h: (typeof hits)[number]) => hits.filter((o) => fold(o.title) === fold(h.title)).length > 1;
    return hits.map((h) => ({
      label: h.alias ?? h.title,
      detail: h.note_path.split("/").slice(0, -1).join("/") || null,
      insert: h.alias ?? (shared(h) ? h.note_path.replace(/\.md$/i, "") : h.title),
    }));
  }

  async function searchTag(tag: string) {
    if (await navigate(() => rootOf("notes"))) {
      await tick();
      notesTab?.showTag(tag);
    }
  }

  /** Tree actions move or rename notes: the open note is saved first and followed afterwards. */
  async function treeChange(work: () => Promise<unknown>) {
    if (!(await leaveNote(editor?.close, (e) => (error = failure(e))))) return;
    try {
      await work();
      error = null;
      await refresh();
    } catch (e) {
      error = failure(e, "tree");
    }
    epoch++; // the note may have a new text after a link update
  }

  const treeActions: TreeActions = {
    createNote: async (folder, title, template) => {
      try {
        const rel = template === null ? await api.createNote(folder, title) : await api.createNoteIn(folder, title, template);
        error = null;
        await refresh();
        // a new note is made to be written in: the cursor at its end, the keyboard up (user test O16)
        if (await navigate(() => nav.push(rel, null))) atEnd = true;
      } catch (e) {
        error = failure(e, "tree");
      }
    },
    createFolder: async (parent, name) => {
      try {
        await api.createFolder(parent, name);
        error = null;
        await refresh();
      } catch (e) {
        error = failure(e, "tree");
      }
    },
    renameNote: (path, name, updateLinks) => treeChange(() => api.renameNote(path, name, updateLinks)),
    renameFolder: (path, name) => treeChange(() => api.renameFolder(path, name)),
    move: (path, folder) => treeChange(() => api.moveEntry(path, folder)),
    remove: (path) => treeChange(() => api.deleteEntry(path)),
    linkCount: (path) => api.linkCount(path),
    templates: () => api.listTemplates(),
  };

  onMount(() => {
    document.documentElement.lang = lang;
    void (async () => {
      try {
        const info = await api.startup();
        if (info.language) switchLanguage(info.language);
        wizard = info.show_wizard;
        recovered = info.settings_recovered;
        applyTheme(info.theme);
        error = info.error ? failure(info.error) : null;
        vaultInAppData = info.vault_in_app_data;
        restoreOffer = info.restore_offer;
        inbox = info.inbox ?? "inbox";
        folders = info.folders;
        // asked before `vaultPath` is set: coming to the front meanwhile would read the vault
        lostVault = await lostAtStart(info.vault_path, api.mobileStorageLost, info.error);
        vaultPath = info.vault_path;
        if (vaultPath) {
          void readStorageMode();
          void readAssistant();
          // with the storage lost the screen says so, and what reads the vault waits for `regrant`
          if (lostVault === null) {
            void otherDevices.read();
            await refresh();
            await loadToday();
            void takeCaptures();
          }
        }
      } catch (e) {
        error = failure(e);
      } finally {
        loaded = true;
      }
    })();
    if (!inTauri) {
      history.replaceState(null, ""); // the base entry: back from here leaves the preview
      window.addEventListener("popstate", onPop);
    }
    // The backend cannot see touches, so the page tells it: work PLA starts by itself waits for a
    // minute untouched (MOB-BG-009). Coming to the front counts as a touch.
    const userActive = () => void api.userActive().catch(() => {});
    const active = activityReporter(userActive, Date.now, 5_000);
    for (const name of ACTIVITY_EVENTS) window.addEventListener(name, active, { capture: true, passive: true });
    // The phone may end PLA at any time once it is in the background: what was typed is saved
    // then, and a new day or files changed meanwhile are picked up when it comes back.
    const visibility = () => {
      if (document.visibilityState === "visible") userActive(); // before the model permit opens
      // the model runs on the phone only while PLA is in front or its service runs (İK-19)
      void api.runtimeForeground(document.visibilityState === "visible").catch(() => {});
      if (document.visibilityState === "hidden") void editor?.flush().catch((e) => (error = failure(e)));
      else if (vaultPath && lostVault === null) void resume();
    };
    if (document.visibilityState === "visible") userActive();
    void api.runtimeForeground(document.visibilityState === "visible").catch(() => {});
    document.addEventListener("visibilitychange", visibility);
    const captures = () => document.visibilityState === "visible" && void takeCaptures();
    document.addEventListener("visibilitychange", captures);
    measureKeyboard();
    window.visualViewport?.addEventListener("resize", measureKeyboard);
    window.addEventListener("resize", measureKeyboard);
    const unTree = api.onTreeChanged(() => void refresh());
    const unTasks = api.onTasksChanged(() => tasksVersion++);
    const unAdded = api.onItemsAdded((items) => {
      if (items.some((i) => i.kind === "metric")) metricsVersion++;
    });
    const unProblem = api.onBackgroundProblem((message) => (error = failure(message, "background")));
    const unModel = api.onModelChanged(() => void readAssistant());
    const unRemoved = api.onModelRemoved(() => void readAssistant());
    const unPaused = api.onPausedChanged((p) => (aiPaused = p));
    const unStatus = api.onStatus((s) => (worker = s));
    void api.workerStatus().then((s) => ((aiPaused = s.paused), (worker = s))).catch(() => {});
    return () => {
      window.removeEventListener("popstate", onPop);
      void listenForBack(false);
      document.removeEventListener("visibilitychange", visibility);
      document.removeEventListener("visibilitychange", captures);
      window.visualViewport?.removeEventListener("resize", measureKeyboard);
      window.removeEventListener("resize", measureKeyboard);
      for (const name of ACTIVITY_EVENTS) window.removeEventListener(name, active, { capture: true });
      void unTree.then((f) => f());
      void unTasks.then((f) => f());
      void unAdded.then((f) => f());
      void unProblem.then((f) => f());
      void unModel.then((f) => f());
      void unRemoved.then((f) => f());
      void unPaused.then((f) => f());
      void unStatus.then((f) => f());
    };
  });
</script>

{#snippet markdownStrip(apply: (action: MdAction) => void)}
  {#if keyboard}<MarkdownToolbar onAction={apply} />{/if}
{/snippet}

{#key uiLang}
{#if !loaded}
  <!-- startup: nothing to flash before we know whether the wizard is due -->
{:else if lostVault !== null && !wizard}
  <StorageLost path={lostVault} asking={regranting} denied={regrantDenied} onGrant={() => void regrant()} onAppStorage={switchToAppStorage} />
{:else if wizard}
  <MobileWizard
    bind:this={wizardPage}
    bind:progress={wizardProgress}
    onLang={switchLanguage}
    onFinish={wizardDone}
    onCancel={changingVault ? wizardCancelled : undefined}
    {recovered}
    onDismiss={() => (recovered = false)}
  />
{:else if vaultPath === null}
  <main class="welcome">
    <Logo size={64} />
    <h1>{t("welcome.title")}</h1>
    <p class="pitch">{t("welcome.pitch")}</p>
    {#if recovered}<RecoveredBanner onClose={() => (recovered = false)} />{/if}
    {#if error}<ErrorBanner {error} />{/if}
    <Button variant="primary" icon={FolderOpen} onclick={chooseVault}>{t("welcome.open")}</Button>
  </main>
{:else}
  <div class="phone" class:cramped>
    <TopBar
      {title}
      onBack={keepsBackEntry(screen) ? goBack : null}
      onFind={screen.tab === "notes" && screen.note === null ? () => (quickOpen = true) : null}
      onLinks={notePath !== null ? () => (showLinks = !showLinks) : null}
      onSettings={openSettings}
    />
    <div class="banners">
      <ReminderBanner version={tasksVersion + panelEdits} onChanged={() => tasksVersion++} />
      {#if recovered}<RecoveredBanner onClose={() => (recovered = false)} />{/if}
      {#if error}<ErrorBanner {error} onClose={() => (error = null)} />{/if}
      <OtherDeviceBanner warning={otherDevices} />
      <ModelBanner {worker} phone />
      {#if alarmCard}<AlarmPermission ask={alarmCard} busy={answeringAlarm} onAllow={() => void answerAlarm(true)} onLater={() => void answerAlarm(false)} />{/if}
      {#if vaultInAppData}<Banner kind="warning" icon={CircleAlert} role="alert">{t("vault.inAppData")}</Banner>{/if}
      {#if storageMode === "app"}<Banner kind="warning" icon={CircleAlert}>{t("mobile.appStorage.banner")}</Banner>{/if}
    </div>
    <main class="content">
      {#if screen.tab === "today" && screen.note === null}
        <TodayTasks version={tasksVersion} onOpenSource={(p, text) => void openSource(p, text)} onChanged={() => panelEdits++} />
      {/if}
      {#if notePath !== null}
        {#key `${notePath}#${epoch}`}
          <div class="note">
            <Editor
              bind:this={editor}
              path={notePath}
              {reveal}
              {atEnd}
              onAtEnd={() => void raiseKeyboard(api.showKeyboard, () => keyboard)}
              phone
              bind:menuOpen={blockMenu}
              onSavedCopy={() => void refresh()}
              onOpenLink={(target) => void followLink(target)}
              suggest={suggestLinks}
              onTag={(tag) => void searchTag(tag)}
              onOpenNote={(p) => void openNote(p)}
              onOpenCited={(target) => void openCited(target)}
              toolbar={markdownStrip}
            />
          </div>
        {/key}
        {#if showLinks}
          <div class="sheet" role="region" aria-label={t("mobile.links")}>
            <Backlinks path={notePath} onOpen={(p, line) => void openNote(p, line)} />
          </div>
        {/if}
      {:else if screen.tab === "notes"}
        <NotesTab
          bind:this={notesTab}
          {entries}
          {inbox}
          {folders}
          vault={vaultPath ?? ""}
          actions={treeActions}
          bind:windowOpen={treeDialog}
          bind:menuOpen={treeMenu}
          bind:searchOpen
          bind:memo={searchMemo}
          onOpen={(p, line) => void openNote(p, line)}
        />
      {:else if screen.tab === "tasks"}
        <div class="panel">
          <TaskPanel phone version={tasksVersion} onOpenSource={(p, text) => void openSource(p, text)} onChanged={() => panelEdits++} />
        </div>
      {:else if screen.tab === "metrics"}
        <div class="panel">
          <MetricsView
            bind:selected={metricKind}
            version={metricsVersion + tasksVersion}
            onQuick={() => (quickMetric = { record: null })}
            onEdit={(r) => (quickMetric = { record: r })}
            onOpenSource={(p, text) => void openSource(p, text)}
          />
        </div>
      {/if}
      {#if assistantEnabled}
        <!-- stays mounted, hidden on the other tabs, so an answer goes on while the user looks elsewhere (as on desktop) -->
        {#key vaultPath}
          <div class="panel assistant" hidden={screen.tab !== "assistant" || notePath !== null}>
            <AssistantPanel
              {modelMissing}
              paused={aiPaused}
              modelStarting={worker.model === "starting"}
              {assistantName}
              onOpenNote={(p) => void openNote(p)}
              onOpenLink={(target) => void openCited(target)}
              onShowModel={() => {
                settingsSection = "ai";
                openSettings();
              }}
            />
          </div>
        {/key}
      {/if}
      {#if screen.tab !== "metrics" && screen.tab !== "assistant" && !keyboard}
        <button class="capture" aria-label={t("mobile.capture")} title={t("mobile.capture")} onclick={() => void capture()}>
          <PenLine size={22} aria-hidden="true" />
        </button>
      {/if}
    </main>
    {#if !keyboard}<TabBar {tabs} active={screen.tab} {assistantName} onSelect={selectTab} />{/if}
    <AddedToast onChanged={() => tasksVersion++} onRefused={(e) => (error = e)} />
  </div>
{/if}
{#if quickOpen && !wizard}
  <QuickOpen onOpen={(p) => void openNote(p)} onClose={() => (quickOpen = false)} />
{/if}
{#if quickMetric && !wizard}
  <QuickMetric record={quickMetric.record} onClose={() => (quickMetric = null)} onSaved={() => metricsVersion++} />
{/if}
{#if settingsOpen && !wizard}
  <Settings
    bind:section={settingsSection}
    bind:refocus={settingsRefocus}
    onClose={closeSettings}
    onLanguage={settingsLanguage}
    onTheme={settingsTheme}
    onSwitchVault={settingsSwitchVault}
    onChooseVault={chooseOtherVault}
    onBeforeRestore={async () => void (await editor?.close())}
  />
{/if}
{#if restoreOffer && vaultPath && !wizard}
  <RestoreDialog offer={restoreOffer} onDone={() => (restoreOffer = null)} onBeforeRestore={async () => void (await editor?.close())} />
{/if}
{/key}

<style>
  .phone { height: 100%; display: flex; flex-direction: column; overflow: hidden; background: var(--color-surface-reading); }
  /* however many there are and however large the text, half of the screen stays the note's */
  .banners { flex: none; max-height: 50%; overflow-y: auto; }
  .content { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .note, .panel { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: auto; }
  .panel { padding: var(--space-2); }
  .panel[hidden] { display: none; }
  .assistant { overflow: hidden; padding-bottom: 0; }
  .sheet {
    flex: none; max-height: 45%; overflow-y: auto; padding: var(--space-2) var(--space-3);
    background: var(--color-surface-panel); border-top: 1px solid var(--color-border); box-shadow: var(--shadow-raised);
  }
  .capture {
    position: absolute; right: var(--space-4); bottom: var(--space-4); z-index: 5;
    display: grid; place-items: center; width: calc(var(--size-touch) + var(--space-2)); height: calc(var(--size-touch) + var(--space-2));
    border: 0; border-radius: var(--radius-full); background: var(--color-accent); color: var(--color-on-accent);
    box-shadow: var(--shadow-raised); cursor: pointer;
  }
  .capture:focus-visible { outline: 2px solid var(--color-text); outline-offset: 2px; }
  .welcome { margin: auto; max-width: 26rem; padding: calc(var(--space-8) + var(--safe-top)) var(--space-4) calc(var(--space-8) + var(--safe-bottom)); display: flex; flex-direction: column; align-items: center; gap: var(--space-3); text-align: center; }
  .welcome h1 { margin: var(--space-2) 0 0; font-size: var(--text-2xl); font-weight: 600; }
  .welcome p { margin: 0; }
  .pitch { font-size: var(--text-lg); }
</style>
