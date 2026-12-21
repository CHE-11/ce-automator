import { useRef, useState, type FormEvent, type PointerEvent as ReactPointerEvent } from "react";
import { IconButton } from "@/components/IconButton";
import { openDownload, printDownload, createTab, pauseDownload, resumeDownload, cancelDownload, showDownloadInFolder, dragDownload, renameDownload } from "@/lib/browser-client";
import { downloadsIconClass, downloadsRowClass, downloadsTextClass } from "@/lib/chrome-metrics";
import { cn } from "@/lib/cn";
import { formatBytes, hostOf } from "@/lib/format";
import { relativeTime } from "@/lib/time";
import { useComputerName } from "@/lib/use-browser";
import { DownloadItem } from "@type/browser";
import {
  File,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideoCamera,
  Folder,
  Pause,
  Pencil,
  Play,
  Printer,
  RotateCw,
  X,
  type LucideIcon,
} from "lucide-react";


type DownloadRowProps = {
  item: DownloadItem;
  compact?: boolean;
  /** Finished files can be renamed in place. The popover turns this on. */
  renamable?: boolean;
};

const IMAGES = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "avif", "heic"]);
const VIDEOS = new Set(["mp4", "webm", "mkv", "mov", "avi", "m4v"]);
const AUDIO = new Set(["mp3", "wav", "flac", "ogg", "m4a", "aac"]);
const ARCHIVES = new Set(["zip", "rar", "7z", "tar", "gz", "bz2", "tgz"]);
const SHEETS = new Set(["xls", "xlsx", "csv", "ods"]);
const CODE = new Set(["js", "ts", "tsx", "jsx", "json", "html", "css", "rs", "py", "xml", "md", "txt", "log"]);
const PRINTABLE = new Set([
  "pdf",
  "html",
  "htm",
  "xhtml",
  "svg",
  "xml",
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
  "txt",
  "md",
  "markdown",
  "log",
  "csv",
  "json",
  "doc",
  "docx",
  "rtf",
  "odt",
  "xls",
  "xlsx",
  "ods",
  "ppt",
  "pptx",
  "odp",
]);

function extension(name: string) {
  return name.split(".").pop()?.toLowerCase() ?? "";
}

function failure(reason: unknown, fallback: string) {
  if (typeof reason === "string" && reason.trim()) {
    return reason;
  }
  if (reason instanceof Error && reason.message.trim()) {
    return reason.message;
  }
  return fallback;
}

/** Selects the name and leaves the extension unselected, the way Explorer does. */
function selectStem(input: HTMLInputElement) {
  const value = input.value;
  const dot = value.lastIndexOf(".");
  input.setSelectionRange(0, dot > 0 ? dot : value.length);
}

function fileType(name: string): { icon: LucideIcon; className: string } {
  const ext = extension(name);
  if (ext === "pdf") {
    return { icon: FileText, className: "text-red-500" };
  }
  if (IMAGES.has(ext)) {
    return { icon: FileImage, className: "text-sky-400" };
  }
  if (VIDEOS.has(ext)) {
    return { icon: FileVideoCamera, className: "text-violet-400" };
  }
  if (AUDIO.has(ext)) {
    return { icon: FileAudio, className: "text-amber-400" };
  }
  if (ARCHIVES.has(ext)) {
    return { icon: FileArchive, className: "text-yellow-500" };
  }
  if (SHEETS.has(ext)) {
    return { icon: FileSpreadsheet, className: "text-emerald-500" };
  }
  if (CODE.has(ext)) {
    return { icon: FileCode, className: "text-zinc-300" };
  }
  return { icon: File, className: "text-zinc-400" };
}

function savedOn(item: DownloadItem) {
  return item.computerName?.trim() ?? "";
}

/** A download can be opened or dragged only on the computer that saved it. */
function onThisComputer(item: DownloadItem, computer: string | null) {
  const saved = savedOn(item);
  if (!saved) {
    return false;
  }
  if (computer === null) {
    return true;
  }
  return saved.localeCompare(computer, undefined, { sensitivity: "accent" }) === 0;
}

function statusText(item: DownloadItem, compact: boolean, here: boolean) {
  const received = formatBytes(item.receivedBytes);
  const total = item.totalBytes ? formatBytes(item.totalBytes) : null;
  if (!here) {
    const where = savedOn(item) ? `On ${savedOn(item)}` : "Not on this computer";
    const size = total ?? received;
    return compact ? `${where} • ${size}` : `${where}, ${size}`;
  }
  if (here && item.missing && item.state === "completed") {
    return "No longer on disk";
  }
  switch (item.state) {
    case "inProgress":
      return total ? `${received} of ${total}` : `${received} so far`;
    case "paused":
      return total ? `Paused, ${received} of ${total}` : `Paused, ${received}`;
    case "completed":
      return compact
        ? `${total ?? received} • Done`
        : `${total ?? received}, ${relativeTime(new Date(item.finishedAt ?? item.startedAt).toISOString())}`;
    case "cancelled":
      return "Cancelled";
    case "interrupted":
      return item.canResume ? "Interrupted, can resume" : "Failed";
  }
}

