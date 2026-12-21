import type { HistoryItem, OmniboxSuggestion, TabInfo } from "../../../types/browser";
import { createPaletteSearch, parsePaletteQuery } from "./paletteSearch";
import type { Hit, PaletteFilter } from "@/types/Palette";

const MAX_SUGGESTIONS = 8;
const HISTORY_LIMIT = 600;
export const OMNIBOX_ROW_HEIGHT = 36;
const DAY_MS = 24 * 60 * 60 * 1000;

export type OmniboxEntry = {
  title: string;
  url: string;
  kind: "bookmark" | "tab" | "history";
  tabId?: number;
  historyId?: number;
  titleLower: string;
  urlLower: string;
  /** Bare address, without a trailing slash, already lowercased. */
  bareLower: string;
  frecency: number;
  /** Score used only for inline completion. Tabs are left out. */
  inlineScore: number | null;
};

/** Matches the Rust `resolve_input` host detection closely enough to label the first row. */
export function looksLikeUrl(text: string) {
  const value = text.trim();
  if (!value || /\s/.test(value) || value.startsWith("?")) {
    return false;
  }
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(value) || /^(about|data|file|ce|chrome-extension|mailto):/i.test(value)) {
    return true;
  }
  const host = value.split(/[/?#]/)[0];
  return host === "localhost" || /^localhost:\d+$/.test(host) || /^[^.]+(\.[^.]+)+(:\d+)?$/.test(host);
}

/** An address as people type it: no scheme and no leading `www.`. */
export function bareAddress(url: string) {
  return url.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/^www\./i, "");
}

/** How often and how recently a page was visited, from 0 to 1. Typed visits count double. */
export function frecency(item: Pick<HistoryItem, "visitCount" | "typedCount" | "lastVisited"> | undefined, now = Date.now()) {
  if (!item) {
    return 0;
  }
  const age = now - item.lastVisited;
  const recency = age < 4 * DAY_MS ? 1 : age < 14 * DAY_MS ? 0.7 : age < 31 * DAY_MS ? 0.5 : age < 90 * DAY_MS ? 0.3 : 0.1;
  const visits = item.visitCount + 2 * (item.typedCount ?? 0);
  return Math.min(1, (Math.log2(1 + visits) * recency) / 6);
}

function visitKey(url: string) {
  return bareAddress(url).replace(/\/$/, "").toLowerCase();
}

function historyByUrl(history: HistoryItem[]) {
  const map = new Map<string, HistoryItem>();
  for (const item of history) {
    const key = visitKey(item.url);
    if (!map.has(key)) {
      map.set(key, item);
    }
  }
  return map;
}

function entry(
  row: Omit<OmniboxEntry, "titleLower" | "urlLower" | "bareLower">,
): OmniboxEntry {
  return {
    ...row,
    titleLower: row.title.toLowerCase(),
    urlLower: row.url.toLowerCase(),
    bareLower: visitKey(row.url),
  };
}

/**
 * Tabs, bookmarks, and the newest history rows, with the strings and frecency a keystroke needs.
 * Built when those lists change, then scanned on each key instead of indexing them again.
 */
export function prepareOmnibox(
  bookmarks: { title: string; url: string }[],
  history: HistoryItem[],
  tabs: TabInfo[],
  activeId: number | null,
): OmniboxEntry[] {
  const now = Date.now();
  const visits = historyByUrl(history);
  const rows: OmniboxEntry[] = [];
  for (const tab of tabs) {
    if (tab.id === activeId) {
      continue;
    }
    const visited = frecency(visits.get(visitKey(tab.url)), now);
    rows.push(
      entry({
        kind: "tab",
        title: tab.title,
        url: tab.url,
        tabId: tab.id,
        frecency: visited,
        inlineScore: null,
      }),
    );
  }
  for (const bookmark of bookmarks) {
    rows.push(
      entry({
        kind: "bookmark",
        title: bookmark.title,
        url: bookmark.url,
        frecency: frecency(visits.get(visitKey(bookmark.url)), now),
        inlineScore: 0.25,
      }),
    );
  }
  for (const item of history.slice(0, HISTORY_LIMIT)) {
    const score = frecency(item, now);
    rows.push(
      entry({
        kind: "history",
        title: item.title,
        url: item.url,
        historyId: item.id,
        frecency: score,
        inlineScore: score + (item.typedCount > 0 ? 0.2 : 0),
      }),
    );
  }
  return rows;
}

