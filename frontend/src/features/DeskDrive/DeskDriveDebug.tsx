import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DeskDriveDebugFeed } from "@type/browser";
import { copyText, deskDriveDebug, deskDriveDebugAudio } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { deskDriveDebugMarkdown } from "@/lib/deskDriveDebugMarkdown";
import { DeskDriveDebugImage } from "./DeskDriveDebugImage";

const button = "rounded-md border border-white/10 px-3 py-1.5 hover:bg-white/10 disabled:opacity-40";

function EventBody({ id, text, stream }: { id: string; text: string; stream: boolean }) {
  const body = useRef<HTMLPreElement>(null);
  const follow = useRef(true);
  useLayoutEffect(() => {
    const element = body.current;
    if (element && stream && follow.current) element.scrollTop = element.scrollHeight;
  }, [stream, text]);
  return <pre id={id} ref={body} onScroll={({ currentTarget: el }) => {
    follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 5;
  }} className="max-h-80 select-text overflow-auto p-3 text-xs leading-5 whitespace-pre-wrap break-all">{text}</pre>;
}

export function DeskDriveDebug() {
  const [feed, setFeed] = useState<DeskDriveDebugFeed | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [all, setAll] = useState(false);

  function accept(next: DeskDriveDebugFeed | null) {
    if (next) setFeed(old => old && old.revision >= next.revision ? old : next);
  }

  useEffect(() => {
    let disposed = false;
    let timer: number;
    let revision: number | undefined;
    // Keep the selected row mounted while new events rotate out of the feed.
    const viewingImage = () => document.querySelector("dialog[id^='desk-drive-image-'][open]");
    async function poll() {
      try {
        if (!document.hidden && !viewingImage()) {
          const next = await deskDriveDebug("read", revision);
          if (disposed) return;
          if (!viewingImage()) {
            revision = next?.revision ?? revision;
            accept(next);
          }
        }
      } catch (reason) {
        if (!disposed) setError(String(reason));
      }
      if (!disposed) timer = window.setTimeout(poll, 300);
    }
    void poll();
    return () => { disposed = true; clearTimeout(timer); };
  }, []);

  async function change(action: "start" | "stop" | "clear") {
    setBusy(true);
    setError("");
    try { accept(await deskDriveDebug(action)); }
    catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }

  const rows = feed?.rows.filter(row => all || /^(You|Request|Provider response|Assistant|Transcript.*|.*Error|Tool|Pointer|Vision|Queued|Delivered|Connection|Recovery|Context|Result|Targeting|Target|Stale|Validation|Input dispatch|Verification|Outcome|Action|Sent image|Voice|Speech input)$/i.test(row.kind));
  return <>
    <div id="desk-drive-debug-controls" className="flex flex-wrap items-center gap-2">
      <span id="desk-drive-debug-status" className={feed?.enabled ? "text-emerald-400" : "text-zinc-400"}>
        {!feed ? "Connecting…" : feed.enabled ? "Live" : "Stopped"}
      </span>
      <button id="desk-drive-debug-toggle" className={button} disabled={!feed || busy}
        onClick={() => void change(feed?.enabled ? "stop" : "start")}>
        {feed?.enabled ? "Stop capture" : "Start capture"}
      </button>
      <button id="desk-drive-debug-clear" className={button} disabled={!feed?.rows.length || busy}
        onClick={() => void change("clear")}>Clear</button>
      <label id="desk-drive-debug-filter" className="ml-auto flex items-center gap-2">
        <input id="desk-drive-debug-all" type="checkbox" checked={all} onChange={e => setAll(e.target.checked)} />
        All events
      </label>
    </div>
    <p id="desk-drive-debug-note" className="text-xs leading-5 text-zinc-400">
      Capture stays on when you leave this page until you stop it or exit the app.
      Text, images and voice input sent to models may contain private data. The latest 100 events appear newest first.
      Copied Markdown includes selected text and media details only. Shift-click a checkbox to select a range.
    </p>
    {error && <p id="desk-drive-debug-error" role="alert" className="text-red-300">{error}</p>}
    {feed && !rows?.length && <p id="desk-drive-debug-empty" className="py-6 text-center text-zinc-400">
      {feed.enabled ? "Waiting for DeskDrive activity…" : "Start capture, then send a command in a DeskDrive session."}
    </p>}
    {!!rows?.length && <DebugEvents rows={rows} copy={copyText} />}
  </>;
}

