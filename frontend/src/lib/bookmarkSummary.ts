import type { BookmarkNode, BookmarkTree } from "@type/browser";

export function bookmarkSummary(tree: BookmarkTree | null) {
  if (!tree) return "Loading bookmarks…";
  let bookmarks = 0;
  let folders = 0;
  function visit(parent: BookmarkNode) {
    for (const child of parent.children ?? []) {
      if (child.separator) continue;
      if (child.url != null) {
        bookmarks++;
      } else {
        folders++;
        visit(child);
      }
    }
  }
  visit(tree.bar);
  visit(tree.other);
  const count = (n: number, label: string) => `${n.toLocaleString()} ${label}${n === 1 ? "" : "s"}`;
  return [count(bookmarks, "bookmark"), count(folders, "folder")].join(" · ");
}