export function DownloadRow({ item, compact, renamable }: DownloadRowProps) {
  const computer = useComputerName();
  const here = onThisComputer(item, computer);
  const domId = `download-${item.id}`;
  const running = here && (item.state === "inProgress" || item.state === "paused");
  const fraction = item.totalBytes ? Math.min(1, item.receivedBytes / item.totalBytes) : null;
  const completed = item.state === "completed" && here;
  const gone = completed && item.missing;
  const usable = completed && !gone;
  const canRename = Boolean(renamable && usable);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(item.fileName);
  const [renameError, setRenameError] = useState<string | null>(null);
  const [printing, setPrinting] = useState(false);
  const [printError, setPrintError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const dragging = useRef(false);
  const suppressClickUntil = useRef(0);
  const editingRef = useRef(false);
  const committing = useRef(false);
  const { icon: TypeIcon, className: typeClass } = fileType(item.fileName);
  const elsewhere = savedOn(item) ? `Saved on ${savedOn(item)}` : "Saved on another computer";
  let nameTitle = item.fileName;
  if (gone) {
    nameTitle = "No longer on disk";
  } else if (usable) {
    nameTitle = `Open ${item.fileName}`;
  } else if (!here) {
    nameTitle = elsewhere;
  }

  function closeRename() {
    editingRef.current = false;
    setEditing(false);
  }

  function beginRename() {
    editingRef.current = true;
    setDraft(item.fileName);
    setRenameError(null);
    setEditing(true);
  }

  function cancelRename() {
    closeRename();
    setRenameError(null);
    setDraft(item.fileName);
  }

  async function commitRename() {
    if (!editingRef.current || committing.current) {
      return;
    }
    const name = draft.trim();
    if (!name || name === item.fileName) {
      closeRename();
      setRenameError(null);
      return;
    }
    committing.current = true;
    try {
      await renameDownload(item.id, name);
      if (!editingRef.current) {
        return;
      }
      closeRename();
      setRenameError(null);
    } catch (reason: unknown) {
      if (editingRef.current) {
        setRenameError(failure(reason, "Could not rename the file."));
      }
    } finally {
      committing.current = false;
    }
  }

  function submitRename(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void commitRename();
  }

  function runDownloadAction(work: Promise<void>, fallback: string) {
    setActionError(null);
    void work.catch((reason: unknown) => setActionError(failure(reason, fallback)));
  }

  function printDownloaded() {
    if (!usable || printing) {
      return;
    }
    setPrintError(null);
    setPrinting(true);
    void printDownload(item.id)
      .catch((reason: unknown) => {
        setPrintError(failure(reason, "Couldn't print this file."));
      })
      .finally(() => setPrinting(false));
  }

  function openDownloaded() {
    if (!usable || editing || performance.now() < suppressClickUntil.current) {
      return;
    }
    void openDownload(item.id);
  }

  function beginFileDrag(event: ReactPointerEvent<HTMLDivElement>) {
    if (!usable || event.button !== 0) {
      return;
    }
    const target = event.target;
    if (target instanceof Element && target.closest(`#${domId}-actions, #${domId}-rename`)) {
      return;
    }
    const startX = event.clientX;
    const startY = event.clientY;
    const listeners = {
      move(ev: PointerEvent) {
        if (dragging.current) {
          return;
        }
        const dx = ev.clientX - startX;
        const dy = ev.clientY - startY;
        if (dx * dx + dy * dy < 16) {
          return;
        }
        listeners.stop();
        dragging.current = true;
        suppressClickUntil.current = Number.POSITIVE_INFINITY;
        void dragDownload(item.id).finally(() => {
          dragging.current = false;
          suppressClickUntil.current = performance.now() + 300;
        });
      },
      up() {
        listeners.stop();
      },
      stop() {
        window.removeEventListener("pointermove", listeners.move);
        window.removeEventListener("pointerup", listeners.up);
      },
    };
    window.addEventListener("pointermove", listeners.move);
    window.addEventListener("pointerup", listeners.up);
  }

  return (
    <div
      id={domId}
      className={cn(
        "group flex items-center gap-3 rounded-md hover:bg-zinc-800/70",
        compact ? downloadsRowClass : "px-3 py-2",
        usable && !editing && "cursor-grab",
        gone && "text-zinc-500",
        !here && "opacity-60",
        !compact && "border border-zinc-800 bg-zinc-900 py-3",
      )}
      aria-disabled={!here || gone}
      onPointerDown={usable && !editing ? beginFileDrag : undefined}
    >
      <TypeIcon id={`${domId}-icon`} className={cn("shrink-0", compact ? downloadsIconClass : "size-6", gone ? "text-zinc-600" : typeClass)} aria-hidden />
      <div id={`${domId}-body`} className="min-w-0 flex-1">
        {editing ? (
          <form id={`${domId}-rename`} onSubmit={submitRename}>
            <input
              id={`${domId}-rename-input`}
              autoFocus
              value={draft}
              aria-label="File name"
              spellCheck={false}
              className={cn(
                "h-7 w-full min-w-0 cursor-text rounded border border-sky-500 bg-zinc-950 px-1.5 text-zinc-100 outline-none",
                compact ? downloadsTextClass : "text-sm",
              )}
              onChange={(event) => setDraft(event.currentTarget.value)}
              onFocus={(event) => selectStem(event.currentTarget)}
              onBlur={() => void commitRename()}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  cancelRename();
                }
              }}
              onPointerDown={(event) => event.stopPropagation()}
            />
          </form>
        ) : (
          <button
            id={`${domId}-name`}
            type="button"
            disabled={!usable}
            title={nameTitle}
            style={usable ? { cursor: "pointer" } : undefined}
            className={cn(
              "block max-w-full truncate text-left",
              compact ? downloadsTextClass : "text-sm",
              usable ? "cursor-grab text-zinc-100 hover:underline" : "cursor-default text-zinc-500",
              !here && "cursor-not-allowed text-zinc-300",
              (item.state === "cancelled" || item.state === "interrupted") && "line-through decoration-zinc-500",
            )}
            onClick={openDownloaded}
            onKeyDown={(event) => {
              if (canRename && event.key === "F2") {
                event.preventDefault();
                beginRename();
              }
            }}
          >
            {item.fileName}
          </button>
        )}
        {!compact ? (
          <button
            id={`${domId}-url`}
            type="button"
            title={item.url}
            className={cn(
              "block max-w-full truncate text-left text-xs",
              gone ? "cursor-default text-zinc-600" : "cursor-pointer text-zinc-500 hover:text-sky-400",
            )}
            disabled={gone}
            onClick={() => void createTab(item.url)}
          >
            {hostOf(item.url)}
          </button>
        ) : null}
        <div id={`${domId}-status`} className={cn("truncate text-xs", gone ? "text-zinc-500" : "text-zinc-400")}>
          {statusText(item, compact ?? false, here)}
        </div>
        {renameError ? (
          <p id={`${domId}-rename-error`} title={renameError} className="truncate text-xs text-red-300">
            {renameError}
          </p>
        ) : null}
        {printError ? (
          <p id={`${domId}-print-error`} title={printError} className="truncate text-xs text-red-300">
            {printError}
          </p>
        ) : null}
        {actionError ? (
          <p id={`${domId}-action-error`} title={actionError} className="truncate text-xs text-red-300">
            {actionError}
          </p>
        ) : null}
        {running ? (
          <div id={`${domId}-progress`} className="mt-1 h-1 overflow-hidden rounded-full bg-zinc-800">
            <div
              id={`${domId}-progress-value`}
              className={cn(
                "h-full rounded-full bg-sky-500 transition-[width]",
                fraction === null && "w-1/3 animate-pulse",
                item.state === "paused" && "bg-zinc-500",
              )}
              style={fraction === null ? undefined : { width: `${fraction * 100}%` }}
            />
          </div>
        ) : null}
      </div>
      <div id={`${domId}-actions`} className="flex shrink-0 cursor-default items-center gap-0.5">
        {here && item.state === "inProgress" ? (
          <IconButton
            id={`${domId}-pause`}
            label="Pause"
            onClick={() => runDownloadAction(pauseDownload(item.id), "Could not pause this download.")}
          >
            <Pause id={`${domId}-pause-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {here && (item.state === "paused" || (item.state === "interrupted" && item.canResume)) ? (
          <IconButton
            id={`${domId}-resume`}
            label="Resume"
            onClick={() => runDownloadAction(resumeDownload(item.id), "Could not resume this download.")}
          >
            <Play id={`${domId}-resume-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {running ? (
          <IconButton
            id={`${domId}-cancel`}
            label="Cancel"
            onClick={() => runDownloadAction(cancelDownload(item.id), "Could not stop this download.")}
          >
            <X id={`${domId}-cancel-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {!here || item.state === "cancelled" || (item.state === "interrupted" && !item.canResume) ? (
          <IconButton id={`${domId}-retry`} label="Download again" onClick={() => void createTab(item.url, true)}>
            <RotateCw id={`${domId}-retry-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {(renamable && completed && !editing) ? (
          <IconButton id={`${domId}-rename-button`} label="Rename" disabled={gone} onClick={beginRename}>
            <Pencil id={`${domId}-rename-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {completed ? (
          <IconButton
            id={`${domId}-folder`}
            label="Show in folder"
            disabled={gone}
            onClick={() => void showDownloadInFolder(item.id)}
          >
            <Folder id={`${domId}-folder-icon`} aria-hidden />
          </IconButton>
        ) : null}
        {completed && !editing && PRINTABLE.has(extension(item.fileName)) ? (
          <IconButton id={`${domId}-print`} label="Print" disabled={gone || printing} onClick={printDownloaded}>
            <Printer id={`${domId}-print-icon`} aria-hidden />
          </IconButton>
        ) : null}
      </div>
    </div>
  );
}
