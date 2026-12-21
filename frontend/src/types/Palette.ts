export type Hit = {
  id: string;
  title: string;
  hint: string;
  /** Extra words that match but are not shown. */
  keywords?: string;
  /** Page address whose favicon sits beside the title. */
  iconUrl?: string;
  /** Favicon already stored on a tab. Bookmarks leave this empty and use the site cache. */
  iconSrc?: string | null;
  group: "Action" | "Tab" | "Recently closed" | "Setting" | "Tool" | "Bookmark" | "History";
  run: () => Promise<unknown> | void;
  /** Opens another popup in this one's place, which already dismisses the palette. */
  replacesPopup?: boolean;
};

export type PaletteFilter = {
  key: string;
  label: string;
  group: Hit["group"];
};
