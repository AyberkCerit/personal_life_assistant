<script lang="ts">
  // The Notes tab's root (mobile spec § 11.2): the folder tree, or the search over the vault.
  import SearchIcon from "@lucide/svelte/icons/search";
  import FileTree from "../FileTree.svelte";
  import SearchPanel from "../SearchPanel.svelte";
  import type { TreeEntry } from "../api";
  import { t } from "../i18n";
  import type { Folders, TreeActions } from "../tree";

  let {
    entries,
    inbox,
    folders,
    vault,
    actions,
    windowOpen = $bindable(false),
    menuOpen = $bindable(false),
    searchOpen = $bindable(false),
    onOpen,
  }: {
    entries: TreeEntry[];
    inbox: string;
    folders: Folders | null;
    vault: string;
    actions: TreeActions;
    windowOpen?: boolean;
    menuOpen?: boolean;
    /** Whether the search stands in the tree's place. */
    searchOpen?: boolean;
    onOpen: (path: string, line: string | null) => void;
  } = $props();

  let searching = $state(false);
  let search: ReturnType<typeof SearchPanel> | undefined = $state();
  let tree: ReturnType<typeof FileTree> | undefined = $state();

  $effect(() => {
    searchOpen = searching;
  });

  /** The phone's back: closes the search, or what is open over the tree. */
  export function closeWindow() {
    if (searching) searching = false;
    else tree?.closeWindow();
  }

  export function showTag(tag: string) {
    searching = true;
    queueMicrotask(() => search?.showTag(tag));
  }
</script>

<div class="notes">
  {#if searching}
    <SearchPanel bind:this={search} {entries} {onOpen} onClose={() => (searching = false)} />
  {:else}
    <button class="search" onclick={() => (searching = true)}>
      <SearchIcon size={18} aria-hidden="true" />{t("search.title")}
    </button>
    <FileTree bind:this={tree} {entries} selected={null} {inbox} {folders} {vault} onOpen={(p) => onOpen(p, null)} {actions} bind:windowOpen bind:menuOpen />
  {/if}
</div>

<style>
  .notes { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
  .search {
    flex: none; margin: var(--space-2) var(--space-3); min-height: var(--size-touch);
    display: flex; align-items: center; gap: var(--space-2); padding: 0 var(--space-3);
    border: 1px solid var(--color-border-strong); border-radius: var(--radius-md);
    background: var(--color-surface-reading); color: var(--color-text-muted); font: inherit; cursor: pointer;
  }
</style>
