<script lang="ts">
  import { api } from "./api";
  import { failure, lang, t, tf, type Failure } from "./i18n";
  import { longDay, offerText, type RestoreOffer } from "./settings";
  import Button from "./ui/Button.svelte";
  import ErrorBanner from "./ui/ErrorBanner.svelte";

  // FR-BKP-004/008, FR-LOG-007 (M6 acceptance): asked once, before the vault is used. Background AI
  // waits meanwhile (the session started paused for it).
  let { offer, onDone, onBeforeRestore }: { offer: RestoreOffer; onDone: () => void; onBeforeRestore: () => Promise<void> } = $props();

  const said = $derived(offerText(offer));
  const day = $derived(said.day ? longDay(said.day, lang) : "");
  let busy = $state(false);
  let error = $state<Failure | null>(null);

  async function restore() {
    if (!offer.backup) return;
    busy = true;
    error = null;
    try {
      await onBeforeRestore();
      await api.restoreBackup(offer.backup);
      location.reload(); // every view reads the restored data afresh
    } catch (e) {
      error = failure(e);
      busy = false;
    }
  }

  // a question that must be answered: the main button has the focus, Esc closes nothing beneath.
  // With the warning, restoring is not the one an Enter in passing chooses.
  let main: HTMLButtonElement | undefined = $state();
  $effect(() => {
    main?.focus();
  });
  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  async function keepEmpty() {
    await api.keepEmpty().catch(() => {});
    onDone();
  }
</script>

<div class="backdrop" aria-hidden="true"></div>
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="restore-title" aria-describedby={said.warning ? "restore-body restore-warning" : "restore-body"} tabindex="-1" onkeydown={key}>
  <h2 id="restore-title">{t("restore.title")}</h2>
  <p id="restore-body">{tf(said.key, { day })}</p>
  {#if said.warning}<p id="restore-warning" class="warning">{tf(said.warning.key, { name: said.warning.name, day: longDay(said.warning.day, lang) })}</p>{/if}
  {#if said.canRestore}<p class="muted">{t("restore.notesSafe")}</p>{/if}
  {#if error}<ErrorBanner {error} />{/if}
  <footer>
    {#if said.canRestore}
      {#if said.warning}
        <Button disabled={busy} onclick={() => void restore()}>{busy ? t("restore.busy") : t("restore.restore")}</Button>
        <Button variant="primary" bind:element={main} disabled={busy} onclick={() => void keepEmpty()}>{t("restore.empty")}</Button>
      {:else}
        <Button variant="quiet" disabled={busy} onclick={() => void keepEmpty()}>{t("restore.empty")}</Button>
        <Button variant="primary" bind:element={main} disabled={busy} onclick={() => void restore()}>{busy ? t("restore.busy") : t("restore.restore")}</Button>
      {/if}
    {:else}
      <Button variant="primary" bind:element={main} onclick={() => void keepEmpty()}>{t("restore.ok")}</Button>
    {/if}
  </footer>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: var(--color-scrim); z-index: 40; }
  .dialog {
    position: fixed; z-index: 41; top: 20vh; left: 50%; transform: translateX(-50%); width: min(30rem, calc(100vw - 2 * var(--space-4)));
    background: var(--color-surface-reading); border: 1px solid var(--color-border); border-radius: var(--radius-lg); box-shadow: var(--shadow-raised);
    padding: var(--space-4); display: flex; flex-direction: column; gap: var(--space-3);
  }
  h2 { margin: 0; font-size: var(--text-lg); font-weight: 600; }
  p { margin: 0; font-size: var(--text-md); }
  .warning { padding: var(--space-2) var(--space-3); border-radius: var(--radius-lg); background: var(--color-warning-subtle); }
  .muted { color: var(--color-text-muted); font-size: var(--text-sm); }
  footer { display: flex; justify-content: flex-end; gap: var(--space-2); }
</style>
