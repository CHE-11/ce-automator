import { useLayoutEffect, useReducer, useRef } from "react";
import { flushSync } from "react-dom";
import type { TabGroup, TabInfo, SplitView } from "@type/browser";
import { markTabTransition, refreshTabUnderPointer } from "./tab-pointer";

type TabLayoutSource = {
  tabs: TabInfo[];
  groups: TabGroup[];
  split: SplitView | null;
};

/** What decides where tabs sit. A title or favicon change is not a layout change. */
function layoutKey(snapshot: TabLayoutSource) {
  const tabs = snapshot.tabs.map((tab) => `${tab.id}:${tab.pinned ? "p" : ""}${tab.groupId ?? ""}`).join(",");
  const groups = snapshot.groups.map((group) => `${group.id}${group.collapsed ? "c" : ""}`).join(",");
  const split = snapshot.split ? `${snapshot.split.left}|${snapshot.split.right}` : "";
  return `${tabs};${groups};${split}`;
}

export function motionAllowed() {
  return (
    typeof document.startViewTransition === "function" &&
    document.visibilityState === "visible" &&
    !window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** How many tabs in `before` are absent from `after`. */
function removedTabCount(before: TabLayoutSource, after: TabLayoutSource) {
  const ids = new Set(after.tabs.map((tab) => tab.id));
  let removed = 0;
  for (const tab of before.tabs) {
    if (!ids.has(tab.id)) {
      removed += 1;
    }
  }
  return removed;
}

function bulkClose(before: TabLayoutSource, after: TabLayoutSource) {
  return removedTabCount(before, after) > 1;
}

/**
 * Animates tabs opening, closing, moving and groups collapsing with a view transition. While a
 * layout change is waiting for its transition the previous snapshot is returned, so the browser
 * can capture the old positions first. `paused` turns motion off, for example during a drag.
 * A mass close skips the transition and lands on the remaining tabs in one step.
 */
export function useTabMotion<T extends TabLayoutSource>(snapshot: T, paused: boolean): T {
  const key = layoutKey(snapshot);
  const shown = useRef({ key, snapshot });
  const latest = useRef(snapshot);
  const pending = useRef(false);
  const motion = useRef(0);
  const playing = useRef<ViewTransition | null>(null);
  const [, rerender] = useReducer((count: number) => count + 1, 0);
  latest.current = snapshot;
  const changed = key !== shown.current.key;
  const bulk = changed && bulkClose(shown.current.snapshot, snapshot);
  const animate = changed && !bulk && (pending.current || (!paused && motionAllowed()));

  useLayoutEffect(() => {
    if (!changed) {
      shown.current = { key, snapshot };
      return;
    }
    if (!animate) {
      if (bulk) {
        playing.current?.skipTransition();
        playing.current = null;
        pending.current = false;
        motion.current += 1;
        markTabTransition(false);
      }
      shown.current = { key, snapshot };
      refreshTabUnderPointer();
      return;
    }
    if (pending.current) {
      return;
    }
    pending.current = true;
    const ticket = ++motion.current;
    const before = shown.current.snapshot;
    markTabTransition(true);
    let transition!: ViewTransition;
    transition = document.startViewTransition(() => {
      flushSync(() => {
        pending.current = false;
        const next = latest.current;
        shown.current = { key: layoutKey(next), snapshot: next };
        rerender();
        // Events that arrived before the capture are one update. More than one tab
        // leaving means the strip should settle immediately instead of crossfading.
        if (ticket === motion.current && bulkClose(before, next)) {
          transition.skipTransition();
        }
      });
      // Capture the close button on the tab that now sits under the pointer,
      // before the slide starts, so it is visible when the tab arrives.
      flushSync(() => {
        refreshTabUnderPointer();
      });
    });
    playing.current = transition;
    void transition.finished.finally(() => {
      if (playing.current === transition) {
        playing.current = null;
      }
      if (ticket !== motion.current) {
        return;
      }
      markTabTransition(false);
      refreshTabUnderPointer();
    });
  });

  return animate ? shown.current.snapshot : snapshot;
}
