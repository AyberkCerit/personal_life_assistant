<script lang="ts">
  // The phone's model setup (mobile M3 Task 3.2): the recommended model by device class, a yes
  // before mobile data, how much room is missing, and the download's progress (MOB-MDL-001…004).
  import { onMount, untrack } from "svelte";
  import Download from "@lucide/svelte/icons/download";
  import Pause from "@lucide/svelte/icons/pause";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import { api, type DownloadState, type ModelStatus } from "../api";
  import { failure, lang, say, t, tf } from "../i18n";
  import { downloadFailureText, formatBytes, progressLine } from "../modelText";
  import { modelBytes, setupBytes, setupStep, type NetworkStatus } from "../modelSetup";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";

  let { status, onDone }: { status: ModelStatus; onDone: () => void } = $props();
  let download = $state<DownloadState | null>(untrack(() => status.download));
  let net = $state<NetworkStatus>({ connected: true, metered: false });
  let tryAnyway = $state(false);
  let error = $state<string | null>(null);

  const received = $derived(download?.state === "paused" || download?.state === "failed" ? download.received : 0);
  const left = $derived(setupBytes(status, received));
  const step = $derived(setupStep(status.device_class, net, status.free_bytes ?? Number.MAX_SAFE_INTEGER, modelBytes(status, received), false, tryAnyway, left));
  const size = $derived(formatBytes(left, lang));

  async function check() {
    net = await api.networkStatus().catch(() => net);
  }

  async function start(confirmedMetered: boolean) {
    error = null;
    try {
      await api.modelDownloadStart(confirmedMetered);
    } catch (e) {
      // the network changed since it was read: show the right step
      if (String(e).startsWith("metered") || String(e).startsWith("offline")) await check();
      else error = say(failure(e));
    }
  }

  async function setTryAnyway(on: boolean) {
    error = null;
    try {
      tryAnyway = (await api.setTryAnyway(on)).ai_try_anyway;
    } catch (e) {
      error = say(failure(e));
    }
  }

  onMount(() => {
    void check();
    void api.settingsGet().then((v) => (tryAnyway = v.ai_try_anyway)).catch(() => {});
    const un = api.onModelDownload((s) => {
      download = s;
      if (s.state === "paused" && s.metered) void check();
      if (s.state === "done") setTimeout(onDone, 3000);
    });
    // back from the system's Wi-Fi settings
    const visible = () => document.visibilityState === "visible" && void check();
    document.addEventListener("visibilitychange", visible);
    return () => {
      void un.then((f) => f());
      document.removeEventListener("visibilitychange", visible);
    };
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
  {:else}
    {#if download?.state === "paused"}
      <p class="line">{download.metered ? t("model.error.metered") : `${formatBytes(download.received, lang)} ${t("model.paused")}`}</p>
    {:else if download?.state === "failed"}
      <p class="error" role="alert">{downloadFailureText(download.failure, lang)}</p>
    {/if}
    {#if step.kind === "ai_off_class_c"}
      <p>{t("model.setup.classC")}</p>
    {:else if step.kind === "ai_off_class_b"}
      <p>{t("model.setup.classB")}</p>
    {:else if step.kind === "no_space"}
      <p>{tf("model.setup.noSpace", { size: formatBytes(step.needBytes, lang) })}</p>
    {:else if step.kind === "offline"}
      <p>{t("model.setup.offline")}</p>
      <div class="actions"><Button icon={RefreshCw} onclick={() => void check()}>{t("model.setup.check")}</Button></div>
    {:else if step.kind === "confirm_metered"}
      <p>{tf("model.setup.metered", { size })}</p>
      <div class="actions">
        <Button icon={Download} onclick={() => void start(true)}>{tf("model.setup.downloadMetered", { size })}</Button>
        <Button variant="quiet" icon={RefreshCw} onclick={() => void check()}>{t("model.setup.check")}</Button>
      </div>
    {:else}
      <p>{tf("model.setup.recommend", { name: status.recommended.name })}</p>
      {#if status.search_bytes > 0}<p class="line">{tf("model.setup.withSearch", { size: formatBytes(status.search_bytes, lang) })}</p>{/if}
      <p class="line">{status.recommended.source} · {t("model.licence")}: {status.recommended.licence}</p>
      <div class="actions">
        <Button variant="primary" icon={Download} onclick={() => void start(false)}>{received > 0 ? t("model.resume") : tf("model.setup.download", { size })}</Button>
      </div>
    {/if}
    {#if status.device_class === "b"}
      <div class="anyway">
        <Checkbox checked={tryAnyway} label={t("model.setup.tryAnyway")} onchange={(on) => void setTryAnyway(on)} />
        <p class="line">{t("model.setup.tryAnyway.hint")}</p>
      </div>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {/if}
</div>

<style>
  .card { display: flex; flex-direction: column; gap: var(--space-2); margin-top: var(--space-2); }
  p { margin: 0; font-size: var(--text-md); }
  .line { color: var(--color-text-muted); font-size: var(--text-sm); }
  .error { color: var(--color-danger); }
  .actions { display: flex; gap: var(--space-2); flex-wrap: wrap; }
  .anyway { display: flex; flex-direction: column; gap: var(--space-1); }
  .bar { height: 0.375rem; border-radius: var(--radius-full); background: var(--color-surface-selected); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--color-accent); transition: width var(--duration-base) var(--ease-standard); }
</style>