export function DebugEvents({ rows, copy }: {
  rows: DeskDriveDebugFeed["rows"];
  copy: (markdown: string) => Promise<void>;
}) {
  const [selected, setSelected] = useState<{ id: number; version: number } | null>(null);
  const [checked, setChecked] = useState(new Set<number>());
  const anchor = useRef<number | null>(null);
  const [copying, setCopying] = useState(false);
  const [message, setMessage] = useState("");
  const selection = rows.filter(row => checked.has(row.id));

  useEffect(() => {
    const visible = new Set(rows.map(row => row.id));
    if (anchor.current !== null && !visible.has(anchor.current)) anchor.current = null;
    setChecked(old => old.size === selection.length ? old : new Set(selection.map(row => row.id)));
  }, [rows]);

  function toggle(index: number, value: boolean, shift: boolean) {
    const from = shift ? rows.findIndex(row => row.id === anchor.current) : -1;
    const start = from === -1 ? index : from;
    const next = new Set(checked);
    for (let i = Math.min(start, index); i <= Math.max(start, index); i++) {
      if (value) next.add(rows[i].id);
      else next.delete(rows[i].id);
    }
    anchor.current = rows[index].id;
    setChecked(next);
    setMessage("");
  }

  async function copySelection() {
    setCopying(true);
    setMessage("");
    try {
      await copy(deskDriveDebugMarkdown(selection));
      setMessage(`Copied ${selection.length} ${selection.length === 1 ? "event" : "events"}`);
    } catch {
      setMessage("Could not copy. Try again.");
    } finally {
      setCopying(false);
    }
  }

  return <>
    <div id="desk-drive-debug-selection" className="sticky top-0 z-10 flex flex-wrap items-center gap-3 rounded-lg border border-zinc-700 bg-zinc-900 p-2 text-xs shadow-md">
      <button id="desk-drive-debug-select-all" type="button" className={button} onClick={() => {
        anchor.current = null;
        setChecked(new Set(selection.length === rows.length ? [] : rows.map(row => row.id)));
        setMessage("");
      }}>{selection.length === rows.length ? "Deselect all" : "Select all"}</button>
      <span id="desk-drive-debug-count" className="tabular-nums">{selection.length} of {rows.length} selected</span>
      <span id="desk-drive-debug-copy-status" role="status">{message}</span>
      <button id="desk-drive-debug-copy" type="button" className="ml-auto rounded-md bg-[#675dcc] px-3 py-1.5 font-medium text-white hover:bg-[#786ee0] disabled:opacity-50"
        disabled={!selection.length || copying} onClick={() => void copySelection()}>Copy as Markdown</button>
    </div>
    {rows.map((row, index) => {
      const id = "desk-drive-debug-" + row.id;
      const active = checked.has(row.id);
      return <article id={id} key={row.id} className={cn("min-w-0 overflow-hidden rounded-lg border bg-zinc-950", active ? "border-[#928aff]" : "border-zinc-800")}>
        <header id={id + "-header"} className={cn("flex flex-wrap items-center gap-2 border-b border-zinc-800 px-3 py-2 text-xs text-zinc-400", active && "bg-[#675dcc]/15")}>
          <input id={id + "-select"} type="checkbox" checked={active} aria-label={`Select ${row.kind} event ${row.id}`}
            className="size-4 cursor-pointer accent-[#928aff]"
            onChange={event => toggle(index, event.target.checked, (event.nativeEvent as MouseEvent).shiftKey)} />
          <strong id={id + "-kind"} className={row.kind === "Request" ? "text-[#b2b1ff]" : "text-emerald-300"}>{row.kind}</strong>
          {row.turn > 0 && <span id={id + "-turn"}>Turn {row.turn}</span>}
          {row.observation > 0 && <span id={id + "-frame"}>Frame {row.observation}{row.bounds && ` · ${row.bounds.width}×${row.bounds.height}`}</span>}
          {row.request > 0 && <span id={id + "-request"}>#{row.request}</span>}
          <span id={id + "-model"} className="truncate">{row.model}</span>
          <span id={id + "-time"} className="ml-auto tabular-nums">+{(row.at / 1000).toFixed(2)}s</span>
        </header>
        <EventBody id={id + "-body"} stream={row.kind === "Provider response" || row.kind === "Assistant"}
          text={row.text + (row.elapsed !== null ? " · " + row.elapsed + " ms" : "")} />
        {row.audioMs != null ? <div id={id + "-audio"} className="flex flex-wrap items-center gap-3 px-3 pb-3">
          <button id={id + "-play"} className={button} onClick={() => setSelected(old => ({ id: row.id, version: (old?.version ?? 0) + 1 }))}>
            {selected?.id === row.id ? "Reload audio" : "Play audio"} · {(row.audioMs / 1000).toFixed(1)}s
          </button>
          {selected?.id === row.id && <AudioPlayer key={selected.version} audioId={row.id} />}
        </div> : (row.kind === "Voice" || row.kind === "Speech input") &&
          <p id={id + "-expired"} className="px-3 pb-3 text-xs text-zinc-400">Audio no longer available</p>}
        {row.hasImage ? <DeskDriveDebugImage imageId={row.id} request={row.request} /> :
          row.kind === "Sent image" && <p id={id + "-expired"} className="px-3 pb-3 text-xs text-zinc-400">Image no longer available</p>}
      </article>;
    })}
  </>;
}

function AudioPlayer({ audioId }: { audioId: number }) {
  const player = useRef<HTMLAudioElement>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    const audio = player.current!;
    let disposed = false;
    void deskDriveDebugAudio(audioId).then(data => {
      if (disposed) return;
      if (!data) return setError("Audio no longer available");
      audio.src = "data:audio/wav;base64," + data;
      return audio.play();
    }).catch(reason => {
      if (!disposed) setError(String(reason));
    });
    return () => {
      disposed = true;
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    };
  }, [audioId]);
  return <>
    <audio id="desk-drive-debug-player" ref={player} controls className="h-9 max-w-full" />
    {error && <span id="desk-drive-debug-playback-error" role="alert" className="text-xs text-red-300">{error}</span>}
  </>;
}
