import { BookmarkDivider } from "@/components/BookmarkDivider";
import { bookmarkSummary } from "@/lib/bookmarkSummary";
import { Button } from "@/components/Button";
import { ContextMenu, ContextMenuItem, ContextMenuSeparator } from "@/components/ContextMenu";
import { Dialog } from "@/components/Dialog";
import { EmptyState } from "@/components/EmptyState";
import { FavIcon } from "@/components/FavIcon";
import { SkeletonRows } from "@/components/Skeleton";
import { IconButton } from "@/components/IconButton";
import { PageNav } from "@/components/PageShell";
import { canCopyBookmark, duplicateBookmarkLabel, useBookmarkClipboard } from "@/lib/bookmark-clipboard";
import { deleteBookmark, deleteBookmarks, moveBookmark, createTab, importBookmarksHtml, exportBookmarksHtml, updateBookmark, addBookmark, checkBookmarkHealth, onBookmarkHealth, openFolderAsGroup, copyBookmark, duplicateBookmark, pasteBookmark } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { faviconKey, hostOf } from "@/lib/format";
import { parseRoute, useRoute } from "@/lib/route";
import { BOOKMARK_PAGE_DIVIDER_COLOR, horizontalDividerMetrics } from "@/lib/bookmark-divider";
import { BookmarkDropPlace, useAppearanceFromSettings, useBookmarks, useSettings, useSiteFavicons, findFolder, bookmarkRootsOf, bookmarkContains, BOOKMARK_DRAG_TYPE, bookmarkDropPlace, findBookmarkParent, listFolders } from "@/lib/use-browser";
import { ChevronRight, ClipboardPaste, Columns3, Copy, CopyPlus, Search, SearchX, LayoutGrid, List, Type, Plus, FolderOpen, FolderPlus, FolderInput, Trash2, ExternalLink, Folder, Group, Pencil, PencilLine, Link2, SeparatorHorizontal } from "lucide-react";
import { useRef, useState, useEffect, useMemo, useCallback, type DragEvent, type MouseEvent } from "react";
import { BookmarkHealthProgress, BookmarkHealthReport, BookmarkNode, BookmarkTree } from "../../../../types/browser";

type EditorState =
  | { mode: "add-link"; parentId: string }
  | { mode: "add-folder"; parentId: string }
  | { mode: "edit"; node: BookmarkNode };

type MenuState =
  | { kind: "item"; node: BookmarkNode; x: number; y: number }
  | { kind: "blank"; parentId: string; x: number; y: number };

type DropState = { id: string; place: BookmarkDropPlace };

type BookmarkView = "columns" | "cards" | "list" | "headlines";

const ROOT_FOLDERS = new Set(["bar", "other"]);

type SearchHit = {
  node: BookmarkNode;
  folders: BookmarkNode[];
};

function folderPath(tree: BookmarkTree | null, id: string): BookmarkNode[] {
  if (!tree) {
    return [];
  }
  const walk = (node: BookmarkNode, trail: BookmarkNode[]): BookmarkNode[] | null => {
    const next = [...trail, node];
    if (node.id === id) {
      return next;
    }
    for (const child of node.children ?? []) {
      if (child.url || child.separator) {
        continue;
      }
      const found = walk(child, next);
      if (found) {
        return found;
      }
    }
    return null;
  };
  return walk(tree.bar, []) ?? walk(tree.other, []) ?? [];
}

function FolderPath({ id, folders, onOpen }: { id: string; folders: BookmarkNode[]; onOpen: (id: string) => void }) {
  return (
    <nav id={id} aria-label="Folder" title={folders.map((folder) => folder.title).join(" / ")} className="flex min-w-0 flex-1 items-center gap-0.5 overflow-hidden">
      {folders.map((folder, index) => (
        <span key={folder.id} id={`${id}-${folder.id}`} className="flex min-w-0 items-center gap-0.5">
          {index > 0 ? <ChevronRight id={`${id}-${folder.id}-sep`} className="size-3 shrink-0 text-zinc-600" aria-hidden /> : null}
          <button
            id={`${id}-${folder.id}-button`}
            type="button"
            className={cn(
              "truncate rounded px-1 py-0.5 text-xs hover:bg-zinc-800 hover:text-zinc-100",
              index === folders.length - 1 ? "text-zinc-200" : "text-zinc-500",
            )}
            onClick={(event) => {
              event.stopPropagation();
              onOpen(folder.id);
            }}
          >
            {folder.title}
          </button>
        </span>
      ))}
    </nav>
  );
}

function BookmarkSearchList({
  hits,
  picked,
  drop,
  axis,
  onPick,
  onOpen,
  onContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
  onEdit,
  onDelete,
  onOpenFolder,
}: {
  hits: SearchHit[];
  picked: string[];
  drop: DropState | null;
  axis: "x" | "y";
  onPick: (event: MouseEvent, node: BookmarkNode, index: number, list: BookmarkNode[]) => void;
  onOpen: (node: BookmarkNode) => void;
  onContextMenu: (event: MouseEvent, node: BookmarkNode) => void;
  onDragStart: (event: DragEvent, node: BookmarkNode) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent, node: BookmarkNode) => void;
  onDrop: (event: DragEvent, node: BookmarkNode) => void;
  onEdit: (node: BookmarkNode) => void;
  onDelete: (node: BookmarkNode) => void;
  onOpenFolder: (id: string) => void;
}) {
  const icons = useSiteFavicons(hits.map((hit) => hit.node.url));
  const nodes = hits.map((hit) => hit.node);
  return (
    <div id="bookmarks-page-search-list" className="flex flex-col gap-1">
      {hits.map((hit, index) => {
        const node = hit.node;
        const domId = `bookmarks-search-${node.id}`;
        return (
          <div
            key={node.id}
            id={domId}
            draggable={!ROOT_FOLDERS.has(node.id)}
            aria-selected={picked.includes(node.id)}
            title={node.url ?? node.title}
            className={cn(
              "group flex cursor-default items-start gap-3 rounded-lg px-2 py-2 hover:bg-zinc-900",
              picked.includes(node.id) && "bg-sky-950/50 ring-1 ring-sky-800",
              dropChrome(drop, node.id, axis),
            )}
            onClick={(event) => onPick(event, node, index, nodes)}
            onDoubleClick={() => onOpen(node)}
            onContextMenu={(event) => onContextMenu(event, node)}
            onDragStart={(event) => onDragStart(event, node)}
            onDragEnd={onDragEnd}
            onDragOver={(event) => onDragOver(event, node)}
            onDrop={(event) => onDrop(event, node)}
          >
            <FavIcon id={`${domId}-icon`} url={node.url ?? ""} src={cachedIcon(icons, node.url)} className="mt-0.5 size-4" />
            <div id={`${domId}-copy`} className="min-w-0 flex-1">
              <span id={`${domId}-title`} className="block truncate text-sm font-medium">
                {node.title || node.url}
              </span>
              <span id={`${domId}-meta`} className="block truncate text-xs text-zinc-500">
                {node.url ? hostOf(node.url) : ""}
              </span>
              <div id={`${domId}-path`} className="mt-1 flex min-w-0">
                <FolderPath id={`${domId}-folders`} folders={hit.folders} onOpen={onOpenFolder} />
              </div>
            </div>
            <span
              id={`${domId}-actions`}
              className="flex shrink-0 items-center opacity-0 group-hover:opacity-100 focus-within:opacity-100"
              onClick={(event) => event.stopPropagation()}
            >
              <IconButton id={`${domId}-edit`} label="Edit" className="size-7" onClick={() => onEdit(node)}>
                <Pencil id={`${domId}-edit-icon`} aria-hidden />
              </IconButton>
              <IconButton id={`${domId}-delete`} label="Delete" className="size-7" onClick={() => onDelete(node)}>
                <Trash2 id={`${domId}-delete-icon`} aria-hidden />
              </IconButton>
            </span>
          </div>
        );
      })}
    </div>
  );
}

