import { useEffect, useState } from "react";
import type { BookmarkClipboard } from "@type/browser";
import { bookmarkClipboard } from "./browser-client";

/** True for a bookmark or folder the user can copy. The bar and Other bookmarks stay. */
export function canCopyBookmark(node: { id: string; separator: boolean } | null | undefined) {
  return !!node && !node.separator && node.id !== "bar" && node.id !== "other";
}

export function duplicateBookmarkLabel(folder: boolean) {
  return folder ? "Duplicate folder" : "Duplicate bookmark";
}

/** Loads the shared copy when `active` is true, such as while a menu is open. */
export function useBookmarkClipboard(active = true) {
  const [copied, setCopied] = useState<BookmarkClipboard | null>(null);
  useEffect(() => {
    if (!active) {
      return;
    }
    let live = true;
    void bookmarkClipboard()
      .then((next) => {
        if (live) {
          setCopied(next);
        }
      })
      .catch(() => {
        if (live) {
          setCopied(null);
        }
      });
    return () => {
      live = false;
    };
  }, [active]);
  return copied;
}
