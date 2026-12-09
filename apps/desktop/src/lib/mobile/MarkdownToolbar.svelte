<script lang="ts">
  // The strip above the phone's keyboard (MOB-UI-002, mobile plan Task 2.6). Buttons take no
  // focus, so the editor keeps its cursor and the keyboard stays open.
  import Heading1 from "@lucide/svelte/icons/heading-1";
  import List from "@lucide/svelte/icons/list";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import Brackets from "@lucide/svelte/icons/brackets";
  import { t } from "../i18n";
  import type { MdAction } from "../mdToolbar";

  let { onAction }: { onAction: (action: MdAction) => void } = $props();

  const buttons = [
    { action: "heading", icon: Heading1, label: "mobile.md.heading" },
    { action: "bullet", icon: List, label: "mobile.md.bullet" },
    { action: "checkbox", icon: ListChecks, label: "mobile.md.checkbox" },
    { action: "link", icon: Brackets, label: "mobile.md.link" },
  ] as const;
</script>

<div class="mdbar" role="toolbar" aria-label={t("mobile.md.toolbar")}>
  {#each buttons as b (b.action)}
    <button type="button" aria-label={t(b.label)} title={t(b.label)} onpointerdown={(e) => e.preventDefault()} onclick={() => onAction(b.action)}>
      <b.icon size={22} aria-hidden="true" />
    </button>
  {/each}
</div>

<style>
  .mdbar {
    display: flex; justify-content: space-around; flex-shrink: 0;
    border-top: 1px solid var(--color-border); background: var(--color-surface-raised);
  }
  button {
    width: var(--size-touch); height: var(--size-touch); display: grid; place-items: center;
    border: 0; background: none; color: var(--color-text); border-radius: var(--radius-md);
  }
  button:active { background: var(--color-surface-hover); }
  button:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -2px; }
</style>
