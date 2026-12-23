<script lang="ts">
  import { onMount, untrack } from "svelte";
  import Cpu from "@lucide/svelte/icons/cpu";
  import X from "@lucide/svelte/icons/x";
  import { api, type ModelStatus, type WorkerStatus } from "./api";
  import { errorText, t } from "./i18n";
  import { modelNotice, startFailed } from "./modelText";
  import Banner from "./ui/Banner.svelte";
  import IconButton from "./ui/IconButton.svelte";
  import ModelCard from "./ModelCard.svelte";
  import ModelSetup from "./mobile/ModelSetup.svelte";

  let {
    worker,
    forceOpen = false,
    onOpened = () => {},
    phone = false,
  }: {
    worker: WorkerStatus;
    forceOpen?: boolean;
    onOpened?: () => void;
    /** The phone says only that the model could not start: without one, its settings offer it. */
    phone?: boolean;
  } = $props();
  let status = $state<ModelStatus | null>(null);
  let dismissed = $state(false);
  let failed = $state(false);
  const notice = $derived(status && (failed || !phone) ? modelNotice(!!status.installed, failed, worker.last_error) : null);

  async function refresh() {
    status = await api.modelStatus();
  }

  $effect(() => {
    if (forceOpen) {
      dismissed = false;
      onOpened();
    }
  });

  $effect(() => {
    const now = startFailed(untrack(() => failed), worker.model);
    if (now && !untrack(() => failed)) {
      dismissed = false;
      void refresh();
    }
    failed = now;
  });

  onMount(() => {
    void refresh();
    const un = api.onModelChanged(() => void refresh());
    // A failure must not stay hidden behind a closed banner (deferred model minor).
    const unDownload = api.onModelDownload((s) => {
      if (s.state === "failed") dismissed = false;
    });
    const unRemoved = api.onModelRemoved(() => {
      dismissed = false; // AI just went off: offer the model again
      void refresh();
    });
    return () => {
      void un.then((f) => f());
      void unRemoved.then((f) => f());
      void unDownload.then((f) => f());
    };
  });
</script>

{#if status && notice && !dismissed}
  <Banner kind="warning" icon={Cpu} role="region" label={t("model.download")}>
    <p class="text">{notice.text ? t(notice.text) : errorText(worker.last_error ?? "").text}</p>
    {#if worker.queued > 0}<p class="text"><strong>{t("model.waiting")}: {worker.queued}</strong></p>{/if}
    {#if notice.offer && phone}
      <ModelSetup {status} onDone={() => void refresh()} />
    {:else if notice.offer}
      <ModelCard {status} onDone={() => void refresh()} />
    {/if}
    {#snippet actions()}
      <IconButton icon={X} label={t("model.close")} onclick={() => (dismissed = true)} />
    {/snippet}
  </Banner>
{/if}

<style>
  .text { margin: 0; }
</style>
