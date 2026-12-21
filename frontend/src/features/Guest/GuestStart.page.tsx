import { useEffect } from "react";
import { HatGlasses } from "lucide-react";

export function GuestStartPage() {
  useEffect(() => {
    document.title = "New tab";
    if (location.hash !== "#/newtab") location.replace("#/newtab");
  }, []);
  return (
    <main id="guest-start" className="flex h-full flex-col items-center justify-center gap-4 bg-zinc-950 px-8 text-center text-zinc-100">
      <HatGlasses id="guest-start-icon" className="size-14 text-violet-400" />
      <h1 id="guest-start-title" className="text-2xl font-semibold">Browsing as Guest</h1>
      <p id="guest-start-detail" className="max-w-sm text-sm leading-6 text-zinc-400">
        Closing Guest clears this session. Files you download stay on this computer.
      </p>
    </main>
  );
}
