<script lang="ts">
  // MOB-VLT-007: the vault's folder can no longer be read because the all-files access was turned
  // off. The way back: give the access again, or start a new, empty vault in PLA's own storage.
  // Nothing here deletes or moves pla.db or a note.
  import FolderLock from "@lucide/svelte/icons/folder-lock";
  import KeyRound from "@lucide/svelte/icons/key-round";
  import Smartphone from "@lucide/svelte/icons/smartphone";
  import { t } from "../i18n";
  import Button from "../ui/Button.svelte";

  let { path, asking, denied, onGrant, onAppStorage }: { path: string; asking: boolean; denied: boolean; onGrant: () => void; onAppStorage: () => void } =
    $props();
</script>

<main class="lost">
  <span class="glyph"><FolderLock size={48} strokeWidth={1.5} aria-hidden="true" /></span>
  <h1>{t("mobile.storageLost.title")}</h1>
  <p>{t("mobile.storageLost.body")}</p>
  <p class="path">{path}</p>
  {#if denied}<p class="denied" role="status">{t("mobile.storage.device.denied")}</p>{/if}
  <div class="actions">
    <Button variant="primary" icon={KeyRound} disabled={asking} onclick={onGrant}>{t("mobile.storageLost.grant")}</Button>
    <Button variant="secondary" icon={Smartphone} disabled={asking} onclick={onAppStorage}>{t("mobile.storageLost.appStorage")}</Button>
  </div>
  <p class="note">{t("mobile.storageLost.appStorageNote")}</p>
</main>

<style>
  .lost { margin: auto; max-width: 26rem; padding: calc(var(--space-8) + var(--safe-top)) var(--space-4) calc(var(--space-8) + var(--safe-bottom)); display: flex; flex-direction: column; align-items: center; gap: var(--space-3); text-align: center; color: var(--color-text); }
  h1 { margin: var(--space-2) 0 0; font-size: var(--text-2xl); font-weight: 600; }
  p { margin: 0; }
  .glyph { color: var(--color-text-muted); }
  .path { font-family: var(--font-mono); font-size: var(--text-sm); color: var(--color-text-muted); overflow-wrap: anywhere; }
  .denied { color: var(--color-danger); }
  .note { font-size: var(--text-sm); color: var(--color-text-muted); }
  .actions { display: flex; flex-direction: column; align-items: stretch; gap: var(--space-2); width: 100%; margin-top: var(--space-2); }
  .actions :global(.btn) { min-height: var(--size-touch); }
</style>
