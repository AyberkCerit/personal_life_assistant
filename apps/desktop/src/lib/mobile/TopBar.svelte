<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import SearchIcon from "@lucide/svelte/icons/search";
  import LinkIcon from "@lucide/svelte/icons/link";
  import IconButton from "../ui/IconButton.svelte";
  import Logo from "../ui/Logo.svelte";
  import { t } from "../i18n";

  let {
    title,
    onBack = null,
    onFind = null,
    onLinks = null,
    onSettings,
  }: {
    title: string;
    /** Shown inside a tab's history: the same step as the system back gesture. */
    onBack?: (() => void) | null;
    onFind?: (() => void) | null;
    /** The open note's backlinks. */
    onLinks?: (() => void) | null;
    onSettings: () => void;
  } = $props();
</script>

<header class="topbar">
  {#if onBack}
    <IconButton icon={ArrowLeft} label={t("mobile.back")} onclick={onBack} />
  {:else}
    <span class="logo"><Logo size={24} /></span>
  {/if}
  <h1>{title}</h1>
  {#if onLinks}<IconButton icon={LinkIcon} label={t("mobile.links")} onclick={onLinks} />{/if}
  {#if onFind}<IconButton icon={SearchIcon} label={t("mobile.find")} onclick={onFind} />{/if}
  <IconButton icon={SettingsIcon} label={t("settings.title")} onclick={onSettings} />
</header>

<style>
  .topbar {
    flex: none; display: flex; align-items: center; gap: var(--space-1); box-sizing: border-box; /* the inset is inside the height */
    padding: var(--safe-top) var(--space-1) 0 var(--space-1); min-height: calc(var(--size-touch) + var(--safe-top));
    background: var(--color-surface-panel); border-bottom: 1px solid var(--color-border);
  }
  .logo { display: inline-grid; place-items: center; width: var(--size-touch); height: var(--size-touch); }
  h1 {
    flex: 1; min-width: 0; margin: 0; font-size: var(--text-xl); font-weight: 600;
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }
</style>
