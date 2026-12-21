import { useEffect, useMemo, useState } from "react";
import type { HistoryHit, HistoryItem } from "../../../types/browser";
import { searchHistory } from "./browser-client";

/**
 * Titles and addresses from the list already loaded, then the saved page text once `searchHistory` returns.
 * An empty query is the full list, newest first.
 */
export function useHistorySearch(history: HistoryItem[], query: string): HistoryHit[] {
  const [hits, setHits] = useState<HistoryHit[] | null>(null);
  const [hitsFor, setHitsFor] = useState("");

  useEffect(() => {
    const needle = query.trim();
    if (!needle) {
      setHits(null);
      setHitsFor("");
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void searchHistory(needle)
        .then((found) => {
          if (!cancelled) {
            setHits(found);
            setHitsFor(needle);
          }
        })
        .catch(() => {
          if (!cancelled) {
            setHits(null);
            setHitsFor("");
          }
        });
    }, 200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query]);

  return useMemo(() => {
    const needle = query.trim().toLowerCase();
    const searched = needle && hitsFor === needle ? hits : null;
    const filtered = searched
      ? searched
      : needle
        ? history.filter((item) => item.title.toLowerCase().includes(needle) || item.url.toLowerCase().includes(needle))
        : history;
    return filtered.map((item) => ({
      ...item,
      snippet: "snippet" in item && typeof item.snippet === "string" ? item.snippet : "",
    }));
  }, [history, hits, hitsFor, query]);
}