function BookmarkSeparatorLine({ id, label }: { id: string; label?: string }) {
  const metrics = horizontalDividerMetrics(useSettings());
  return (
    <BookmarkDivider
      id={id}
      orientation="horizontal"
      metrics={metrics}
      label={label}
      color={BOOKMARK_PAGE_DIVIDER_COLOR}
      className="min-w-0 flex-1"
    />
  );
}

function dropChrome(drop: DropState | null, id: string, axis: "x" | "y") {
  if (!drop || drop.id !== id) {
    return "";
  }
  if (drop.place === "into") {
    return "ring-1 ring-sky-500";
  }
  if (axis === "x") {
    return drop.place === "before" ? "shadow-[inset_2px_0_0_0_#0ea5e9]" : "shadow-[inset_-2px_0_0_0_#0ea5e9]";
  }
  return drop.place === "before" ? "shadow-[inset_0_2px_0_0_#0ea5e9]" : "shadow-[inset_0_-2px_0_0_#0ea5e9]";
}

export function BookmarksPage() {
  useAppearanceFromSettings();
  return (
    <div id="bookmarks-page" className="flex h-full bg-zinc-950 text-zinc-100">
      <PageNav id="bookmarks-page" page="bookmarks" />
      <BookmarkManager />
    </div>
  );
}

