import { useEffect, useState } from "react";

const key = "ce.pageNav.collapsed";

export function usePageNavCollapsed() {
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem(key) === "true");

  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === key || event.key === null) setCollapsed(event.newValue === "true");
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);

  function toggle() {
    localStorage.setItem(key, String(!collapsed));
    setCollapsed(!collapsed);
  }

  return [collapsed, toggle] as const;
}
