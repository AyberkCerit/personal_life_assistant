import type { SearchHit } from "./api";

/**
 * The phone's search, kept outside the Notes tab: opening a result takes the tab's page off the
 * screen, and back shows the same words, results and scroll position again (user test O15).
 */
export interface SearchMemo {
  open: boolean;
  query: string;
  folder: string;
  tag: string;
  hits: SearchHit[];
  scroll: number;
}

export const freshSearch = (): SearchMemo => ({ open: false, query: "", folder: "", tag: "", hits: [], scroll: 0 });