function BookmarkManager() {
  const tree = useBookmarks();
  const route = useRoute();
  const requestedFolder = route.kind === "page" ? route.params.get("folder") : null;
  const appliedFolder = useRef<string | null>(null);
  const [selectedId, setSelectedId] = useState("bar");
  const [query, setQuery] = useState("");
  const [view, setView] = useState<BookmarkView>("columns");
  const [editor, setEditor] = useState<EditorState | null>(null);
  const [renaming, setRenaming] = useState<BookmarkNode | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const copied = useBookmarkClipboard(menu !== null);
  const [status, setStatus] = useState<string | null>(null);
  const [health, setHealth] = useState<BookmarkHealthReport | null>(null);
  const [healthProgress, setHealthProgress] = useState<BookmarkHealthProgress | null>(null);
  const [healthRunning, setHealthRunning] = useState(false);
  const [drop, setDrop] = useState<DropState | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [moving, setMoving] = useState<string[] | null>(null);
  const anchorId = useRef<string | null>(null);
  const dragged = useRef(false);
  /** Ids being dragged; multi-select drags every selected root. */
  const draggingIds = useRef<string[]>([]);
  /** Last known folder path, used when the open folder is deleted. */
  const folderTrail = useRef<string[]>(["bar"]);

  const activeFolderId = (() => {
    if (findFolder(tree, selectedId)) {
      return selectedId;
    }
    for (let index = folderTrail.current.length - 1; index >= 0; index -= 1) {
      const id = folderTrail.current[index];
      if (id && findFolder(tree, id)) {
        return id;
      }
    }
    return "bar";
  })();
  const selected = findFolder(tree, activeFolderId) ?? tree?.bar ?? null;
  const path = folderPath(tree, selected?.id ?? "bar");
  const axis: "x" | "y" = view === "cards" ? "x" : "y";

  useEffect(() => {
    document.title = "Bookmarks";
  }, []);

  useEffect(() => {
    if (findFolder(tree, selectedId)) {
      folderTrail.current = folderPath(tree, selectedId).map((folder) => folder.id);
      return;
    }
    if (activeFolderId !== selectedId) {
      setSelectedId(activeFolderId);
    }
  }, [tree, selectedId, activeFolderId]);

  useEffect(() => {
    const unlisten = onBookmarkHealth((progress) => setHealthProgress(progress));
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, []);

  const checkLinks = () => {
    setHealthRunning(true);
    setHealth(null);
    setHealthProgress({ done: 0, total: 0 });
    void checkBookmarkHealth()
      .then((report) => {
        setHealth(report);
        const problems = report.failed.length + report.duplicates.length;
        setStatus(problems === 0 ? `Checked ${report.checked} links.` : null);
      })
      .catch((reason: unknown) => setStatus(String(reason)))
      .finally(() => setHealthRunning(false));
  };

  useEffect(() => {
    if (!requestedFolder || !tree || appliedFolder.current === requestedFolder) {
      return;
    }
    if (findFolder(tree, requestedFolder)) {
      appliedFolder.current = requestedFolder;
      setSelectedId(requestedFolder);
    }
  }, [requestedFolder, tree]);

  useEffect(() => {
    const onHash = () => {
      const next = parseRoute(window.location.hash);
      const folder = next.kind === "page" ? next.params.get("folder") : null;
      if (folder && findFolder(tree, folder)) {
        appliedFolder.current = folder;
        setSelectedId(folder);
        setQuery("");
      }
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [tree]);

  const hits = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle || !tree) {
      return null;
    }
    const found: SearchHit[] = [];
    const walk = (folder: BookmarkNode, trail: BookmarkNode[]) => {
      const next = [...trail, folder];
      for (const child of folder.children ?? []) {
        if (child.url && (child.title.toLowerCase().includes(needle) || child.url.toLowerCase().includes(needle))) {
          found.push({ node: child, folders: next });
        }
        walk(child, next);
      }
    };
    walk(tree.bar, []);
    walk(tree.other, []);
    return found;
  }, [query, tree]);

  const rows = hits ? hits.map((hit) => hit.node) : (selected?.children ?? []);

  const summary = useMemo(() => bookmarkSummary(tree), [tree]);

  useEffect(() => {
    setPicked([]);
    anchorId.current = null;
  }, [selectedId, query]);

  const report = (action: Promise<unknown>, success?: string) => {
    action
      .then(() => setStatus(success ?? null))
      .catch((reason: unknown) => setStatus(String(reason)));
  };

  const closeMenu = useCallback(() => setMenu(null), []);

  const addDivider = (parentId: string, index?: number) => {
    report(addBookmark(parentId, "", null, index, true));
  };

  const addDividerAfter = (node: BookmarkNode) => {
    const parent = findBookmarkParent(tree, node.id);
    if (parent) {
      addDivider(parent.parentId, parent.index + 1);
    }
  };

  const endDrag = () => {
    setDrop(null);
    draggingIds.current = [];
    window.setTimeout(() => {
      dragged.current = false;
    });
  };

  const orderedIds = (ids: string[]) => {
    const wanted = new Set(ids);
    const visible = rows.map((row) => row.id).filter((id) => wanted.has(id));
    return [...visible, ...ids.filter((id) => !visible.includes(id))];
  };

  const removeIds = async (ids: string[]) => {
    const targets = bookmarkRootsOf(tree, orderedIds(ids));
    try {
      await deleteBookmarks(targets);
      setPicked([]);
      setStatus(null);
    } catch (reason: unknown) {
      setStatus(String(reason));
    }
  };

  const moveIds = async (ids: string[], parentId: string, index?: number) => {
    const targets = bookmarkRootsOf(tree, orderedIds(ids)).filter(
      (id) => id !== parentId && !ROOT_FOLDERS.has(id) && !bookmarkContains(tree, id, parentId),
    );
    if (targets.length === 0) {
      return;
    }
    try {
      if (targets.length === 1) {
        await moveBookmark(targets[0]!, parentId, index);
      } else if (index === undefined) {
        for (const id of targets) {
          await moveBookmark(id, parentId);
        }
      } else {
        const siblings = findFolder(tree, parentId)?.children ?? [];
        const moving = new Set(targets);
        let dest = index;
        for (let i = 0; i < Math.min(index, siblings.length); i++) {
          if (moving.has(siblings[i]!.id)) {
            dest -= 1;
          }
        }
        dest = Math.max(0, dest);
        // Park at the end first so same-folder reorders keep relative order.
        for (const id of targets) {
          await moveBookmark(id, parentId);
        }
        for (let i = 0; i < targets.length; i++) {
          await moveBookmark(targets[i]!, parentId, dest + i);
        }
      }
      setPicked([]);
      anchorId.current = null;
      setStatus(null);
    } catch (reason: unknown) {
      setStatus(String(reason));
    }
  };

  const dragIdsOf = (node: BookmarkNode) => {
    if (picked.includes(node.id) && picked.length > 1) {
      return bookmarkRootsOf(tree, orderedIds(picked)).filter((id) => !ROOT_FOLDERS.has(id));
    }
    return ROOT_FOLDERS.has(node.id) ? [] : [node.id];
  };

  const onDragStart = (event: DragEvent, node: BookmarkNode) => {
    if (ROOT_FOLDERS.has(node.id)) {
      event.preventDefault();
      return;
    }
    dragged.current = true;
    const ids = dragIdsOf(node);
    draggingIds.current = ids;
    event.dataTransfer?.setData(BOOKMARK_DRAG_TYPE, node.id);
    if (node.url) {
      event.dataTransfer?.setData("text/uri-list", node.url);
    }
    event.dataTransfer!.effectAllowed = "move";
  };

  const allowDrop = (event: DragEvent, node: BookmarkNode) => {
    if (!event.dataTransfer?.types.includes(BOOKMARK_DRAG_TYPE)) {
      return;
    }
    if (draggingIds.current.includes(node.id)) {
      setDrop(null);
      return;
    }
    event.preventDefault();
    const place = bookmarkDropPlace(event, node, axis);
    setDrop((current) => (current?.id === node.id && current.place === place ? current : { id: node.id, place }));
  };

  const commitDrop = (event: DragEvent, node: BookmarkNode) => {
    event.preventDefault();
    event.stopPropagation();
    const fallback = event.dataTransfer?.getData(BOOKMARK_DRAG_TYPE);
    const ids = draggingIds.current.length > 0 ? draggingIds.current : fallback ? [fallback] : [];
    const place = bookmarkDropPlace(event, node, axis);
    setDrop(null);
    draggingIds.current = [];
    if (!tree || ids.length === 0 || ids.includes(node.id)) {
      return;
    }
    if (place === "into") {
      if (node.url || node.separator) {
        return;
      }
      void moveIds(ids, node.id);
      return;
    }
    const parent = findBookmarkParent(tree, node.id);
    if (!parent) {
      return;
    }
    void moveIds(ids, parent.parentId, place === "after" ? parent.index + 1 : parent.index);
  };

  const dropIntoFolder = (event: DragEvent, folderId: string) => {
    event.preventDefault();
    const fallback = event.dataTransfer?.getData(BOOKMARK_DRAG_TYPE);
    const ids = draggingIds.current.length > 0 ? draggingIds.current : fallback ? [fallback] : [];
    setDrop(null);
    draggingIds.current = [];
    if (ids.length === 0 || ids.includes(folderId)) {
      return;
    }
    void moveIds(ids, folderId);
  };

  const clearPick = useCallback(() => {
    setPicked([]);
    anchorId.current = null;
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || picked.length === 0 || menu || editor || renaming || moving) {
        return;
      }
      event.preventDefault();
      clearPick();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [picked.length, menu, editor, renaming, moving, clearPick]);

  const pickRow = (event: MouseEvent, node: BookmarkNode, index: number, list: BookmarkNode[] = rows) => {
    if (dragged.current) {
      dragged.current = false;
      return;
    }
    if (event.shiftKey && !event.ctrlKey && !event.metaKey) {
      const anchor = list.findIndex((row) => row.id === anchorId.current);
      const start = anchor < 0 ? index : Math.min(anchor, index);
      const end = anchor < 0 ? index : Math.max(anchor, index);
      setPicked(list.slice(start, end + 1).map((row) => row.id));
      return;
    }
    if (event.ctrlKey || event.metaKey) {
      setPicked((current) => (current.includes(node.id) ? current.filter((id) => id !== node.id) : [...current, node.id]));
      anchorId.current = node.id;
      return;
    }
    if (node.url || node.separator) {
      setPicked([node.id]);
      anchorId.current = node.id;
      return;
    }
    setSelectedId(node.id);
    setQuery("");
  };

  const openRow = (node: BookmarkNode) => {
    if (node.url) {
      void createTab(node.url);
    }
  };

  const showFolder = (id: string) => {
    setSelectedId(id);
    setQuery("");
    setEditor(null);
    setPicked([]);
    anchorId.current = null;
  };

  const openRowMenu = (event: MouseEvent, node: BookmarkNode) => {
    event.preventDefault();
    if (!picked.includes(node.id)) {
      setPicked([node.id]);
      anchorId.current = node.id;
    }
    setMenu({ kind: "item", node, x: event.clientX, y: event.clientY });
  };

  const openBlankMenu = (event: MouseEvent, parentId: string) => {
    event.preventDefault();
    clearPick();
    setMenu({ kind: "blank", parentId, x: event.clientX, y: event.clientY });
  };

  const menuTargets =
    menu?.kind === "item" && picked.includes(menu.node.id) && picked.length > 1
      ? picked
      : menu?.kind === "item"
        ? [menu.node.id]
        : [];
  const bulkMenu = menuTargets.length > 1;

  return (
    <div id="bookmarks-page-main" className="flex min-w-0 flex-1 flex-col">
      <header id="bookmarks-page-header" className="flex h-[var(--toolbar-height)] shrink-0 items-center gap-2 border-b border-zinc-800 px-3">
        <nav id="bookmarks-page-path" aria-label="Folder" className="flex min-w-0 items-center gap-0.5">
          {path.map((folder, index) => (
            <span key={folder.id} id={`bookmarks-page-crumb-${folder.id}`} className="flex min-w-0 items-center gap-0.5">
              {index > 0 ? <ChevronRight id={`bookmarks-page-crumb-${folder.id}-sep`} className="size-3 shrink-0 text-zinc-600" aria-hidden /> : null}
              <button
                id={`bookmarks-page-crumb-${folder.id}-button`}
                type="button"
                className={cn(
                  "truncate rounded px-1.5 py-0.5 text-sm hover:bg-zinc-800",
                  index === path.length - 1 ? "font-medium text-zinc-100" : "text-zinc-400",
                  drop?.id === folder.id && "ring-1 ring-sky-500",
                )}
                onClick={() => {
                  setSelectedId(folder.id);
                  setQuery("");
                }}
                onDragOver={(event) => allowDrop(event, folder)}
                onDrop={(event) => dropIntoFolder(event, folder.id)}
              >
                {folder.title}
              </button>
            </span>
          ))}
        </nav>
        <label id="bookmarks-page-search" className="ml-auto flex h-7 w-52 items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-900 px-2">
          <Search id="bookmarks-page-search-icon" className="size-3.5 text-zinc-500" aria-hidden />
          <input
            id="bookmarks-page-search-input"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search"
            className="min-w-0 flex-1 bg-transparent text-xs outline-none placeholder:text-zinc-500"
          />
        </label>
        <div id="bookmarks-page-views" className="flex items-center rounded-md border border-zinc-800 p-0.5">
          {(
            [
              ["columns", Columns3, "Columns"],
              ["cards", LayoutGrid, "Cards"],
              ["list", List, "List"],
              ["headlines", Type, "Headlines"],
            ] as const
          ).map(([id, Icon, label]) => (
            <button
              key={id}
              id={`bookmarks-page-view-${id}`}
              type="button"
              title={label}
              aria-label={label}
              aria-pressed={view === id}
              className={cn(
                "inline-flex size-6 items-center justify-center rounded text-zinc-400 hover:text-zinc-100",
                view === id && "bg-zinc-800 text-zinc-100",
              )}
              onClick={() => setView(id)}
            >
              <Icon id={`bookmarks-page-view-${id}-icon`} className="size-3.5" aria-hidden />
            </button>
          ))}
        </div>
        <IconButton id="bookmarks-page-health" label="Check links" disabled={healthRunning} onClick={checkLinks}>
          <Link2 id="bookmarks-page-health-icon" aria-hidden />
        </IconButton>
        <Button
          id="bookmarks-page-import"
          size="xs"
          variant="ghost"
          onClick={() =>
            void importBookmarksHtml()
              .then((count) => count !== null && setStatus(`Imported ${count} bookmarks into Other bookmarks.`))
              .catch((reason: unknown) => setStatus(String(reason)))
          }
        >
          Import
        </Button>
        <Button
          id="bookmarks-page-export"
          size="xs"
          variant="ghost"
          onClick={() =>
            void exportBookmarksHtml()
              .then((saved) => saved && setStatus("Bookmarks exported."))
              .catch((reason: unknown) => setStatus(String(reason)))
          }
        >
          Export
        </Button>
        {selected && !hits ? (
          <>
            <IconButton id="bookmarks-page-add-link" label="Add bookmark" onClick={() => setEditor({ mode: "add-link", parentId: selected.id })}>
              <Plus id="bookmarks-page-add-link-icon" aria-hidden />
            </IconButton>
            <IconButton id="bookmarks-page-add-folder" label="New folder" onClick={() => setEditor({ mode: "add-folder", parentId: selected.id })}>
              <FolderPlus id="bookmarks-page-add-folder-icon" aria-hidden />
            </IconButton>
            <IconButton id="bookmarks-page-add-divider" label="Add horizontal divider" onClick={() => addDivider(selected.id)}>
              <SeparatorHorizontal id="bookmarks-page-add-divider-icon" aria-hidden />
            </IconButton>
          </>
        ) : null}
      </header>
      {picked.length > 1 ? (
        <div id="bookmarks-page-selection" className="flex h-9 shrink-0 items-center gap-2 border-b border-zinc-800 px-3 text-xs text-zinc-300">
          <span id="bookmarks-page-selection-count">{picked.length} selected</span>
          <Button id="bookmarks-page-move" size="xs" onClick={() => setMoving(picked)}>
            <FolderInput id="bookmarks-page-move-icon" className="size-3.5" aria-hidden />
            Move
          </Button>
          <Button id="bookmarks-page-delete" size="xs" variant="destructive" onClick={() => void removeIds(picked)}>
            <Trash2 id="bookmarks-page-delete-icon" className="size-3.5" aria-hidden />
            Delete
          </Button>
        </div>
      ) : null}
      {status ? (
        <div id="bookmarks-page-status" className="shrink-0 border-b border-zinc-800 px-3 py-1.5 text-xs text-zinc-400">
          {status}
        </div>
      ) : null}
      {healthRunning || health ? (
        <BookmarkHealthPanel
          running={healthRunning}
          progress={healthProgress}
          report={health}
          onClose={() => {
            setHealth(null);
            if (health && status === `Checked ${health.checked} links.`) {
              setStatus(null);
            }
          }}
          onOpen={(url) => void createTab(url)}
          onDelete={(id) => {
            void deleteBookmark(id).then(() => {
              setHealth((current) => (current ? withoutBookmark(current, id) : current));
            });
          }}
        />
      ) : null}
      <div
        id="bookmarks-page-items"
        className={cn("min-h-0 flex-1", view === "columns" && !hits ? "overflow-hidden" : "overflow-y-auto p-3")}
        onClick={(event) => {
          if (event.target === event.currentTarget) {
            clearPick();
          }
        }}
        onDragOver={(event) => {
          if (event.dataTransfer.types.includes(BOOKMARK_DRAG_TYPE)) {
            event.preventDefault();
          }
        }}
        onDrop={(event) => {
          if (!selected || hits || view === "columns") {
            return;
          }
          const fallback = event.dataTransfer.getData(BOOKMARK_DRAG_TYPE);
          const ids = draggingIds.current.length > 0 ? draggingIds.current : fallback ? [fallback] : [];
          if (ids.length === 0) {
            return;
          }
          event.preventDefault();
          setDrop(null);
          draggingIds.current = [];
          void moveIds(ids, selected.id);
        }}
      >
        {view === "columns" && !hits && tree ? (
          <BookmarkColumns
            roots={[tree.bar, tree.other]}
            summary={summary}
            path={path}
            picked={picked}
            drop={drop}
            onPick={pickRow}
            onOpen={openRow}
            onContextMenu={openRowMenu}
            onBlankContextMenu={openBlankMenu}
            onDragStart={onDragStart}
            onDragEnd={endDrag}
            onDragOver={allowDrop}
            onDrop={commitDrop}
            onDropInto={dropIntoFolder}
            onClearPick={clearPick}
          />
        ) : hits ? (
          <div id="bookmarks-page-results-wrap" className="mx-auto flex w-full max-w-[900px] flex-col">
            <p id="bookmarks-page-results" className="mb-2 text-xs text-zinc-500">
              {hits.length} results for “{query.trim()}”
            </p>
            {hits.length === 0 ? (
              <EmptyState id="bookmarks-page-empty" icon={SearchX} title="No bookmarks match that search" hint="Try part of the title or the address." />
            ) : (
              <BookmarkSearchList
                hits={hits}
                picked={picked}
                drop={drop}
                axis={axis}
                onPick={pickRow}
                onOpen={openRow}
                onContextMenu={openRowMenu}
                onDragStart={onDragStart}
                onDragEnd={endDrag}
                onDragOver={allowDrop}
                onDrop={commitDrop}
                onEdit={(node) => (node.separator ? setRenaming(node) : setEditor({ mode: "edit", node }))}
                onDelete={(node) => void removeIds([node.id])}
                onOpenFolder={showFolder}
              />
            )}
          </div>
        ) : !tree ? (
          <SkeletonRows id="bookmarks-page-loading" rows={6} icon className="p-1" />
        ) : rows.length === 0 ? (
          <EmptyState
            id="bookmarks-page-empty"
            icon={FolderOpen}
            title="This folder is empty"
            hint="Drag bookmarks here, or press Ctrl+D on a page to bookmark it."
          />
        ) : (
          <BookmarkGrid
            rows={rows}
            view={view === "columns" ? "list" : view}
            axis={axis}
            picked={picked}
            drop={drop}
            onPick={pickRow}
            onOpen={openRow}
            onContextMenu={openRowMenu}
            onDragStart={onDragStart}
            onDragEnd={endDrag}
            onDragOver={allowDrop}
            onDrop={commitDrop}
            onEdit={(node) => (node.separator ? setRenaming(node) : setEditor({ mode: "edit", node }))}
            onDelete={(node) => void removeIds([node.id])}
          />
        )}
      </div>

      {menu?.kind === "blank" ? (
        <ContextMenu id="bookmarks-blank-menu" label="Folder" x={menu.x} y={menu.y} onClose={closeMenu}>
          <ContextMenuItem
            id="bookmarks-blank-menu-add-link"
            icon={<Plus />}
            label="Add bookmark"
            onClick={() => {
              setEditor({ mode: "add-link", parentId: menu.parentId });
              closeMenu();
            }}
          />
          <ContextMenuItem
            id="bookmarks-blank-menu-add-folder"
            icon={<FolderPlus />}
            label="Add folder"
            onClick={() => {
              setEditor({ mode: "add-folder", parentId: menu.parentId });
              closeMenu();
            }}
          />
          <ContextMenuSeparator id="bookmarks-blank-menu-separator" />
          <ContextMenuItem
            id="bookmarks-blank-menu-add-divider"
            icon={<SeparatorHorizontal />}
            label="Add divider"
            onClick={() => {
              addDivider(menu.parentId);
              closeMenu();
            }}
          />
          <ContextMenuSeparator id="bookmarks-blank-menu-clipboard-separator" />
          <ContextMenuItem
            id="bookmarks-blank-menu-paste"
            icon={<ClipboardPaste />}
            label="Paste"
            disabled={!copied}
            title={copied ? undefined : "Copy a bookmark or folder first."}
            onClick={() => {
              if (!copied) {
                return;
              }
              report(pasteBookmark(menu.parentId));
              closeMenu();
            }}
          />
        </ContextMenu>
      ) : null}

      {menu?.kind === "item" ? (
        <ContextMenu id="bookmarks-menu" label="Bookmark" x={menu.x} y={menu.y} onClose={closeMenu}>
          {bulkMenu || menu.node.separator ? null : menu.node.url ? (
            <>
              <ContextMenuItem
                id="bookmarks-menu-open"
                icon={<ExternalLink />}
                label="Open in new tab"
                onClick={() => {
                  void createTab(menu.node.url ?? "");
                  closeMenu();
                }}
              />
              <ContextMenuItem
                id="bookmarks-menu-open-background"
                icon={<ExternalLink />}
                label="Open in background tab"
                onClick={() => {
                  void createTab(menu.node.url ?? "", true);
                  closeMenu();
                }}
              />
              {hits ? (
                <ContextMenuItem
                  id="bookmarks-menu-show-folder"
                  icon={<Folder />}
                  label="Open folder"
                  onClick={() => {
                    const parent = findBookmarkParent(tree, menu.node.id);
                    if (parent) {
                      showFolder(parent.parentId);
                    }
                    closeMenu();
                  }}
                />
              ) : null}
            </>
          ) : bulkMenu ? null : (
            <>
              <ContextMenuItem
                id="bookmarks-menu-open-folder"
                icon={<Folder />}
                label="Open folder"
                onClick={() => {
                  setSelectedId(menu.node.id);
                  setQuery("");
                  closeMenu();
                }}
              />
              <ContextMenuItem
                id="bookmarks-menu-open-group"
                icon={<Group />}
                label="Open all as a tab group"
                onClick={() => {
                  void openFolderAsGroup(menu.node.id);
                  closeMenu();
                }}
              />
            </>
          )}
          {bulkMenu || menu.node.separator ? null : (
            <>
              <ContextMenuSeparator id="bookmarks-menu-separator" />
              <ContextMenuItem
                id="bookmarks-menu-edit"
                icon={<Pencil />}
                label="Edit"
                onClick={() => {
                  setEditor({ mode: "edit", node: menu.node });
                  closeMenu();
                }}
              />
              <ContextMenuItem
                id="bookmarks-menu-rename"
                icon={<PencilLine />}
                label="Rename"
                onClick={() => {
                  setRenaming(menu.node);
                  closeMenu();
                }}
              />
            </>
          )}
          {bulkMenu || hits || ROOT_FOLDERS.has(menu.node.id) ? null : (
            <ContextMenuItem
              id="bookmarks-menu-add-divider"
              icon={<SeparatorHorizontal />}
              label="Add divider below"
              onClick={() => {
                addDividerAfter(menu.node);
                closeMenu();
              }}
            />
          )}
          {bulkMenu ? null : (
            <>
              <ContextMenuSeparator id="bookmarks-menu-clipboard-separator" />
              {canCopyBookmark(menu.node) ? (
                <>
                  <ContextMenuItem
                    id="bookmarks-menu-duplicate"
                    icon={<CopyPlus />}
                    label={duplicateBookmarkLabel(!menu.node.url && !menu.node.separator)}
                    onClick={() => {
                      report(duplicateBookmark(menu.node.id));
                      closeMenu();
                    }}
                  />
                  <ContextMenuItem
                    id="bookmarks-menu-copy"
                    icon={<Copy />}
                    label="Copy"
                    onClick={() => {
                      report(copyBookmark(menu.node.id));
                      closeMenu();
                    }}
                  />
                </>
              ) : null}
              <ContextMenuItem
                id="bookmarks-menu-paste"
                icon={<ClipboardPaste />}
                label="Paste"
                disabled={!copied}
                title={copied ? undefined : "Copy a bookmark or folder first."}
                onClick={() => {
                  if (!copied) {
                    return;
                  }
                  report(pasteBookmark(findBookmarkParent(tree, menu.node.id)?.parentId ?? "bar", menu.node.id));
                  closeMenu();
                }}
              />
            </>
          )}
          {menu.node.separator && !bulkMenu ? (
            <ContextMenuItem
              id="bookmarks-menu-label"
              icon={<PencilLine />}
              label={menu.node.title.trim() ? "Edit label" : "Add label"}
              onClick={() => {
                setRenaming(menu.node);
                closeMenu();
              }}
            />
          ) : null}
          {menu.node.separator && !bulkMenu ? null : (
            <ContextMenuItem
              id="bookmarks-menu-move"
              icon={<FolderInput />}
              label={bulkMenu ? `Move ${menuTargets.length} to folder` : "Move to folder"}
              onClick={() => {
                setMoving(menuTargets);
                closeMenu();
              }}
            />
          )}
          <ContextMenuItem
            id="bookmarks-menu-delete"
            icon={<Trash2 />}
            label={bulkMenu ? `Delete ${menuTargets.length}` : "Delete"}
            danger
            onClick={() => {
              void removeIds(menuTargets);
              closeMenu();
            }}
          />
        </ContextMenu>
      ) : null}

      {moving ? (
        <MoveDialog
          tree={tree}
          ids={moving}
          onClose={() => setMoving(null)}
          onMove={(parentId) => {
            void moveIds(moving, parentId);
            setMoving(null);
          }}
        />
      ) : null}

      {editor ? (
        <BookmarkDialog
          key={editor.mode === "edit" ? editor.node.id : editor.mode}
          editor={editor}
          tree={tree}
          onClose={() => setEditor(null)}
          onOpenFolder={showFolder}
          onSave={(title, url) => {
            const action =
              editor.mode === "edit"
                ? updateBookmark(editor.node.id, title, editor.node.url ? url : null)
                : addBookmark(editor.parentId, title, editor.mode === "add-link" ? url : null);
            report(action);
            setEditor(null);
          }}
        />
      ) : null}

      {renaming ? (
        <RenameDialog
          key={renaming.id}
          node={renaming}
          onClose={() => setRenaming(null)}
          onSave={(title) => {
            report(updateBookmark(renaming.id, title, renaming.url));
            setRenaming(null);
          }}
        />
      ) : null}
    </div>
  );
}

