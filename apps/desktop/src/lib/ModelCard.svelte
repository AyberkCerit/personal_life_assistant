<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import Download from "@lucide/svelte/icons/download";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import Pause from "@lucide/svelte/icons/pause";
  import Play from "@lucide/svelte/icons/play";
  import { api, inTauri, type DownloadState, type FoundModel, type ModelStatus } from "./api";
  import { failure, lang, say, t, type Key } from "./i18n";
  import { downloadFailureText, formatBytes, progressLine } from "./modelText";
  import { describeError } from "./settings";
  import Button from "./ui/Button.svelte";

  let { status, onDone }: { status: ModelStatus; onDone: () => void } = $props();
  let confirming = $state(false);
  // Starts from the status the banner fetched; later changes arrive as events.
  let download = $state<DownloadState | null>(untrack(() => status.download));
  let localError = $state<string | null>(null);
  // FR-MDL-008: models other tools already downloaded, so nobody has to download twice
  let found = $state<FoundModel[]>([]);
  const m = $derived(status.recommended);
  const hasRecommended = $derived(found.some((f) => f.recommended));
  const SOURCES: Record<FoundModel["source"], string> = { pla: "PLA", ollama: "Ollama", lm_studio: "LM Studio", hugging_face: "Hugging Face", gpt4_all: "GPT4All", jan: "Jan", llama_cpp: "llama.cpp" };

  const failureText = $derived(download?.state === "failed" ? downloadFailureText(download.failure, lang) : "");

  async function start() {
    confirming = false;
    localError = null;
    try {
      await api.modelDownloadStart();
    } catch (e) {
      localError = say(describeError(e)); // e.g. "already running" (final review I4)
    }
  }

  async function chooseFile() {
    localError = null;
    try {
      const picked = inTauri ? await open({ filters: [{ name: "GGUF", extensions: ["gguf"] }] }) : "C:/Modeller/gemma.gguf";
      if (typeof picked === "string") await useFile(picked);
    } catch (e) {
      localError = say(failure(e)); // the dialog itself did not open
    }
  }

  async function useFile(picked: string) {
    localError = null;
    try {
      await api.modelUseLocal(picked);
      onDone();
    } catch (e) {
      // its own codes say what is wrong with the file; anything else (saving the choice) is general
      const code = ["not_found", "incomplete", "not_gguf"].find((c) => String(e).startsWith(c));
      localError = code ? t(`model.error.${code}` as Key) : say(failure(e));
    }
  }

  onMount(() => {
    api.modelScan().then((f) => (found = f)).catch(() => {}); // a failed scan only hides the list
    const un = api.onModelDownload((s) => {
      download = s;
      if (s.state === "done") setTimeout(onDone, 3000);
    });
    return () => void un.then((f) => f());
  });
</script>

<div class="card">
  {#if download?.state === "running"}
    {@const p = download.progress}
    {#if p.received >= p.total}
      <p role="status">{t("model.verifying")}</p>
    {:else}
      <div class="bar" role="progressbar" aria-label={t("model.status")} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.floor((p.received / p.total) * 100)}>
        <span style:width={`${(p.received / p.total) * 100}%`}></span>
      </div>
      <p class="line">{progressLine(p, lang)}</p>
      <div class="actions"><Button icon={Pause} onclick={() => void api.modelDownloadPause()}>{t("model.pause")}</Button></div>
    {/if}
  {:else if download?.state === "done"}
    <p role="status">{t("model.ready")}</p>
  {:else if confirming}
    <dl>
      <dt>{m.name}</dt><dd></dd>
      <dt>{t("model.size")}</dt><dd>{formatBytes(m.size, lang)}</dd>
      <dt>{t("model.source")}</dt><dd>{m.source}</dd>
      <dt>{t("model.licence")}</dt><dd><a href={m.licence_url} target="_blank" rel="noreferrer">{m.licence}</a></dd>
      {#if status.models_dir}<dt>{t("model.saveTo")}</dt><dd class="path">{status.models_dir}</dd>{/if}
    </dl>
    <div class="actions">
      <Button variant="primary" icon={Download} onclick={() => void start()}>{t("model.start")}</Button>
      <Button variant="quiet" onclick={() => (confirming = false)}>{t("model.cancel")}</Button>
    </div>
  {:else}
    {#if download?.state === "paused"}
      <p class="line">{formatBytes(download.received, lang)} {t("model.paused")}</p>
    {:else if download?.state === "failed"}
      <p class="error" role="alert">{failureText}</p>
    {/if}
    {#if found.length}
      <section class="found" aria-labelledby="found-title">
        <p id="found-title" class="label">{t("model.found")}</p>
        <ul>
          {#each found as f (f.path)}
            <li>
              <span class="what">
                <span class="name">{f.name}{#if f.recommended}<span class="badge">{t("model.recommended")}</span>{/if}</span>
                <span class="meta" title={f.path}>{SOURCES[f.source]} · {formatBytes(f.size, lang)}{f.size_label ? ` · ${f.size_label}` : ""}</span>
              </span>
              <Button variant={f.recommended ? "primary" : "secondary"} onclick={() => void useFile(f.path)}>{t("model.use")}</Button>
            </li>
          {/each}
        </ul>
        {#if found.some((f) => !f.recommended)}<p class="line">{t("model.untested")}</p>{/if}
      </section>
    {/if}
    {#if localError}<p class="error" role="alert">{localError}</p>{/if}
    <div class="actions">
      {#if download?.state === "paused" || download?.state === "failed"}
        <Button variant="primary" icon={Play} onclick={() => void start()}>{t("model.resume")}</Button>
      {:else}
        <Button variant={hasRecommended ? "secondary" : "primary"} icon={Download} onclick={() => (confirming = true)}>{t(found.length && !hasRecommended ? "model.downloadRecommended" : "model.download")}</Button>
      {/if}
      <Button icon={FolderOpen} onclick={() => void chooseFile()}>{t("model.chooseFile")}</Button>
    </div>
  {/if}
</div>

<style>
  .card { display: flex; flex-direction: column; gap: var(--space-2); margin-top: var(--space-2); }
  p { margin: 0; }
  .line { color: var(--color-text-muted); font-size: var(--text-sm); }
  .error { color: var(--color-danger); }
  .found { display: flex; flex-direction: column; gap: var(--space-1); }
  .label { font-size: var(--text-sm); font-weight: 600; }
  ul { list-style: none; margin: 0; padding: 0; border: 1px solid var(--color-border); border-radius: var(--radius-md); }
  li { display: flex; align-items: center; gap: var(--space-3); padding: var(--space-2) var(--space-3); }
  li + li { border-top: 1px solid var(--color-border); }
  .what { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { display: flex; align-items: center; gap: var(--space-2); overflow-wrap: anywhere; }
  .meta { color: var(--color-text-muted); font-size: var(--text-xs); }
  .badge { font-size: var(--text-xs); color: var(--color-accent); background: var(--color-accent-subtle); border-radius: var(--radius-full); padding: 0 var(--space-2); }
  .actions { display: flex; gap: var(--space-2); flex-wrap: wrap; }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: var(--space-1) var(--space-3); margin: 0; font-size: var(--text-sm); }
  dt { color: var(--color-text-muted); }
  dd { margin: 0; overflow-wrap: anywhere; }
  .path { font-family: var(--font-mono); font-size: var(--text-xs); }
  a { color: var(--color-link); }
  .bar { height: 0.375rem; border-radius: var(--radius-full); background: var(--color-surface-selected); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--color-accent); transition: width var(--duration-base) var(--ease-standard); }
</style>
