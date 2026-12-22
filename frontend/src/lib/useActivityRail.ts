import { useRef, useState, type DragEvent } from "react";
import { useStoredState } from "./use-stored-state";

const defaults = ["agent", "browser", "deskdrive", "steps-recorder", "spacer", "settings"] as const;
type Item = typeof defaults[number];

function validOrder(value: unknown): value is readonly Item[] {
  if (!Array.isArray(value)) return false;
  const legacy = value.indexOf("deskdive");
  if (legacy !== -1) value[legacy] = "deskdrive";
  return value.length === defaults.length && defaults.every(id => value.includes(id));
}

// The flexible spacer has a midpoint too, so either end remains reachable when empty.
function insertionIndex({ currentTarget, clientY }: DragEvent<HTMLElement>) {
  const children = Array.from(currentTarget.children);
  const index = children.findIndex(child => {
    const rect = child.getBoundingClientRect();
    return clientY < rect.top + rect.height / 2;
  });
  return index === -1 ? children.length : index;
}

export function useActivityRail() {
  const [order, setOrder] = useStoredState<readonly Item[]>("activity-rail-order", defaults, validOrder);
  const dragged = useRef<Item | null>(null);
  const [marker, setMarker] = useState<number | null>(null);

  function reset() {
    dragged.current = null;
    setMarker(null);
  }

  const railProps = {
    onDragOver(event: DragEvent<HTMLElement>) {
      if (!dragged.current) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      setMarker(insertionIndex(event));
    },
    onDragLeave(event: DragEvent<HTMLElement>) {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setMarker(null);
    },
    onDrop(event: DragEvent<HTMLElement>) {
      const item = dragged.current;
      if (!item) return;
      event.preventDefault();
      const index = insertionIndex(event);
      const next = order.filter(id => id !== item);
      next.splice(index > order.indexOf(item) ? index - 1 : index, 0, item);
      setOrder(next);
      reset();
    },
    onDragEnd: reset,
  };

  function dragProps(id: Item) {
    return {
      draggable: true,
      onDragStart(event: DragEvent) {
        dragged.current = id;
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("application/x-activity-rail", id);
      },
    };
  }

  return { order, marker, railProps, dragProps };
}