type ItemView = Exclude<BookmarkView, "columns">;

type BookmarkColumn = {
  key: string;
  title: string;
  parentId: string | null;
  nodes: BookmarkNode[];
  activeId: string | null;
};

type BookmarkColumnsProps = {
  roots: [BookmarkNode, BookmarkNode];
  summary: string;
  path: BookmarkNode[];
  picked: string[];
  drop: DropState | null;
  onPick: (event: MouseEvent, node: BookmarkNode, index: number, list: BookmarkNode[]) => void;
  onOpen: (node: BookmarkNode) => void;
  onContextMenu: (event: MouseEvent, node: BookmarkNode) => void;
  onBlankContextMenu: (event: MouseEvent, parentId: string) => void;
  onDragStart: (event: DragEvent, node: BookmarkNode) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent, node: BookmarkNode) => void;
  onDrop: (event: DragEvent, node: BookmarkNode) => void;
  onDropInto: (event: DragEvent, folderId: string) => void;
  onClearPick: () => void;
};

function BookmarkColumns({
  roots,
  summary,
  path,
  picked,
  drop,
  onPick,
  onOpen,
  onContextMenu,
  onBlankContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
  onDropInto,
  onClearPick,
}: BookmarkColumnsProps) {
  const endRef = useRef<HTMLDivElement>(null);
  const pathKey = path.map((folder) => folder.id).join("/");
  const columns: BookmarkColumn[] = [
    {
      key: "root",
      title: "Bookmarks",
      parentId: null,
      nodes: roots,
      activeId: path[0]?.id ?? null,
    },
    ...path.map((folder, index) => ({
      key: folder.id,
      title: folder.title || "Folder",
      parentId: folder.id,
      nodes: folder.children ?? [],
      activeId: path[index + 1]?.id ?? null,
    })),
  ];

  useEffect(() => {
    endRef.current?.scrollIntoView({ inline: "nearest", block: "nearest", behavior: "smooth" });
  }, [pathKey]);

  const icons = useSiteFavicons(columns.flatMap((column) => column.nodes.map((node) => node.url)));

  return (
    <div id="bookmarks-page-columns" className="flex h-full overflow-x-auto overflow-y-hidden">
      {columns.map((column, columnIndex) => {
        const last = columnIndex === columns.length - 1;
        return (
          <div
            key={column.key}
            id={`bookmarks-column-${column.key}`}
            ref={last ? endRef : undefined}
            className="flex h-full w-72 shrink-0 flex-col border-r border-zinc-800"
            onDragOver={(event) => {
              if (column.parentId && event.dataTransfer.types.includes(BOOKMARK_DRAG_TYPE)) {
                event.preventDefault();
              }
            }}
            onDrop={(event) => {
              if (!column.parentId) {
                return;
              }
              const target = event.target;
              if (target instanceof Element && target.closest("[id^='bookmarks-item-']")) {
                return;
              }
              onDropInto(event, column.parentId);
            }}
          >
            <div id={`bookmarks-column-${column.key}-header`} className="flex h-9 shrink-0 items-center gap-2 border-b border-zinc-800 px-3">
              <span id={`bookmarks-column-${column.key}-title`} className="min-w-0 flex-1 truncate text-xs font-medium text-zinc-300">
                {column.title}
              </span>
              <span id={`bookmarks-column-${column.key}-count`} className="text-[11px] tabular-nums text-zinc-500">
                {column.nodes.length}
              </span>
            </div>
            <div
              id={`bookmarks-column-${column.key}-items`}
              role="listbox"
              aria-label={column.title}
              className="min-h-0 flex-1 overflow-y-auto py-1"
              onClick={(event) => {
                if (event.target === event.currentTarget) {
                  onClearPick();
                }
              }}
              onContextMenu={(event) => {
                if (!column.parentId) {
                  return;
                }
                const target = event.target;
                if (target instanceof Element && target.closest("[id^='bookmarks-item-']")) {
                  return;
                }
                onBlankContextMenu(event, column.parentId);
              }}
            >
              {column.nodes.length === 0 ? (
                <p id={`bookmarks-column-${column.key}-empty`} className="px-3 py-6 text-center text-xs text-zinc-500">
                  Empty folder
                </p>
              ) : (
                column.nodes.map((node, index) => (
                  <BookmarkColumnRow
                    key={node.id}
                    node={node}
                    active={column.activeId === node.id}
                    chosen={picked.includes(node.id)}
                    dropClass={dropChrome(drop, node.id, "y")}
                    icon={cachedIcon(icons, node.url)}
                    onClick={(event) => onPick(event, node, index, column.nodes)}
                    onDoubleClick={() => onOpen(node)}
                    onContextMenu={(event) => onContextMenu(event, node)}
                    onDragStart={(event) => onDragStart(event, node)}
                    onDragEnd={onDragEnd}
                    onDragOver={(event) => onDragOver(event, node)}
                    onDrop={(event) => onDrop(event, node)}
                  />
                ))
              )}
            </div>
            {column.key === "root" && (
              <p
                id="bookmarks-column-root-ai-count"
                className="shrink-0 border-t border-zinc-800 px-3 py-2 text-xs tabular-nums text-zinc-400"
              >
                {summary}
              </p>
            )}
          </div>
        );
      })}
    </div>
  );
}

