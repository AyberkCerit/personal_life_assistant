<script lang="ts">
  // M5 plan Task 5.10: sync on/off, the last round, the one-time skipped-lines warning, which
  // device writes the shared files, and the daily notes' conflict copies to merge (spec §9.5).
  import { onMount } from "svelte";
  import Info from "@lucide/svelte/icons/info";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { api } from "../api";
  import type { Failure } from "../i18n";
  import { t, tf } from "../i18n";
  import { describeError } from "../settings";
  import { lastSyncLabel, syncNotices, type SyncView } from "../sync";
  import Banner from "../ui/Banner.svelte";
  import Button from "../ui/Button.svelte";
  import Checkbox from "../ui/Checkbox.svelte";
  import ErrorBanner from "../ui/ErrorBanner.svelte";
  import Row from "./Row.svelte";

  let view = $state<SyncView | null>(null);
  let busy = $state(false);
  let error = $state<string | Failure | null>(null);

  async function run(f: () => Promise<SyncView>) {
    busy = true;
    error = null;
    try {
      view = await f();
    } catch (e) {
      error = describeError(e);
    } finally {
      busy = false;
    }
  }

  const last = $derived(view ? lastSyncLabel(view.last_sync_ms, Date.now()) : null);

  onMount(() => void run(() => api.syncStatus()));
</script>

{#if view}
  <Row label={t("settings.sync.toggle")} hint={t("settings.sync.toggle.hint")}>
    <Checkbox checked={view.enabled} disabled={busy} label={t("settings.sync.toggle")} hideLabel onchange={(on) => void run(() => api.syncSet(on))} />
  </Row>
  {#if view.enabled && last}
    <Row label={t("settings.sync.last")}>
      <span class="last">{last.value === undefined ? t(last.key) : tf(last.key, { n: last.value, at: last.value })}</span>
    </Row>
  {/if}
  {#each syncNotices(view) as n (n.key)}
    <Banner kind={n.tone === "warning" ? "warning" : "reminder"} icon={n.tone === "warning" ? TriangleAlert : Info}>
      <span>{tf(n.key, { count: n.count ?? 0 })}</span>
      {#if n.key === "settings.sync.skipped"}<Button variant="quiet" disabled={busy} onclick={() => void run(() => api.syncSkippedSeen())}>{t("settings.sync.skipped.ok")}</Button>{/if}
    </Banner>
  {/each}
  {#each view.conflicts as c (c.copy)}
    <Row label={c.note} hint={c.copy}>
      <Button disabled={busy} onclick={() => void run(() => api.syncMergeConflict(c.copy))}>{t("settings.sync.merge")}</Button>
    </Row>
  {/each}
{/if}
{#if error}<ErrorBanner {error} />{/if}

<style>
  .last { font-size: var(--text-sm); color: var(--color-text-muted); }
</style>
