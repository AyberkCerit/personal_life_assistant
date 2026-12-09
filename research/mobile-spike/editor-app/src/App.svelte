<script lang="ts">
  // Android plan Task 0.7: the desktop editor's CodeMirror setup in a Tauri Android web view,
  // without Tauri commands. Notes for [[ completion are made up.
  import { onMount } from "svelte";
  import { EditorState } from "@codemirror/state";
  import { EditorView } from "@codemirror/view";
  import { markdown } from "@codemirror/lang-markdown";
  import { autocompletion, type CompletionContext } from "@codemirror/autocomplete";
  import { editorExtensions } from "$lib/editorTheme";
  import { blocksExtension, completionIcon, slashCompletion, type BlocksConfig } from "$lib/editorBlocks";
  import { MENU_KINDS, type MenuKind } from "$lib/blocks";
  import { completionQuery, linkRest } from "$lib/links";
  import { t, tIn } from "$lib/i18n";

  const NOTES = ["Alışveriş listesi", "Günlük", "İş görüşmesi", "Öğle yemeği", "Şirket toplantısı", "Çalışma planı"];
  const blockKey = (kind: MenuKind) => `block.${kind}` as const;
  const blocks: BlocksConfig = {
    label: (kind) => t(blockKey(kind)),
    names: Object.fromEntries(MENU_KINDS.map((k) => [k, [tIn("tr", blockKey(k)), tIn("en", blockKey(k))]])) as Record<MenuKind, string[]>,
    handle: t("block.handle"),
    menu: t("block.menu"),
    hint: t("block.hint"),
  };
  const completion = autocompletion({
    activateOnTyping: true,
    addToOptions: [completionIcon],
    override: [
      slashCompletion(blocks),
      async (ctx: CompletionContext) => {
        const line = ctx.state.doc.lineAt(ctx.pos);
        const found = completionQuery(line.text.slice(0, ctx.pos - line.from));
        if (!found) return null;
        const rest = linkRest(line.text.slice(ctx.pos - line.from));
        const q = found.query.toLocaleLowerCase("tr");
        return {
          from: line.from + found.offset,
          to: ctx.pos + rest.length,
          filter: false,
          options: NOTES.filter((n) => n.toLocaleLowerCase("tr").includes(q)).map((n) => ({ label: n, apply: rest.closed ? n : `${n}]]` })),
        };
      },
    ],
  });

  const START = ["# Deneme notu", "", "Buraya Türkçe yaz: ı İ ğ Ğ ş Ş ç Ç ö Ö ü Ü.", "", "- [ ] yarın 9da dişçi", "- [[Günlük]] bağlantısı", ""];
  const LONG = Array.from({ length: 80 }, (_, i) => `${i + 1}. satır: uzun notta imleç klavyenin üstünde kalmalı.`);

  let host: HTMLDivElement | undefined = $state();
  let chars = $state(0);
  let text = $state("");
  let view: EditorView | undefined;

  onMount(() => {
    view = new EditorView({
      parent: host!,
      state: EditorState.create({
        doc: [...START, ...LONG].join("\n"),
        extensions: [
          ...editorExtensions(),
          markdown(),
          EditorView.lineWrapping,
          completion,
          blocksExtension(blocks),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) chars = u.state.doc.length;
          }),
        ],
      }),
    });
    chars = view.state.doc.length;
    return () => view?.destroy();
  });

  // What the file would contain: the first lines, with code points, to compare with the desktop.
  function show() {
    const first = view!.state.doc.toString().split("\n").slice(0, 6).join("\n");
    text = [...first].map((c) => (c.charCodeAt(0) > 127 ? `${c}(U+${c.codePointAt(0)!.toString(16).toUpperCase()})` : c)).join("");
  }
</script>

<main>
  <div class="bar">
    <span>{chars} karakter</span>
    <button onclick={() => view?.dispatch(view.state.update({ changes: { from: 0, to: view.state.doc.length, insert: [...START, ...LONG].join("\n") } }))}>Sıfırla</button>
    <button onclick={show}>İçeriği göster</button>
  </div>
  {#if text}<pre>{text}</pre>{/if}
  <div class="editor" bind:this={host}></div>
</main>

<style>
  main { display: flex; flex-direction: column; height: 100vh; height: 100dvh; }
  .bar { display: flex; gap: 8px; align-items: center; padding: 8px; border-bottom: 1px solid var(--border, #ccc); }
  .bar span { flex: 1; }
  pre { max-height: 30vh; overflow: auto; white-space: pre-wrap; margin: 0; padding: 8px; font-size: 12px; }
  .editor { flex: 1; min-height: 0; overflow: auto; }
  .editor :global(.cm-editor) { height: 100%; }
</style>