type BookmarkColumnRowProps = {
  node: BookmarkNode;
  active: boolean;
  chosen: boolean;
  dropClass: string;
  icon: string;
  onClick: (event: MouseEvent) => void;
  onDoubleClick: () => void;
  onContextMenu: (event: MouseEvent) => void;
  onDragStart: (event: DragEvent) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent) => void;
  onDrop: (event: DragEvent) => void;
};

function BookmarkColumnRow({
  node,
  active,
  chosen,
  dropClass,
  icon,
  onClick,
  onDoubleClick,
  onContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
}: BookmarkColumnRowProps) {
  const domId = `bookmarks-item-${node.id}`;
  const folder = !node.url && !node.separator;
  return (
    <div
      id={domId}
      role="option"
      aria-selected={active || chosen}
      draggable={!ROOT_FOLDERS.has(node.id)}
      title={node.url ?? node.title}
      className={cn(
        "mx-1 flex cursor-default items-center gap-2 rounded-md px-2 text-left select-none",
        node.separator ? "min-h-8" : "h-8",
        active ? "bg-sky-950 text-sky-300" : "hover:bg-zinc-900",
        chosen && !active && "bg-sky-950/60 ring-1 ring-inset ring-sky-800",
        dropClass,
      )}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onContextMenu={onContextMenu}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      {node.separator ? (
        <BookmarkSeparatorLine id={`${domId}-line`} label={node.title} />
      ) : node.url ? (
        <FavIcon id={`${domId}-icon`} url={node.url} src={icon} className="size-4" />
      ) : (
        <Folder id={`${domId}-icon`} className="size-4 shrink-0 text-amber-400" aria-hidden />
      )}
      {node.separator ? null : (
        <span id={`${domId}-title`} className="min-w-0 flex-1 truncate text-sm">
          {node.title || node.url}
        </span>
      )}
      {folder ? (
        <ChevronRight id={`${domId}-chevron`} className={cn("size-3.5 shrink-0", active ? "text-sky-300" : "text-zinc-600")} aria-hidden />
      ) : null}
    </div>
  );
}

