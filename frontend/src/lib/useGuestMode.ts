import { useEffect, useState } from "react";
import { profileMode } from "./browser-client";

// A webview belongs to one process for its lifetime. Never flash profile UI while resolving it.
const mode = profileMode().then(profile => profile.ephemeral && profile.minimal);

export function useGuestMode() {
  const [guest, setGuest] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    void mode.then(value => {
      if (live) setGuest(value);
    }).catch(error => {
      console.error("Could not identify browser profile", error);
      if (live) setGuest(true);
    });
    return () => { live = false; };
  }, []);
  return guest;
}
