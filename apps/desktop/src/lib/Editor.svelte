<script lang="ts">
  import { failure, type Failure } from "./i18n";
  import ErrorBanner from "./ui/ErrorBanner.svelte";
  import { onMount, type Snippet } from "svelte";
  import CircleAlert from "@lucide/svelte/icons/circle-alert";
  import Lock from "@lucide/svelte/icons/lock";
  import { editorExtensions } from "./editorTheme";
  import Banner from "./ui/Banner.svelte";
  import Button from "./ui/Button.svelte";
  import { EditorState, Prec } from "@codemirror/state";
  import { EditorView } from "@codemirror/view";
  import { markdown } from "@codemirror/lang-markdown";
  import { api } from "./api";
  import { NoteDoc } from "./saving";
  import { NoteSession } from "./triggers";
  import { revealRange } from "./tasks";
  import { completionQuery, linkAt, linkRest, snippetRange, tappedLink } from "./links";
  import { tookRoom, type Room } from "./keyboard";
  import { autocompletion, startCompletion, type CompletionContext } from "@codemirror/autocomplete";
  import { applyMd, diff, type MdAction } from "./mdToolbar";
  import { keymap } from "@codemirror/view";
  import { t, tf, tIn } from "./i18n";
  import { blockMenuOpen, blocksExtension, closeBlockMenu, completionIcon, slashCompletion, type BlocksConfig } from "./editorBlocks";
  import { MENU_KINDS, type MenuKind } from "./blocks";
  import { mediaExtension } from "./editorMedia";
  import { system } from "./platform";
  import { ImageCache, mediaError } from "./media";
  import Properties from "./Properties.svelte";
  import DaySummary from "./DaySummary.svelte";
  import type { FrontMatter } from "./api";

  let {
    path,
    reveal = null,
    atEnd = false,
    onAtEnd = () => {},
    phone = false,
    menuOpen = $bindable(false),
    onSavedCopy,
    onOpenLink = () => {},
    suggest = async () => [],
    onTag = () => {},
    onOpenNote = () => {},
    onOpenCited = () => {},
    toolbar,
  }: {
    path: string;
    reveal?: string | null;
    /** The phone's quick capture (MOB-CAP-002): the cursor at the end of the note, keyboard open. */
    atEnd?: boolean;
    /** The cursor is there: the phone brings the keyboard up. */
    onAtEnd?: () => void;
    /** The phone shell: a tap opens a wikilink, and the cursor stays above the keyboard. */
    phone?: boolean;
    /** Whether a line's type menu is open. */
    menuOpen?: boolean;
    onSavedCopy: (rel: string) => void;
    /** FR-EDT-008: Ctrl+click or Ctrl+Enter on a wikilink, a tap on the phone. */
    onOpenLink?: (target: string) => void;
    /** FR-EDT-010: note names for `[[` completion. */
    suggest?: (query: string) => Promise<{ label: string; detail: string | null; insert: string }[]>;
    /** FR-EDT-006: a tag chip in the properties strip was clicked. */
    onTag?: (tag: string) => void;
    /** FR-MEM-006: a source note or a note the day's summary names. */
    onOpenNote?: (path: string) => void;
    onOpenCited?: (target: string) => void;
    /** The phone's Markdown strip (MOB-UI-002), given the function that applies an action. */
    toolbar?: Snippet<[(action: MdAction) => void]>;
  } = $props();

  // FR-EDT-006/007: the strip follows the text as it is typed (a short pause, not every key).
  let meta = $state<FrontMatter>({ state: "none", tags: [], aliases: [], lines: 0 });
  let metaTimer: ReturnType<typeof setTimeout> | undefined;
  function readMeta(text: string, wait: number) {
    clearTimeout(metaTimer);
    metaTimer = setTimeout(() => {
      void api.noteMeta(text).then((m) => !destroyed && (meta = m), () => {});
    }, wait);
  }

  // FR-EDT-016/017: previews come from one cache per open note; its object URLs go with it.
  const images = new ImageCache((target) => api.imageBytes(target));
  const media = mediaExtension({
    cache: images,
    missing: (name) => tf("image.missing", { name }),
    save: async (bytes, name) => (await api.saveImage(bytes, name)).embed,
    saveClipboard: system === "linux" ? async () => (await api.saveClipboardImage()).embed : undefined,
    onError: (e) => {
      const { key, reason } = mediaError(String(e));
      imageError = tf(key, { reason }); // its own state: a save's sync() would clear `error`
    },
  });

  /** The wikilink at a document position, if any. */
  function linkAtPos(v: EditorView, pos: number): string | null {
    const line = v.state.doc.lineAt(pos);
    return linkAt(line.text, pos - line.from);
  }

  /** The wikilink a tap opens, if any: the finger is on its text and it is not being edited. */
  function tappedAt(v: EditorView, event: MouseEvent, pos: number): string | null {
    // beside a link that ends its line, `pos` is the link's end too, but the tap is for the cursor
    if (!(event.target as Element).closest(".cm-wikilink")) return null;
    const line = v.state.doc.lineAt(pos);
    const { from, to } = v.state.selection.main;
    return tappedLink(line.text, pos - line.from, v.hasFocus ? { from: from - line.from, to: to - line.from } : null);
  }

  // a line's type without Markdown: the handle, its menu and `/` (headings UI)
  const blockKey = (kind: MenuKind) => `block.${kind}` as const;
  const blocks: BlocksConfig = {
    label: (kind) => t(blockKey(kind)),
    names: Object.fromEntries(MENU_KINDS.map((k) => [k, [tIn("tr", blockKey(k)), tIn("en", blockKey(k))]])) as Record<MenuKind, string[]>,
    handle: t("block.handle"),
    menu: t("block.menu"),
    hint: t("block.hint"),
  };

  const linkCompletion = autocompletion({
    activateOnTyping: true,
    addToOptions: [completionIcon],
    override: [
      slashCompletion(blocks),
      async (ctx: CompletionContext) => {
        const line = ctx.state.doc.lineAt(ctx.pos);
        const found = completionQuery(line.text.slice(0, ctx.pos - line.from));
        if (!found) return null;
        // inside an existing link, the rest of its name is replaced too (links final review M3)
        const rest = linkRest(line.text.slice(ctx.pos - line.from));
        const names = await suggest(found.query);
        return {
          from: line.from + found.offset,
          to: ctx.pos + rest.length,
          filter: false,
          options: names.map((n) => ({ label: n.label, detail: n.detail ?? undefined, apply: rest.closed ? n.insert : `${n.insert}]]` })),
        };
      },
    ],
  });

  let host: HTMLDivElement | undefined = $state();
  let view: EditorView | undefined;
  let session: NoteSession | undefined;
  let doc: NoteDoc | undefined;
  let destroyed = false;
  let readOnly = $state(false);
  let blockMenu = $state(false);
  $effect(() => {
    menuOpen = blockMenu;
  });
  let problem = $state<"conflict" | "missing" | null>(null);
  /** "Take the external version" was pressed once: the second press discards what the user wrote. */
  let confirmTake = $state(false);
  let error = $state<string | Failure | null>(null);
  let imageError = $state<string | null>(null);

  function sync() {
    problem = doc?.problem ?? null;
    error = doc?.error ? failure(doc.error) : null; // the save model keeps the raw code; it is said here
  }

  /** `outsideChange`: reloading because the file changed outside PLA while the text was saved. */
  async function load(outsideChange = false): Promise<void> {
    const note = await api.readNote(path);
    if (destroyed) return;
    // Typed while the outside version was being read: that text is not thrown away, it is a
    // conflict like any other (code review 2026-11-14)
    if (outsideChange && doc?.dirty) {
      doc.externalChange();
      return;
    }
    confirmTake = false;
    readOnly = note.read_only;
    view?.destroy();
    blockMenu = false; // a menu open in the old view went with it
    view = new EditorView({
      parent: host!,
      state: EditorState.create({
        doc: note.text,
        extensions: [
          ...editorExtensions(),
          markdown(),
          EditorView.lineWrapping,
          EditorState.readOnly.of(note.read_only),
          EditorView.updateListener.of((u) => {
            blockMenu = blockMenuOpen(u.state);
            if (u.docChanged) {
              session?.edited();
              readMeta(u.state.doc.toString(), 400);
            }
          }),
          EditorView.domEventHandlers({
            blur: () => {
              void session?.blurred();
            },
            mousedown: (event, v) => {
              const held = event.ctrlKey || event.metaKey;
              if (!held && !phone) return false;
              const pos = v.posAtCoords({ x: event.clientX, y: event.clientY });
              // a long press sends no mousedown, so selecting text stays the system's
              const target = pos === null ? null : held ? linkAtPos(v, pos) : tappedAt(v, event, pos);
              if (!target) return false;
              event.preventDefault();
              onOpenLink(target);
              return true;
            },
          }),
          // above the default keymap, whose Mod-Enter inserts a blank line
          Prec.high(keymap.of([
            {
              key: "Mod-Enter",
              run: (v) => {
                const target = linkAtPos(v, v.state.selection.main.head);
                if (target) onOpenLink(target);
                return target !== null;
              },
            },
          ])),
          linkCompletion,
          blocksExtension(blocks),
          media,
        ],
      }),
    });
    const current = view;
    const saveApi = { save: api.saveNote, saveCopy: api.saveCopy };
    doc = new NoteDoc(path, note.text, note.hash, () => current.state.doc.toString(), saveApi, sync);
    session = new NoteSession(path, () => doc!.save(), (p) => void api.queueNote(p));
    sync();
    readMeta(note.text, 0);
    if (reveal) {
      // a search result hands over its snippet (marked), anything else the text of the block
      const range = reveal.includes("\u0002") ? snippetRange(note.text, reveal) : revealRange(note.text, reveal);
      if (range) {
        current.dispatch({ selection: range, scrollIntoView: true });
        current.focus(); // show the selected source line (FR-TSK-017)
      }
    } else if (atEnd && !note.read_only) {
      current.dispatch({ selection: { anchor: current.state.doc.length }, scrollIntoView: true });
      current.focus();
      onAtEnd();
    }
    if (wantsFocus) current.focus();
    wantsFocus = false;
  }

  /** The phone app going to the background: saves what was typed without leaving the note and
   * queues it if edited, so the runtime service finishes it there (mobile M3 Task 3.5). */
  export async function flush(): Promise<void> {
    if (readOnly) return;
    await session?.hidden();
  }

  let wantsFocus = false; // asked before the note was read
  /** The cursor into the text: after Ctrl+O, or when a closed window had nothing to go back to. */
  export function focus() {
    if (view) view.focus();
    else wantsFocus = true;
  }

  /** The phone's back closes the line's type menu, as Esc does. */
  export function closeMenu() {
    if (view) closeBlockMenu(view);
  }

  /** Leaving the note: save, queue it if edited, and never drop text (a copy is written if needed). */
  export async function close(): Promise<void> {
    if (readOnly) return;
    await session?.close();
    const copy = await doc?.leave();
    if (copy) onSavedCopy(copy);
  }

  /** Discards the user's unsaved text; asked twice, as nothing keeps a copy of it. */
  async function takeExternal(): Promise<void> {
    if (!confirmTake) {
      confirmTake = true;
      return;
    }
    await load();
  }

  async function keepMineAsCopy(): Promise<void> {
    try {
      const copy = await doc?.leave();
      if (copy) onSavedCopy(copy);
      if (problem === "conflict") await load();
    } catch (e) {
      error = failure(e);
    }
  }

  /** A toolbar button: the change goes in as typing would (one undo step), the keyboard stays. */
  function applyAction(action: MdAction) {
    if (!view || readOnly) return;
    const { from, to } = view.state.selection.main;
    const old = view.state.doc.toString();
    const next = applyMd(old, from, to, action);
    view.dispatch({ changes: diff(old, next.doc), selection: { anchor: next.from, head: next.to }, scrollIntoView: true, userEvent: "input" });
    view.focus();
    if (action === "link" && from === to) startCompletion(view); // `[[` typed: offer the notes
  }

  /**
   * MOB-UI-002: the keyboard comes up after the cursor was placed (quick capture, a source line) and
   * covers it. When the text loses room, the cursor or the selected block is scrolled back into it.
   * Only a scroll: the text, the selection and a word being composed are not touched.
   */
  function keepCursorInSight(editor: HTMLElement): () => void {
    const measure = (): Room => ({ page: window.innerHeight, editor: editor.clientHeight });
    let room = measure();
    const watch = new ResizeObserver(() => {
      const before = room;
      room = measure();
      if (view?.hasFocus && tookRoom(before, room)) view.dispatch({ effects: EditorView.scrollIntoView(view.state.selection.main) });
    });
    watch.observe(editor);
    return () => watch.disconnect();
  }

  onMount(() => {
    load().catch((e) => (error = failure(e)));
    const stopWatching = phone ? keepCursorInSight(host!) : null;
    const unChanged = api.onNoteChanged((changed) => {
      if (changed !== path || !doc) return;
      if (doc.externalChange() === "reload") void load(true); // clean: show the outside version at once
    });
    return () => {
      destroyed = true;
      clearTimeout(metaTimer);
      stopWatching?.();
      view?.destroy();
      images.dispose();
      void unChanged.then((f) => f());
    };
  });
