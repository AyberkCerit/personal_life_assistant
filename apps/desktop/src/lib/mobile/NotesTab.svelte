<script lang="ts">
  // The Notes tab's root (mobile spec § 11.2): the folder tree, or the search over the vault.
  import SearchIcon from "@lucide/svelte/icons/search";
  import { onMount } from "svelte";
  import FileTree from "../FileTree.svelte";
  import SearchPanel from "../SearchPanel.svelte";
  import type { TreeEntry } from "../api";
  import { t } from "../i18n";
  import type { Folders, TreeActions } from "../tree";
  import { freshSearch, type SearchMemo } from "../searchMemo";

  let {
    entries,
    inbox,
    folders,
    vault,
    actions,
    windowOpen = $bindable(false),
    menuOpen = $bindable(false),
    searchOpen = $bindable(false),
    memo = $bindable(),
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
    /** The search as it was left: this page leaves the screen while a result is open. */
    memo: SearchMemo;
    onOpen: (path: string, line: string | null) => void;
  } = $props();

  let page: HTMLDivElement | undefined = $state();
  let search: ReturnType<typeof SearchPanel> | undefined = $state();
  let tree: ReturnType<typeof FileTree> | undefined = $state();

  $effect(() => {
    searchOpen = memo.open;
  });

  onMount(() => {
    if (memo.open && page) page.scrollTop = memo.scroll;
  });

  function closeSearch() {
    memo = freshSearch();
  }

  /** The phone's back: closes the search, or what is open over the tree. */
  export function closeWindow() {
    if (memo.open) closeSearch();
    else tree?.closeWindow();
  }

  export function showTag(tag: string) {
    memo.open = true;
    queueMicrotask(() => search?.showTag(tag));
  }
</script>

<div class="notes" bind:this={page} onscroll={() => memo.open && page && (memo.scroll = page.scrollTop)}>
  {#if memo.open}
    <SearchPanel bind:this={search} {entries} {memo} {onOpen} onClose={closeSearch} />
  {:else}
    <button class="search" onclick={() => (memo.open = true)}>
      <SearchIcon size={18} aria-hidden="true" />{t("search.title")}
    </button>
    <FileTree bind:this={tree} {entries} selected={null} {inbox} {folders} {vault} onOpen={(p) => onOpen(p, null)} {actions} bind:windowOpen bind:menuOpen />
  {/if}
</div>

<style>
  /* the tree and the results scroll: a long one was cut off at the tab bar */
  .notes { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden auto; }
  .search {
    flex: none; margin: var(--space-2) var(--space-3); min-height: var(--size-touch);
    display: flex; align-items: center; gap: var(--space-2); padding: 0 var(--space-3);
    border: 1px solid var(--color-border-strong); border-radius: var(--radius-md);
    background: var(--color-surface-reading); color: var(--color-text-muted); font: inherit; cursor: pointer;
  }
</style>