function rank(row: OmniboxEntry, query: string) {
  const titleHit = row.titleLower.includes(query);
  const bareHit = row.bareLower.includes(query);
  const urlHit = row.urlLower.includes(query);
  if (!titleHit && !bareHit && !urlHit) {
    return null;
  }
  const prefix = row.bareLower.startsWith(query)
    ? 0.35
    : row.bareLower.includes(`.${query}`) || row.bareLower.includes(`/${query}`)
      ? 0.1
      : 0;
  const relevance = row.bareLower.startsWith(query) || row.titleLower.startsWith(query) ? 1 : titleHit ? 0.75 : 0.45;
  const kindBoost = row.kind === "tab" ? 0.15 : row.kind === "bookmark" ? 0.1 : 0;
  return relevance * 0.55 + row.frecency * 0.45 + prefix + kindBoost;
}

export function createCommandSuggestions(commands: Hit[]) {
  const searches = new Map<PaletteFilter, ReturnType<typeof createPaletteSearch>>();
  return (filter: PaletteFilter, text: string): OmniboxSuggestion[] => {
    let search = searches.get(filter);
    if (!search) {
      search = createPaletteSearch(commands, filter);
      searches.set(filter, search);
    }
    return search(text, MAX_SUGGESTIONS).map(({ hit }) => ({
      kind: "command",
      commandId: hit.id,
      group: hit.group,
      title: hit.title,
      url: hit.iconUrl ?? "",
      hint: hit.hint,
    }));
  };
}

export function buildSuggestions(
  { filter, text: query }: ReturnType<typeof parsePaletteQuery>,
  rows: readonly OmniboxEntry[],
  commandSuggestions: ReturnType<typeof createCommandSuggestions>,
  completion: string | null = null,
): OmniboxSuggestion[] {
  if (filter && filter.group !== "Bookmark" && filter.group !== "History") {
    return commandSuggestions(filter, query);
  }
  if (!filter && !query) {
    return [];
  }
  const kind = filter?.group === "Bookmark" ? "bookmark" : filter ? "history" : null;
  const matches: OmniboxSuggestion[] = [];
  const seen = new Set<string>();
  if (!filter) {
    const target = completion ?? query;
    matches.push(looksLikeUrl(target)
      ? { kind: "url", title: target, url: target }
      : { kind: "search", title: query, url: query });
    seen.add(visitKey(matches[0].url));
  }

  const lower = query.toLowerCase();
  const ranked: { row: OmniboxEntry; score: number }[] = [];
  for (const row of rows) {
    if (kind && row.kind !== kind) {
      continue;
    }
    const score = rank(row, lower);
    if (score !== null) {
      ranked.push({ row, score });
    }
  }
  ranked.sort((left, right) => right.score - left.score);

  for (const { row } of ranked) {
    const key = row.bareLower;
    const tabKey = row.kind === "tab" ? `tab:${row.tabId}` : key;
    if (seen.has(tabKey) || (row.kind !== "tab" && seen.has(key))) {
      continue;
    }
    seen.add(tabKey);
    seen.add(key);
    matches.push({
      kind: row.kind,
      title: row.title || row.url,
      url: row.url,
      tabId: row.tabId,
      historyId: row.historyId,
    });
    if (matches.length >= MAX_SUGGESTIONS) {
      break;
    }
  }
  return matches;
}

/**
 * What the address bar fills in after `typed`: the best visited or bookmarked address that starts
 * with it. Without a `/` in the text only the host is completed. Null when nothing fits.
 */
export function inlineCompletion(typed: string, rows: readonly OmniboxEntry[]) {
  const text = typed.trimStart();
  if (!text || /\s/.test(text) || text.startsWith("?")) {
    return null;
  }
  const lower = text.toLowerCase();
  const typedScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(text);
  let best: { completion: string; score: number } | null = null;
  for (const row of rows) {
    if (row.inlineScore === null || !/^https?:\/\//i.test(row.url)) {
      continue;
    }
    if (typedScheme ? !row.urlLower.startsWith(lower) : !row.bareLower.startsWith(lower)) {
      continue;
    }
    const shown = typedScheme ? row.url : bareAddress(row.url);
    if (shown.length <= text.length) {
      continue;
    }
    let completion = shown;
    if (!text.includes("/")) {
      const hostEnd = shown.indexOf("/", typedScheme ? shown.indexOf("//") + 2 : 0);
      completion = hostEnd >= 0 ? shown.slice(0, hostEnd) : shown;
    }
    completion = completion.replace(/\/$/, "");
    if (completion.length <= text.length) {
      continue;
    }
    if (!best || row.inlineScore > best.score) {
      best = { completion, score: row.inlineScore };
    }
  }
  return best ? text + best.completion.slice(text.length) : null;
}