type BookmarkGridProps = {
  rows: BookmarkNode[];
  view: ItemView;
  axis: "x" | "y";
  picked: string[];
  drop: DropState | null;
  onPick: (event: MouseEvent, node: BookmarkNode, index: number) => void;
  onOpen: (node: BookmarkNode) => void;
  onContextMenu: (event: MouseEvent, node: BookmarkNode) => void;
  onDragStart: (event: DragEvent, node: BookmarkNode) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent, node: BookmarkNode) => void;
  onDrop: (event: DragEvent, node: BookmarkNode) => void;
  onEdit: (node: BookmarkNode) => void;
  onDelete: (node: BookmarkNode) => void;
};

function BookmarkGrid({
  rows,
  view,
  axis,
  picked,
  drop,
  onPick,
  onOpen,
  onContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
  onEdit,
  onDelete,
}: BookmarkGridProps) {
  const icons = useSiteFavicons(rows.map((node) => node.url));
  return (
    <div
      id="bookmarks-page-grid"
      className={cn(
        view === "cards" && "grid grid-cols-[repeat(auto-fill,minmax(14rem,1fr))] gap-2",
        view === "list" && "flex flex-col gap-0.5",
        view === "headlines" && "flex flex-col",
      )}
    >
      {rows.map((node, index) => (
        <BookmarkItem
          key={node.id}
          node={node}
          view={view}
          chosen={picked.includes(node.id)}
          dropClass={dropChrome(drop, node.id, axis)}
          icon={cachedIcon(icons, node.url)}
          onClick={(event) => onPick(event, node, index)}
          onDoubleClick={() => onOpen(node)}
          onContextMenu={(event) => onContextMenu(event, node)}
          onDragStart={(event) => onDragStart(event, node)}
          onDragEnd={onDragEnd}
          onDragOver={(event) => onDragOver(event, node)}
          onDrop={(event) => onDrop(event, node)}
          onEdit={() => onEdit(node)}
          onDelete={() => onDelete(node)}
        />
      ))}
    </div>
  );
}

