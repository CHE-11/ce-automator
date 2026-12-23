import { Monitor, LoaderCircle, AudioLines } from "lucide-react";
import { useRef, useState } from "react";
import { deskDrive } from "@/lib/browser-client";
import { useDeskDrive } from "@/lib/useDeskDrive";
import { cn } from "@/lib/cn";
import { focusRing } from "@/lib/focus-ring";

export function DeskDriveButton({ current }: { current: boolean }) {
  const {session:s, error} = useDeskDrive();
  const [openError, setOpenError] = useState("");
  const Icon = s.state==="starting" ? LoaderCircle : s.speaking ? AudioLines : Monitor;
  const opening = useRef(false);
  const label = s.id ? "Open DeskDrive settings" : "Launch DeskDrive and open settings";
  async function open() {
    if (opening.current) return;
    opening.current = true;
    try {
      setOpenError("");
      await deskDrive("settings");
      if (!(await deskDrive("status")).id) await deskDrive("start");
    } catch (reason) {
      setOpenError(String(reason));
    } finally {
      opening.current = false;
    }
  }
  return <button id="activity-deskdrive" type="button" aria-label={label} title={openError || error || label} aria-current={current ? "page" : undefined}
    onClick={() => void open()}
    className={cn("flex size-9 shrink-0 items-center justify-center rounded-lg text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100",focusRing,
      (current || !!s.id) && "bg-zinc-800 text-sky-300",s.state==="listening" && "text-emerald-400",
      (s.review || s.state==="paused") && "text-amber-300",(openError || error) && "text-red-400")}>
    <Icon id="activity-deskdrive-icon" aria-hidden className={cn("size-5",s.state==="starting" && "animate-spin",["listening","running","reviewing"].includes(s.state) && "motion-safe:animate-pulse")} />
  </button>;
}
