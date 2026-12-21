/** Snapshots are immutable. Any new or changed field must invalidate a row. */
export function sameFields<T extends object>(a: T, b: T) {
  if (a === b) return true;
  const keys = Object.keys(a) as (keyof T)[];
  return keys.length === Object.keys(b).length &&
    keys.every((key) => Object.hasOwn(b, key) && Object.is(a[key], b[key]));
}