type BookmarkItemProps = {
  node: BookmarkNode;
  view: ItemView;
  chosen: boolean;
  dropClass: string;
  icon: string;
  onClick: (event: MouseEvent) => void;
  onDoubleClick: () => void;
  onContextMenu: (event: MouseEvent) => void;
  onDragStart: (event: DragEvent) => void;
  onDragEnd: () => void;
  onDragOver: (event: DragEvent) => void;
  onDrop: (event: DragEvent) => void;
  onEdit: () => void;
  onDelete: () => void;
};

function BookmarkItem({
  node,
  view,
  chosen,
  dropClass,
  icon,
  onClick,
  onDoubleClick,
  onContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDrop,
  onEdit,
  onDelete,
}: BookmarkItemProps) {
  const domId = `bookmarks-item-${node.id}`;
  const folder = !node.url && !node.separator;
  return (
    <div
      id={domId}
      draggable={!ROOT_FOLDERS.has(node.id)}
      aria-selected={chosen}
      title={node.url ?? node.title}
      className={cn(
        "group relative flex min-w-0 cursor-default items-center text-left",
        view === "cards" && !node.separator && "h-[4.25rem] gap-3 rounded-xl border border-zinc-800 bg-zinc-900 px-3 shadow-sm hover:border-zinc-700 hover:shadow-md",
        view === "cards" && node.separator && "min-h-10 gap-3 rounded-xl border border-zinc-800 bg-zinc-900 px-3",
        view === "list" && !node.separator && "h-10 gap-3 rounded-lg px-2 hover:bg-zinc-900",
        view === "list" && node.separator && "min-h-10 gap-3 rounded-lg px-2 hover:bg-zinc-900",
        view === "headlines" && !node.separator && "h-8 gap-2 rounded-md px-2 hover:bg-zinc-900",
        view === "headlines" && node.separator && "min-h-8 gap-2 rounded-md px-2 hover:bg-zinc-900",
        chosen && "bg-sky-950/50 ring-1 ring-sky-800",
        dropClass,
      )}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onContextMenu={onContextMenu}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      {node.separator ? (
        <BookmarkSeparatorLine id={`${domId}-line`} label={node.title} />
      ) : node.url ? (
        <FavIcon id={`${domId}-icon`} url={node.url} src={icon} className={view === "cards" ? "size-5" : "size-4"} />
      ) : (
        <Folder id={`${domId}-icon`} className={cn("shrink-0 text-amber-400", view === "cards" ? "size-5" : "size-4")} aria-hidden />
      )}
      {node.separator ? null : (
        <span id={`${domId}-copy`} className="min-w-0 flex-1">
          <span id={`${domId}-title`} className={cn("block truncate", view === "headlines" ? "text-sm" : "text-sm font-medium")}>
            {node.title || node.url}
          </span>
          {view === "headlines" ? null : (
            <span id={`${domId}-meta`} className="block truncate text-xs text-zinc-500">
              {node.url ? hostOf(node.url) : `${node.children?.length ?? 0} items`}
            </span>
          )}
        </span>
      )}
      {view === "headlines" ? null : (
        <span
          id={`${domId}-actions`}
          className="flex shrink-0 items-center opacity-0 group-hover:opacity-100 focus-within:opacity-100"
          onClick={(event) => event.stopPropagation()}
        >
          {node.separator ? (
            <IconButton id={`${domId}-label`} label={node.title.trim() ? "Edit label" : "Add label"} className="size-7" onClick={onEdit}>
              <PencilLine id={`${domId}-label-icon`} aria-hidden />
            </IconButton>
          ) : null}
          {folder || node.separator ? null : (
            <IconButton id={`${domId}-edit`} label="Edit" className="size-7" onClick={onEdit}>
              <Pencil id={`${domId}-edit-icon`} aria-hidden />
            </IconButton>
          )}
          {folder ? (
            <IconButton id={`${domId}-edit`} label="Rename" className="size-7" onClick={onEdit}>
              <Pencil id={`${domId}-edit-icon`} aria-hidden />
            </IconButton>
          ) : null}
          <IconButton id={`${domId}-delete`} label="Delete" className="size-7" onClick={onDelete}>
            <Trash2 id={`${domId}-delete-icon`} aria-hidden />
          </IconButton>
        </span>
      )}
    </div>
  );
}

type MoveDialogProps = {
  tree: BookmarkTree | null;
  ids: string[];
  onClose: () => void;
  onMove: (parentId: string) => void;
};

function MoveDialog({ tree, ids, onClose, onMove }: MoveDialogProps) {
  const folders = listFolders(tree).filter(
    (folder) => !ids.includes(folder.id) && !ids.some((id) => bookmarkContains(tree, id, folder.id)),
  );
  const [parentId, setParentId] = useState(folders[0]?.id ?? "other");
  const blocked = ids.includes(parentId) || ids.some((id) => bookmarkContains(tree, id, parentId));

  return (
    <Dialog id="bookmarks-move-dialog" title={ids.length > 1 ? `Move ${ids.length} bookmarks` : "Move to folder"} open onClose={onClose} panelClassName="max-w-md">
      <form
        id="bookmarks-move-form"
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!blocked && parentId) {
            onMove(parentId);
          }
        }}
      >
        <label id="bookmarks-move-folder-label" className="flex flex-col gap-1 text-xs text-zinc-400">
          Folder
          <select
            id="bookmarks-move-folder"
            value={parentId}
            onChange={(event) => setParentId(event.target.value)}
            className="h-8 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100 outline-none focus:border-sky-500"
          >
            {folders.map((folder) => (
              <option key={folder.id} id={`bookmarks-move-folder-${folder.id}`} value={folder.id}>
                {`${"  ".repeat(folder.depth)}${folder.title}`}
              </option>
            ))}
          </select>
        </label>
        <div id="bookmarks-move-actions" className="flex justify-end gap-2 pt-1">
          <Button id="bookmarks-move-cancel" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id="bookmarks-move-save" type="submit" variant="primary" disabled={blocked || !parentId}>
            Move
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

type BookmarkDialogProps = {
  editor: EditorState;
  tree: BookmarkTree | null;
  onClose: () => void;
  onOpenFolder: (id: string) => void;
  onSave: (title: string, url: string) => void;
};

