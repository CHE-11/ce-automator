import { useEffect, useState, type CSSProperties } from "react";
import { Bookmark, Database, Download, Globe, History, ImageDown, Paintbrush, PartyPopper, Puzzle, Settings, Sparkles, Workflow } from "lucide-react";
import { cn } from "../lib/cn";
import { faviconFor } from "../lib/format";

const INTERNAL_ICONS: Record<string, typeof Globe> = {
  "ce://bookmarks": Bookmark,
  "ce://downloads": Download,
  "ce://history": History,
  "ce://extensions": Puzzle,
  "ce://settings": Settings,
  "ce://agent-ai-settings": Settings,
  "ce://styles": Paintbrush,
  "ce://newtab": Sparkles,
  "ce://capture-editor": ImageDown,
  "ce://storage": Database,
  "ce://whats-new": PartyPopper,
  "ce://automations": Workflow,
};

type FavIconProps = {
  id: string;
  url: string;
  src?: string | null;
  className?: string;
  style?: CSSProperties;
};

export function FavIcon({ id, url, src, className, style }: FavIconProps) {
  const candidate = src ?? faviconFor(url);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [candidate]);

  const Internal = INTERNAL_ICONS[url.split(/[?#]/, 1)[0]];
  if (Internal) {
    return <Internal id={id} className={cn("size-4 shrink-0 text-sky-400", className)} style={style} aria-hidden />;
  }
  if (!candidate || failed) {
    return <Globe id={id} className={cn("size-4 shrink-0 text-zinc-400", className)} style={style} aria-hidden />;
  }
  return (
    <img
      id={id}
      src={candidate}
      alt=""
      draggable={false}
      className={cn("size-4 shrink-0 rounded-sm object-contain", className)}
      style={style}
      onError={() => setFailed(true)}
    />
  );
}
