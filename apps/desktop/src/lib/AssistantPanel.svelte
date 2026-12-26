<script lang="ts">
  import { onMount, tick } from "svelte";
  import Bot from "@lucide/svelte/icons/bot";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import FileText from "@lucide/svelte/icons/file-text";
  import Paperclip from "@lucide/svelte/icons/paperclip";
  import Send from "@lucide/svelte/icons/send-horizontal";
  import Square from "@lucide/svelte/icons/square";
  import Trash from "@lucide/svelte/icons/trash-2";
  import { api, type ImportedPdf } from "./api";
  import { noteName } from "./links";
  import { failure, lang, say, t, tf, type Key } from "./i18n";
  import { APP_VERSION, canReport, reportMail } from "./report";
  import { answerParts, apply, qaError, shown, started, toolLine, warmDue, workingKey, type QaEvent, type ShownTurn } from "./qa";
  import Button from "./ui/Button.svelte";
  import IconButton from "./ui/IconButton.svelte";

  // FR-QA-001…016, owner decision (2026-10-07): the assistant is the right panel's first tab and
  // its default; the panel widens while it shows. It stays mounted (hidden on the other tabs), so
  // an answer goes on, and is seen, while the user looks at the tasks.
  let {
    modelMissing,
    notesOnly = false,
    paused = false,
    modelStarting = false,
    assistantName = "",
    onOpenNote,
    onOpenLink,
    onShowModel,
  }: {
    modelMissing: boolean;
    /** The user chose "notes only" here (MOB-VLT-006): that is why there is no model. */
    notesOnly?: boolean;
    /** Background AI paused: no read-ahead (and none counted, so it comes once resumed). */
    paused?: boolean;
    /** llama-server is reading the model file: a question waits for that first. */
    modelStarting?: boolean;
    /** The name the user gave the assistant ("" = the default title). */
    assistantName?: string;
    onOpenNote: (path: string) => void;
    onOpenLink: (target: string) => void;
    onShowModel: () => void;
  } = $props();

  // FR-QA-017: the model reads what every question shares while the user types
  let lastWarm: number | null = null;
  function warm() {
    if (modelMissing || paused || !warmDue(lastWarm, Date.now())) return;
    lastWarm = Date.now();
    void api.qaWarm().catch(() => {});
  }

  /** Ctrl+K: the question box. */
  export function focus() {
    input?.focus();
    void scrollDown();
  }

  let turns = $state<ShownTurn[]>([]);
  let question = $state("");
  let newTopic = $state(false); // the next question starts a new topic
  let confirmClear = $state(false);
  let notice = $state<string | null>(null);
  let input: HTMLTextAreaElement | undefined = $state();
  let list: HTMLDivElement | undefined = $state();

  // Events can come before `qaAsk` returns the turn id (a quick failure): kept until it does (I7).
  let early: QaEvent[] = [];

  const live = $derived(turns.find((x) => x.status === "running") ?? null);

  async function scrollDown() {
    await tick();
    list?.scrollTo({ top: list.scrollHeight });
  }

  async function load() {
    turns = (await api.qaHistory().catch(() => [])).map(shown);
    void scrollDown();
  }

  async function send() {
    const q = question.trim();
    if (!q || live) return;
    notice = null;
    try {
      const id = await api.qaAsk(q, newTopic);
      let turn = started(id, q, newTopic);
      for (const e of early.filter((x) => x.turn_id === id)) turn = apply(turn, e);
      early = [];
      turns = [...turns, turn];
      question = "";
      newTopic = false;
      void scrollDown();
    } catch (e) {
      notice = say(failure(e, "qa")); // its own codes (no model, busy) or a general one (M6)
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void send();
    }
  }

  async function undo(turn: ShownTurn, index: number) {
    try {
      await api.qaUndo(turn.turn_id, index);
      turns = turns.map((x) =>
        x.turn_id !== turn.turn_id ? x : { ...x, tools: x.tools.map((r, i) => (i === index ? { ...r, undo: null, result: { ...r.result, undone: true } } : r)) },
      );
    } catch (e) {
      notice = tf("qa.error.undo", { reason: say(failure(e)) });
    }
  }

  /** Saves in flight, by "turn:index": a second click must not send a second save (final review M4). */
  let saving = $state<string[]>([]);

  /** The owner's decision a: a suggested note is written only now. */
  async function save(turn: ShownTurn, index: number) {
    const key = `${turn.turn_id}:${index}`;
    if (saving.includes(key)) return;
    saving = [...saving, key];
    try {
      const note = await api.qaSaveSuggestion(turn.turn_id, index);
      turns = turns.map((x) =>
        x.turn_id !== turn.turn_id ? x : { ...x, tools: x.tools.map((r, i) => (i === index ? { ...r, undo: { kind: "note", id: note }, result: { ...r.result, saved: note } } : r)) },
      );
    } catch (e) {
      notice = tf("qa.error.save", { reason: say(failure(e)) });
    } finally {
      saving = saving.filter((k) => k !== key);
    }
  }

  // PDF import: a PDF dropped on the panel (or picked with the paperclip) becomes a note in sources/.
  // Its line shows after the turn it came after; it is not kept across restarts (the note is).
  type PdfItem = { id: number; after: number; name: string; status: "reading" | "done" | "failed"; result?: ImportedPdf; error?: string };
  let pdfs = $state<PdfItem[]>([]);
  let pdfId = 0;
  let picker: HTMLInputElement | undefined = $state();
  let dragging = $state(false);

  const isPdf = (f: File) => f.type === "application/pdf" || /\.pdf$/i.test(f.name);

  async function addPdfs(files: File[]) {
    notice = null;
    for (const file of files) {
      if (!isPdf(file)) {
        notice = tf("qa.error.import", { name: file.name, reason: t("pdf.error.not_pdf") });
        continue;
      }
      const id = ++pdfId;
      pdfs = [...pdfs, { id, after: turns.length, name: file.name, status: "reading" }];
      void scrollDown();
      try {
        const result = await api.importPdf(new Uint8Array(await file.arrayBuffer()), file.name);
        pdfs = pdfs.map((p) => (p.id === id ? { ...p, status: "done", result } : p));
      } catch (e) {
        pdfs = pdfs.map((p) => (p.id === id ? { ...p, status: "failed", error: say(failure(e, "pdf")) } : p));
      }
      void scrollDown();
    }
  }

  function picked(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const files = [...(el.files ?? [])];
    el.value = ""; // the same file can be picked again
    void addPdfs(files);
  }

  function dragover(e: DragEvent) {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    dragging = true;
  }

  function dragleave(e: DragEvent) {
    if (!(e.currentTarget as Node).contains(e.relatedTarget as Node | null)) dragging = false;
  }

  function dropped(e: DragEvent) {
    dragging = false;
    if (!e.dataTransfer?.files.length) return;
    e.preventDefault();
    void addPdfs([...e.dataTransfer.files]);
  }

  async function clear() {
    confirmClear = false;
    try {
      await api.qaClear();
      turns = [];
      pdfs = [];
    } catch (e) {
      notice = say(failure(e, "qa")); // its own codes (no model, busy) or a general one (M6)
    }
  }

  function startTopic() {
    newTopic = true;
    input?.focus();
  }

  function panelKey(e: KeyboardEvent) {
    if (e.key === "Escape" && confirmClear) {
      e.preventDefault();
      confirmClear = false;
    }
  }

  const name = noteName;
  // the reason comes as a code too (M6 final review): said, never the model server's English
  const turnFailure = (turn: ShownTurn) => (turn.error ? tf(qaError(turn.error.code), { detail: say(failure(turn.error.detail)) }) : "");

  onMount(() => {
    void load();
    const un = api.onQaEvent((e) => {
      if (!turns.some((x) => x.turn_id === e.turn_id)) early = [...early.slice(-50), e];
      turns = turns.map((x) => apply(x, e));
      if (e.kind === "token" || e.kind === "tool" || e.kind === "done") void scrollDown();
    });
    // the phone's model stops when PLA is left: back again, the next key or tap reads ahead anew
    const left = () => document.visibilityState === "hidden" && (lastWarm = null);
    document.addEventListener("visibilitychange", left);
    return () => {
      document.removeEventListener("visibilitychange", left);
      void un.then((f) => f());
    };
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="assistant"
  class:dragging
  role="region"
  aria-label={assistantName || t("qa.title")}
  onkeydown={panelKey}
  ondragover={dragover}
  ondragleave={dragleave}
  ondrop={dropped}
>
    {#if dragging}<div class="dropzone" aria-hidden="true"><Paperclip size={22} strokeWidth={1.75} />{t("qa.dropPdf")}</div>{/if}
    <header>
      <Button variant="quiet" onclick={startTopic} disabled={newTopic} title={t("qa.newTopicHint")}>{t("qa.newTopic")}</Button>
      <IconButton icon={Trash} label={t("qa.clear")} onclick={() => (confirmClear = true)} disabled={turns.length === 0 || live !== null} />
    </header>
    {#if confirmClear}
      <div class="confirm" role="alertdialog" aria-label={t("qa.clear")}>
        <span>{t("qa.clearConfirm")}</span>
        <Button variant="quiet" onclick={() => (confirmClear = false)}>{t("qa.cancel")}</Button>
        <Button variant="danger" onclick={() => void clear()}>{t("qa.clearYes")}</Button>
      </div>
    {/if}

    <div class="turns" bind:this={list} aria-live="polite">
      {#snippet pdfRows(after: number)}
        {#each pdfs.filter((p) => p.after === after) as item (item.id)}
          <div class="tool" class:failed={item.status === "failed"}>
            {#if item.status === "done" && item.result}
              <span class="imported">
                <button class="link" onclick={() => onOpenNote(item.result!.note)}>{tf("qa.imported", { name: name(item.result.note), pages: item.result.pages })}</button>
                <small>{t("qa.importedHint")}</small>
              </span>
            {:else if item.status === "failed"}
              <span>{tf("qa.error.import", { name: item.name, reason: item.error ?? "" })}</span>
            {:else}
              <span class="working">{tf("qa.importing", { name: item.name })}</span>
            {/if}
          </div>
        {/each}
      {/snippet}
      {#if turns.length === 0 && pdfs.length === 0}
        <div class="empty">
          <Bot size={28} strokeWidth={1.5} aria-hidden="true" />
          <h3>{t("qa.emptyTitle")}</h3>
          <p>{t("qa.emptyBody")}</p>
        </div>
      {/if}
      {@render pdfRows(0)}
      {#each turns as turn, n (turn.turn_id)}
        {#if turn.new_topic && n > 0}<div class="topic" role="separator">{t("qa.topicStart")}</div>{/if}
        <article class="turn">
          <p class="question">{turn.question}</p>
          {#each turn.tools as record, i (i)}
            {@const line = toolLine(record)}
            <div class="tool" class:failed={!record.ok} class:offer={record.tool === "suggest_note" && !record.result?.saved}>
              {#if record.result?.saved && !record.result?.undone}
                <button class="link" onclick={() => onOpenNote(String(record.result?.saved))}>{tf(line.key, line.values)}</button>
              {:else}
                <span title={record.ok ? undefined : (record.error ?? undefined)}>{tf(line.key, line.values)}</span>
              {/if}
              {#if record.tool === "suggest_note" && !record.result?.saved && !record.result?.undone && turn.status !== "running"}
                <Button variant="primary" icon={FileText} disabled={saving.includes(`${turn.turn_id}:${i}`)} onclick={() => void save(turn, i)}>{t("qa.save")}</Button>
              {:else if record.result?.undone}
                <span class="undone">{t("qa.undone")}</span>
              {:else if record.undo && turn.status !== "running"}
                <Button variant="quiet" onclick={() => void undo(turn, i)}>{t("qa.undo")}</Button>
              {/if}
            </div>
          {/each}
          {#if turn.answer}
            <p class="answer">
              {#each answerParts(turn.answer) as part, i (i)}
                {#if part.link}<button class="link" onclick={() => onOpenLink(part.link!)}>{part.text}</button>{:else}{part.text}{/if}
              {/each}
            </p>
            {#if turn.status !== "running" && canReport()}
              <button class="report" title={t("report.hint")} onclick={() => void api.openMail(reportMail({ kind: "answer", text: turn.answer, appVersion: APP_VERSION, lang })).catch(() => undefined)}>{t("report.action")}</button>
            {/if}
          {/if}
          {#if turn.status === "running" && turn.working !== undefined}
            <p class="working">{t(workingKey(turn.working, modelStarting))}</p>
          {/if}
          {#if turn.status === "stopped"}<p class="muted">{t("qa.stopped")}</p>{/if}
          {#if turn.status === "failed"}<p class="error"><CircleAlert size={14} strokeWidth={2} aria-hidden="true" />{turnFailure(turn)}</p>{/if}
          {#if turn.sources.length}
            <div class="sources">
              <span>{t("qa.sources")}</span>
              {#each turn.sources as path (path)}
                <button class="source" title={path} onclick={() => onOpenNote(path)}><FileText size={12} strokeWidth={2} aria-hidden="true" />{name(path)}</button>
              {/each}
            </div>
          {/if}
        </article>
        {@render pdfRows(n + 1)}
      {/each}
      {#if newTopic && turns.length}<div class="topic" role="separator">{t("qa.topicStart")}</div>{/if}
    </div>

    <footer>
      {#if modelMissing}
        <div class="nomodel">
          <span>{t(notesOnly ? "qa.notesOnly" : "qa.error.no_model")}</span>
          {#if !notesOnly}<Button variant="primary" onclick={onShowModel}>{t("qa.download")}</Button>{/if}
        </div>
      {/if}
      {#if notice}<p class="error" role="alert"><CircleAlert size={14} strokeWidth={2} aria-hidden="true" />{notice}</p>{/if}
      <div class="ask">
        <input bind:this={picker} type="file" accept=".pdf,application/pdf" multiple hidden onchange={picked} />
        <IconButton icon={Paperclip} label={t("qa.attach")} onclick={() => picker?.click()} />
        <textarea
          bind:this={input}
          bind:value={question}
          rows="2"
          maxlength="2000"
          placeholder={t("qa.placeholder")}
          aria-label={t("qa.placeholder")}
          onkeydown={keydown}
          onfocus={warm}
          oninput={warm}
          disabled={modelMissing}
        ></textarea>
        {#if live}
          <Button icon={Square} onclick={() => void api.qaStop()}>{t("qa.stop")}</Button>
        {:else}
          <Button variant="primary" icon={Send} onclick={() => void send()} disabled={!question.trim() || modelMissing}>{t("qa.send")}</Button>
        {/if}
      </div>
    </footer>
</div>

<style>
  .assistant { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .dropzone {
    position: absolute; inset: 0; z-index: 5; pointer-events: none; display: flex; flex-direction: column; align-items: center; justify-content: center;
    gap: var(--space-2); border: 2px dashed var(--color-accent); border-radius: var(--radius-lg); background: var(--color-accent-subtle);
    color: var(--color-text); font-size: var(--text-md);
  }
  .imported { display: flex; flex-direction: column; gap: 2px; }
  .imported small { color: var(--color-text-muted); font-size: var(--text-xs); }
  header { display: flex; align-items: center; justify-content: flex-end; gap: var(--space-1); padding: var(--space-1) 0; }
  .confirm {
    display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); padding: var(--space-2) var(--space-4);
    background: var(--color-danger-subtle); font-size: var(--text-sm);
  }
  .confirm span { flex: 1 1 12rem; }
  .turns { flex: 1; min-height: 0; overflow-y: auto; padding: var(--space-2) var(--space-1) var(--space-4); display: flex; flex-direction: column; gap: var(--space-4); }
  .empty { margin: auto; max-width: 22rem; text-align: center; color: var(--color-text-muted); display: flex; flex-direction: column; align-items: center; gap: var(--space-2); }
  .empty h3 { margin: 0; color: var(--color-text); font-size: var(--text-md); }
  .empty p { margin: 0; font-size: var(--text-sm); }
  .turn { display: flex; flex-direction: column; gap: var(--space-2); }
  .question {
    align-self: flex-end; max-width: 85%; margin: 0; padding: var(--space-2) var(--space-3); white-space: pre-wrap;
    background: var(--color-accent-subtle); border-radius: var(--radius-lg); font-size: var(--text-md);
  }
  .report { align-self: flex-start; background: none; border: 0; padding: 0; cursor: pointer; font-size: var(--text-sm); color: var(--color-link); }
  .answer { margin: 0; white-space: pre-wrap; line-height: 1.6; font-size: var(--text-md); }
  .link { border: 0; padding: 0; background: none; font: inherit; color: var(--color-link); text-decoration: underline; text-decoration-color: var(--color-link-underline); text-underline-offset: 3px; cursor: pointer; }
  .tool {
    display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3);
    border-left: 2px solid var(--color-accent); background: var(--color-surface-panel); border-radius: var(--radius-sm); font-size: var(--text-sm);
  }
  .tool.failed { border-left-color: var(--color-danger); }
  .tool.offer { background: var(--color-accent-subtle); }
  .undone { color: var(--color-text-muted); }
  .working, .muted { margin: 0; color: var(--color-text-muted); font-size: var(--text-sm); }
  .working { animation: pulse 1.4s ease-in-out infinite; }
  @media (prefers-reduced-motion: reduce) { .working { animation: none; } }
  @keyframes pulse { 50% { opacity: 0.5; } }
  .error { display: flex; align-items: center; gap: var(--space-1); margin: 0; color: var(--color-danger); font-size: var(--text-sm); }
  .sources { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-1); font-size: var(--text-sm); color: var(--color-text-muted); }
  .source {
    display: inline-flex; align-items: center; gap: 2px; padding: 1px var(--space-2); border: 1px solid var(--color-border); border-radius: var(--radius-sm);
    background: var(--color-surface-panel); color: var(--color-link); font: inherit; cursor: pointer;
  }
  .topic { display: flex; align-items: center; gap: var(--space-2); color: var(--color-text-muted); font-size: var(--text-xs); }
  .topic::before, .topic::after { content: ""; flex: 1; border-top: 1px solid var(--color-border); }
  footer { border-top: 1px solid var(--color-border); padding: var(--space-3) 0; display: flex; flex-direction: column; gap: var(--space-2); }
  .nomodel { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); font-size: var(--text-sm); color: var(--color-warning); }
  .ask { display: flex; align-items: flex-end; gap: var(--space-2); }
  textarea {
    flex: 1; resize: none; max-height: 10rem; font: inherit; font-size: var(--text-md); color: var(--color-text);
    background: var(--color-surface-raised); border: 1px solid var(--color-border-strong); border-radius: var(--radius-md); padding: var(--space-2);
  }
  textarea:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -1px; }
</style>
