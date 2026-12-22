import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DeskDriveDebugFeed } from "@type/browser";
import { deskDriveDebug } from "@/lib/browser-client";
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

  const rows = feed?.rows.filter(row => all || /^(You|Request|Provider response|Assistant|Transcript.*|.*Error|Tool|Vision|Sent image)$/i.test(row.kind));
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
      Text and images sent to models may contain private data. The latest 100 events appear newest first.
      Images stay in memory until cleared or evicted. Audio is excluded.
    </p>
    {error && <p id="desk-drive-debug-error" role="alert" className="text-red-300">{error}</p>}
    {feed && !rows?.length && <p id="desk-drive-debug-empty" className="py-6 text-center text-zinc-400">
      {feed.enabled ? "Waiting for DeskDrive activity…" : "Start capture, then send a command in a DeskDrive session."}
    </p>}
    {rows?.map(row => {
      const id = "desk-drive-debug-" + row.id;
      return <article id={id} key={row.id} className="min-w-0 overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950">
        <header id={id + "-header"} className="flex flex-wrap gap-2 border-b border-zinc-800 px-3 py-2 text-xs text-zinc-400">
          <strong id={id + "-kind"} className={row.kind === "Request" ? "text-[#b2b1ff]" : "text-emerald-300"}>{row.kind}</strong>
          {row.request > 0 && <span id={id + "-request"}>#{row.request}</span>}
          <span id={id + "-model"} className="truncate">{row.model}</span>
          <span id={id + "-time"} className="ml-auto tabular-nums">+{(row.at / 1000).toFixed(2)}s</span>
        </header>
        <EventBody id={id + "-body"} stream={row.kind === "Provider response" || row.kind === "Assistant"}
          text={row.text + (row.elapsed !== null ? " · " + row.elapsed + " ms" : "")} />
        {row.hasImage ? <DeskDriveDebugImage imageId={row.id} request={row.request} /> :
          row.kind === "Sent image" && <p id={id + "-expired"} className="px-3 pb-3 text-xs text-zinc-400">Image no longer available</p>}
      </article>;
    })}
  </>;
}