</script>

{#if readOnly}<Banner kind="warning" icon={Lock}>{t("editor.readOnly")}</Banner>{/if}
{#if problem === "conflict"}
  <Banner kind="danger" icon={CircleAlert} role="alert">
    {t("conflict.message")}
    {#snippet actions()}
      <Button variant={confirmTake ? "danger" : "secondary"} onclick={takeExternal}>{t(confirmTake ? "conflict.takeExternalConfirm" : "conflict.takeExternal")}</Button>
      <Button variant="primary" onclick={keepMineAsCopy}>{t("conflict.keepMine")}</Button>
    {/snippet}
  </Banner>
{:else if problem === "missing"}
  <Banner kind="danger" icon={CircleAlert} role="alert">
    {t("missing.message")}
    {#snippet actions()}
      <Button variant="primary" onclick={keepMineAsCopy}>{t("conflict.keepMine")}</Button>
    {/snippet}
  </Banner>
{/if}
{#if error}<ErrorBanner {error} />{/if}
{#if imageError}
  <Banner kind="warning" icon={CircleAlert} role="alert">
    {imageError}
    {#snippet actions()}<Button onclick={() => (imageError = null)}>{t("image.dismiss")}</Button>{/snippet}
  </Banner>
{/if}
<DaySummary {path} {onOpenNote} {onOpenCited} />
<Properties {meta} {onTag} />
<div class="editor" bind:this={host}></div>
{#if toolbar && !readOnly}{@render toolbar(applyAction)}{/if}

<style>
  .editor { flex: 1; overflow: auto; }
  .editor :global(.cm-editor) { height: 100%; }
</style>
