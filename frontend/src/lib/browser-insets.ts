/** Ignore the initial unmeasured header. Zero side and bottom bars are valid. */
export function insetKey(top: number, left: number, right: number, bottom: number) {
  if (top < 1) return null;
  return [top, left, right, bottom].map(Math.ceil).join(",");
}

// Store only dimensions. Real settings and extension availability always win.
const toolbarKey = "ce-automator-top-toolbar-height";

export function readToolbarHeight() {
  try {
    const value = Number(localStorage.getItem(toolbarKey));
    return value > 0 && value <= 256 ? value : 0;
  } catch {
    return 0;
  }
}

export function rememberToolbarHeight(height: number) {
  try {
    localStorage.setItem(toolbarKey, String(height));
  } catch {
    // Storage can be unavailable in a temporary profile.
  }
}
