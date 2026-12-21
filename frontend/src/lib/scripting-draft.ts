import { currentWindowLabel, toggleScriptingPanel } from "./browser-client";

// A panel can already be mounted or still be loading when it opens.
function draftKey() {
  return `ce-scripting-import:${currentWindowLabel()}`;
}

export async function openScriptDraft(source: string) {
  const key = draftKey();
  localStorage.setItem(key, source);
  try {
    await toggleScriptingPanel(true);
  } catch (error) {
    if (localStorage.getItem(key) === source) localStorage.removeItem(key);
    throw error;
  }
}

export function receiveScriptDraft(accept: (source: string) => void) {
  const key = draftKey();
  const read = () => {
    const source = localStorage.getItem(key);
    if (source === null) return;
    localStorage.removeItem(key);
    accept(source);
  };
  const changed = (event: StorageEvent) => {
    if (event.key === key) read();
  };
  window.addEventListener("storage", changed);
  read();
  return () => window.removeEventListener("storage", changed);
}
