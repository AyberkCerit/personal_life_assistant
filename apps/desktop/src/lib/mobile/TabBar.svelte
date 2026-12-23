<script lang="ts">
  import type { Component } from "svelte";
  import CalendarDays from "@lucide/svelte/icons/calendar-days";
  import NotebookText from "@lucide/svelte/icons/notebook-text";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import ChartLine from "@lucide/svelte/icons/chart-line";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import { t, type Key } from "../i18n";
  import type { MobileTab } from "../mobileNav";

  let {
    tabs,
    active,
    assistantName = "",
    onSelect,
  }: {
    tabs: MobileTab[];
    active: MobileTab;
    /** The name the user gave the assistant ("" = the default label), as on desktop's tab. */
    assistantName?: string;
    onSelect: (tab: MobileTab) => void;
  } = $props();

  const LOOK: Record<MobileTab, { icon: Component<any>; label: Key }> = {
    today: { icon: CalendarDays, label: "mobile.tab.today" },
    notes: { icon: NotebookText, label: "mobile.tab.notes" },
    tasks: { icon: ListChecks, label: "mobile.tab.tasks" },
    metrics: { icon: ChartLine, label: "mobile.tab.metrics" },
    assistant: { icon: Sparkles, label: "mobile.tab.assistant" },
  };
</script>

<nav class="tabbar" aria-label={t("mobile.tabs")}>
  <div role="tablist">
    {#each tabs as tab (tab)}
      {@const look = LOOK[tab]}
      {@const name = tab === "assistant" && assistantName ? assistantName : t(look.label)}
      <button role="tab" aria-label={name} aria-selected={tab === active} class:on={tab === active} class:ai={tab === "assistant"} onclick={() => onSelect(tab)}>
        <look.icon size={22} strokeWidth={tab === active ? 2.25 : 1.75} aria-hidden="true" />
        <span>{name}</span>
      </button>
    {/each}
  </div>
</nav>

<style>
  .tabbar {
    flex: none; padding-bottom: var(--safe-bottom);
    background: var(--color-surface-panel); border-top: 1px solid var(--color-border);
  }
  [role="tablist"] { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); min-height: var(--size-tabbar); }
  button {
    display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px;
    min-width: var(--size-touch); min-height: var(--size-touch); padding: 0;
    border: 0; background: none; color: var(--color-text-muted); font: inherit; font-size: var(--text-sm); cursor: pointer;
    transition: color var(--duration-fast) var(--ease-standard);
  }
  button.on { color: var(--color-accent); font-weight: 600; }
  /* AI is marked only by sparkles in the AI colour (DESIGN.md) */
  button.ai :global(svg) { color: var(--color-ai); }
  /* large text (user test O3): the label grows only as far as its fifth of the screen holds it, then
     takes a second line, and is cut only after that (aria-label keeps the whole name) */
  button span {
    max-width: 100%; box-sizing: border-box; padding: 0 2px; font-size: min(1em, var(--text-tab-max)); line-height: 1.2; text-align: center;
    display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere;
  }
  button:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -4px; }
</style>
