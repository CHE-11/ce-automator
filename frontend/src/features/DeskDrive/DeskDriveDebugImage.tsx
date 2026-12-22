import { useEffect, useRef, useState } from "react";
import { Maximize2, X } from "lucide-react";
import { deskDriveDebugImage } from "@/lib/browser-client";

function imageSource(data: string | null) {
  if (!data) return null;
  if (data.startsWith("/9j/")) return "data:image/jpeg;base64," + data;
  if (data.startsWith("iVBORw0KGgo")) return "data:image/png;base64," + data;
  return /^data:image\/(jpeg|png|webp);base64,/i.test(data) ? data : null;
}

export function DeskDriveDebugImage({ imageId, request }: { imageId: number; request: number }) {
  const id = "desk-drive-image-" + imageId;
  const preview = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [near, setNear] = useState(false);
  const [open, setOpen] = useState(false);
  const [fit, setFit] = useState(false);
  const [src, setSrc] = useState<string | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [failed, setFailed] = useState(false);
  const needed = near || open;
  const dimensions = size.width + " × " + size.height;

  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => setNear(entry.isIntersecting),
      { rootMargin: "300px" });
    observer.observe(preview.current!);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!needed) {
      setSrc(null);
      return;
    }
    let active = true;
    setFailed(false);
    void deskDriveDebugImage(imageId).then(data => {
      if (!active) return;
      const source = imageSource(data);
      setSrc(source);
      setFailed(!source);
    }).catch(() => { if (active) setFailed(true); });
    return () => { active = false; };
  }, [imageId, needed]);

  return <div id={id} ref={preview} className="px-3 pb-3">
    <button id={id + "-preview"} type="button" disabled={!src || !size.width || failed}
      aria-label={"Enlarge image sent with request " + request}
      className="group relative grid h-44 w-full place-items-center overflow-hidden rounded-lg border border-white/10 bg-black/40 text-xs text-zinc-400 enabled:cursor-zoom-in enabled:hover:border-indigo-400"
      onClick={() => {
        setFit(false);
        setOpen(true);
        dialog.current?.showModal();
      }}>
      {failed ? "Image unavailable" : src ? <>
        <img id={id + "-thumbnail"} src={src} alt="" className="absolute size-full object-contain"
          onError={() => setFailed(true)} onLoad={({ currentTarget: img }) =>
            setSize({ width: img.naturalWidth, height: img.naturalHeight })} />
        {!!size.width && <span id={id + "-dimensions"} className="absolute right-2 bottom-2 flex items-center gap-2 rounded-md bg-black/85 px-2 py-1 text-white">
          {dimensions} <Maximize2 size={14} aria-hidden />
        </span>}
      </> : "Loading image…"}
    </button>
    <dialog id={id + "-dialog"} ref={dialog} aria-labelledby={id + "-title"}
      className="m-auto h-[92dvh] w-[96vw] max-w-none overflow-hidden rounded-xl border border-zinc-700 bg-zinc-950 text-white shadow-xl backdrop:bg-black/80 open:flex open:flex-col"
      onClose={() => setOpen(false)} onClick={e => {
        if (e.target === e.currentTarget) e.currentTarget.close();
      }}>
      <header id={id + "-toolbar"} className="flex shrink-0 items-center gap-3 border-b border-white/10 px-4 py-2 text-sm">
        <h2 id={id + "-title"} className="min-w-0 flex-1 truncate">Request #{request} · {dimensions} px</h2>
        <button id={id + "-fit"} type="button" className="rounded-md border border-white/20 px-3 py-1 hover:bg-white/10"
          onClick={() => setFit(!fit)}>{fit ? "Actual size" : "Fit to window"}</button>
        <button id={id + "-close"} type="button" aria-label="Close image" className="rounded-md p-2 hover:bg-white/10"
          onClick={() => dialog.current?.close()}><X size={18} /></button>
      </header>
      <div id={id + "-viewport"} className="flex min-h-0 flex-1 overflow-auto bg-black">
        {open && src && <img id={id + "-full"} src={src} alt={"Image sent with request " + request}
          className={fit ? "m-auto max-h-full max-w-full object-contain" : "m-auto max-w-none shrink-0"}
          style={fit ? undefined : { width: size.width / window.devicePixelRatio, height: size.height / window.devicePixelRatio }} />}
      </div>
    </dialog>
  </div>;
}
