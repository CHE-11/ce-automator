/** Ignore the initial unmeasured header. Zero side and bottom bars are valid. */
export function insetKey(top: number, left: number, right: number, bottom: number) {
  if (top < 1) return null;
  return [top, left, right, bottom].map(Math.ceil).join(",");
}