function BookmarkDialog({ editor, tree, onClose, onOpenFolder, onSave }: BookmarkDialogProps) {
  const node = editor.mode === "edit" ? editor.node : null;
  const isLink = editor.mode === "add-link" || !!node?.url;
  const parentId = editor.mode === "edit" ? (findBookmarkParent(tree, editor.node.id)?.parentId ?? null) : editor.parentId;
  const folders = parentId ? folderPath(tree, parentId) : [];
  const [title, setTitle] = useState(node?.title ?? "");
  const [url, setUrl] = useState(node?.url ?? "https://");
  const valid = title.trim().length > 0 && (!isLink || url.trim().length > 0);
  const heading = editor.mode === "add-folder" ? "New folder" : editor.mode === "add-link" ? "Add bookmark" : "Edit";

  return (
    <Dialog id="bookmark-dialog" title={heading} open onClose={onClose} panelClassName="max-w-md">
      <form
        id="bookmark-dialog-form"
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) {
            onSave(title.trim(), url.trim());
          }
        }}
      >
        <label id="bookmark-dialog-title-label" className="flex flex-col gap-1 text-xs text-zinc-400">
          Name
          <input
            id="bookmark-dialog-title"
            autoFocus
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            className="h-8 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100 outline-none focus:border-sky-500"
          />
        </label>
        {isLink ? (
          <label id="bookmark-dialog-url-label" className="flex flex-col gap-1 text-xs text-zinc-400">
            URL
            <input
              id="bookmark-dialog-url"
              value={url}
              spellCheck={false}
              onChange={(event) => setUrl(event.target.value)}
              className="h-8 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100 outline-none focus:border-sky-500"
            />
          </label>
        ) : null}
        {folders.length > 0 && parentId ? (
          <div id="bookmark-dialog-folder" className="flex items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2 py-1.5">
            <Folder id="bookmark-dialog-folder-icon" className="size-3.5 shrink-0 text-amber-400" aria-hidden />
            <FolderPath id="bookmark-dialog-path" folders={folders} onOpen={onOpenFolder} />
            <Button id="bookmark-dialog-open-folder" size="sm" variant="ghost" onClick={() => onOpenFolder(parentId)}>
              Open folder
            </Button>
          </div>
        ) : null}
        <div id="bookmark-dialog-actions" className="flex justify-end gap-2 pt-1">
          <Button id="bookmark-dialog-cancel" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id="bookmark-dialog-save" type="submit" variant="primary" disabled={!valid}>
            Save
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

type RenameDialogProps = {
  node: BookmarkNode;
  onClose: () => void;
  onSave: (title: string) => void;
};

function RenameDialog({ node, onClose, onSave }: RenameDialogProps) {
  const [title, setTitle] = useState(node.title);
  const inputRef = useRef<HTMLInputElement>(null);
  const labeling = node.separator;
  const valid = labeling || title.trim().length > 0;
  const heading = labeling ? (node.title.trim() ? "Edit divider label" : "Add divider label") : !node.url ? "Rename folder" : "Rename bookmark";

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  return (
    <Dialog id="bookmark-rename-dialog" title={heading} open onClose={onClose} panelClassName="max-w-md">
      <form
        id="bookmark-rename-dialog-form"
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid) {
            onSave(title.trim());
          }
        }}
      >
        <label id="bookmark-rename-dialog-name-label" className="flex flex-col gap-1 text-xs text-zinc-400">
          {labeling ? "Label" : "Name"}
          <input
            id="bookmark-rename-dialog-name"
            ref={inputRef}
            autoFocus
            value={title}
            placeholder={labeling ? "Optional" : undefined}
            onChange={(event) => setTitle(event.target.value)}
            className="h-8 rounded-md border border-zinc-700 bg-zinc-950 px-2 text-sm text-zinc-100 outline-none placeholder:text-zinc-600 focus:border-sky-500"
          />
        </label>
        {labeling ? (
          <p id="bookmark-rename-dialog-hint" className="text-xs text-zinc-500">
            The words sit in the middle of the line. Leave this blank for a plain divider.
          </p>
        ) : null}
        <div id="bookmark-rename-dialog-actions" className="flex justify-end gap-2 pt-1">
          <Button id="bookmark-rename-dialog-cancel" variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id="bookmark-rename-dialog-save" type="submit" variant="primary" disabled={!valid}>
            Save
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Cached site icon, or an empty src so the row does not request /favicon.ico. */
function cachedIcon(icons: Record<string, string>, url?: string | null) {
  const key = faviconKey(url);
  if (!key) {
    return "";
  }
  return icons[key] ?? "";
}

function withoutBookmark(report: BookmarkHealthReport, id: string): BookmarkHealthReport {
  return {
    ...report,
    duplicates: report.duplicates
      .map((group) => ({ ...group, bookmarks: group.bookmarks.filter((bookmark) => bookmark.id !== id) }))
      .filter((group) => group.bookmarks.length > 1),
    failed: report.failed.filter((link) => link.id !== id),
  };
}

function BookmarkHealthPanel({
  running,
  progress,
  report,
  onClose,
  onOpen,
  onDelete,
}: {
  running: boolean;
  progress: BookmarkHealthProgress | null;
  report: BookmarkHealthReport | null;
  onClose: () => void;
  onOpen: (url: string) => void;
  onDelete: (id: string) => void;
}) {
  const progressText = running && progress && progress.total > 0 ? `Checking ${Math.min(progress.done, progress.total)} of ${progress.total}` : running ? "Checking links" : "";
  return (
    <section id="bookmarks-page-health-panel" className="shrink-0 border-b border-zinc-800 px-3 py-3">
      <div id="bookmarks-page-health-heading" className="flex items-center justify-between text-xs font-medium text-zinc-300">
        {progressText || "Link check"}
        {report && !running ? (
          <Button id="bookmarks-page-health-close" size="xs" variant="ghost" onClick={onClose}>
            Close
          </Button>
        ) : null}
      </div>
      {report && report.duplicates.length === 0 && report.failed.length === 0 ? (
        <p id="bookmarks-page-health-clear" className="mt-2 text-xs text-zinc-500">
          No dead links or duplicates in {report.checked} checked links.
        </p>
      ) : null}
      {report && report.duplicates.length > 0 ? (
        <div id="bookmarks-page-health-duplicates" className="mt-3 flex flex-col gap-2">
          <h3 id="bookmarks-page-health-duplicates-title" className="text-xs uppercase tracking-wide text-zinc-500">
            Duplicates
          </h3>
          {report.duplicates.map((group) => (
            <div id={`bookmarks-health-dup-${group.bookmarks[0]?.id ?? "group"}`} key={group.url} className="rounded-md border border-zinc-800 px-2 py-2">
              <div id={`bookmarks-health-dup-${group.bookmarks[0]?.id ?? "group"}-url`} className="truncate text-xs text-zinc-400">
                {group.url}
              </div>
              {group.bookmarks.map((bookmark) => (
                <div id={`bookmarks-health-dup-row-${bookmark.id}`} key={bookmark.id} className="mt-1 flex items-center gap-2">
                  <button
                    id={`bookmarks-health-dup-open-${bookmark.id}`}
                    type="button"
                    className="min-w-0 flex-1 truncate text-left text-sm text-zinc-100 hover:underline"
                    onClick={() => onOpen(bookmark.url)}
                  >
                    {bookmark.title || bookmark.url}
                  </button>
                  <Button id={`bookmarks-health-dup-delete-${bookmark.id}`} size="xs" variant="ghost" onClick={() => onDelete(bookmark.id)}>
                    Delete
                  </Button>
                </div>
              ))}
            </div>
          ))}
        </div>
      ) : null}
      {report && report.failed.length > 0 ? (
        <div id="bookmarks-page-health-failed" className="mt-3 flex flex-col gap-2">
          <h3 id="bookmarks-page-health-failed-title" className="text-xs uppercase tracking-wide text-zinc-500">
            Could not open
          </h3>
          {report.failed.map((link) => (
            <div id={`bookmarks-health-fail-${link.id}`} key={link.id} className="flex items-center gap-2">
              <button
                id={`bookmarks-health-fail-open-${link.id}`}
                type="button"
                className="min-w-0 flex-1 truncate text-left text-sm text-zinc-100 hover:underline"
                onClick={() => onOpen(link.url)}
              >
                {link.title || link.url}
              </button>
              <span id={`bookmarks-health-fail-status-${link.id}`} className="shrink-0 text-xs text-zinc-500">
                {link.status === "blocked" ? "Blocked" : link.status === "dead" ? "Dead" : "Unreachable"} {link.detail}
              </span>
              <Button id={`bookmarks-health-fail-delete-${link.id}`} size="xs" variant="ghost" onClick={() => onDelete(link.id)}>
                Delete
              </Button>
            </div>
          ))}
        </div>
      ) : null}
    </section>
  );
}
