<script lang="ts">
  // The phone wizard's storage step (mobile spec §6.2-1/-2): two cards, the Documents folder first.
  import Check from "@lucide/svelte/icons/check";
  import FolderOpen from "@lucide/svelte/icons/folder-open";
  import Smartphone from "@lucide/svelte/icons/smartphone";
  import ShieldCheck from "@lucide/svelte/icons/shield-check";
  import { t } from "../i18n";
  import { storageOptions, type StorageMode, type StorageStatus } from "../storageChoice";
  import Button from "../ui/Button.svelte";
  import Icon from "../ui/Icon.svelte";

  let {
    status,
    mode = $bindable(),
    asking,
    denied,
    onGrant,
  }: { status: StorageStatus; mode: StorageMode | null; asking: boolean; denied: boolean; onGrant: () => void } = $props();

  const options = $derived(storageOptions(status));
  const text = {
    device: { title: "mobile.storage.device.title", body: "mobile.storage.device.body", icon: FolderOpen },
    app: { title: "mobile.storage.app.title", body: "mobile.storage.app.body", icon: Smartphone },
  } as const;
</script>

<div class="cards" role="radiogroup" aria-label={t("mobile.storage.title")}>
  {#each options as o (o.mode)}
    <label class="card" class:selected={mode === o.mode}>
      <span class="head">
        <input type="radio" name="storage" value={o.mode} checked={mode === o.mode} onchange={() => (mode = o.mode)} />
        <Icon icon={text[o.mode].icon} />
        <span class="title">{t(text[o.mode].title)}</span>
      </span>
      <span class="body">{t(text[o.mode].body)}</span>
      {#if o.mode === "device" && mode === "device"}
        {#if o.needsPermission}
          <span class="grant">
            <Button variant="primary" icon={ShieldCheck} disabled={asking} onclick={onGrant}>{t("mobile.storage.device.grant")}</Button>
          </span>
          {#if denied}<span class="denied" role="status">{t("mobile.storage.device.denied")}</span>{/if}
        {:else}
          <span class="ok"><Icon icon={Check} /> {t("mobile.storage.device.granted")}</span>
        {/if}
      {/if}
    </label>
  {/each}
</div>

<style>
  .cards { display: flex; flex-direction: column; gap: var(--space-3); }
  .card {
    display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-4);
    border: 1px solid var(--color-border-strong); border-radius: var(--radius-lg); cursor: pointer;
  }
  .card.selected { border-color: var(--color-accent); background: var(--color-accent-subtle); }
  .head { display: flex; align-items: center; gap: var(--space-2); min-height: var(--size-touch); }
  .head input { accent-color: var(--color-accent); margin: 0; width: 1.25rem; height: 1.25rem; }
  .title { font-weight: 600; }
  .body { color: var(--color-text-muted); font-size: var(--text-md); }
  .grant :global(.btn) { min-height: var(--size-touch); }
  .denied { color: var(--color-text-muted); font-size: var(--text-sm); }
  .ok { display: flex; align-items: center; gap: var(--space-2); color: var(--color-accent); }
</style>
