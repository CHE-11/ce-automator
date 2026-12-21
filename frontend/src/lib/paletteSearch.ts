import Fuse from "fuse.js";
import type { Hit, PaletteFilter } from "@/types/Palette";

const GROUP_BOOST: Partial<Record<Hit["group"], number>> = { Action: 0.08, Tab: 0.06, Setting: 0.04, Tool: 0.04 };

/** A leading letter, alone or followed by a space, limits the palette to one group. */
export const PALETTE_FILTERS: readonly PaletteFilter[] = [
  { key: "b", label: "Bookmarks", group: "Bookmark" },
  { key: "t", label: "Tabs", group: "Tab" },
  { key: "h", label: "History", group: "History" },
  { key: "s", label: "Settings", group: "Setting" },
  { key: "a", label: "Actions", group: "Action" },
  { key: "r", label: "Recent", group: "Recently closed" },
  { key: "p", label: "Tools", group: "Tool" },
];

export function parsePaletteQuery(query: string): { filter: PaletteFilter | null; text: string } {
  const raw = query.replace(/^\s+/, "");
  const filter = PALETTE_FILTERS.find((item) => item.key === raw.slice(0, 1).toLowerCase()) ?? null;
  if (filter && (raw.length === 1 || raw[1] === " ")) {
    return { filter, text: raw.slice(1).trim() };
  }
  return { filter: null, text: query.trim() };
}

export function createPaletteSearch(all: Hit[], filter: PaletteFilter | null) {
  const source = filter ? all.filter((hit) => hit.group === filter.group) : all;
  const fuse = new Fuse(source, {
    keys: [
      { name: "title", weight: 0.7 },
      { name: "hint", weight: 0.15 },
      { name: "keywords", weight: 0.15 },
    ],
    threshold: 0.4,
    ignoreLocation: true,
    includeScore: true,
    includeMatches: true,
    minMatchCharLength: 1,
  });

  return (text: string, limit: number) => {
    if (!text) {
      const shown = filter
        ? source.slice(0, limit)
        : [...all.filter((hit) => hit.group === "Action").slice(0, 8), ...all.filter((hit) => hit.group === "Recently closed").slice(0, 3)];
      return shown.map((hit) => ({ hit, matches: [] }));
    }
    const lower = text.toLowerCase();
    const scored = fuse.search(text, { limit: 60 }).map((result) => {
      const title = result.item.title.toLowerCase();
      const prefix = title.startsWith(lower) ? 0.3 : title.split(/\s+/).some((word) => word.startsWith(lower)) ? 0.15 : 0;
      const score = 1 - (result.score ?? 1) + prefix + (GROUP_BOOST[result.item.group] ?? 0);
      return { hit: result.item, matches: result.matches ?? [], score };
    });
    scored.sort((left, right) => right.score - left.score);
    return scored.slice(0, limit).map(({ hit, matches }) => ({ hit, matches }));
  };
}
