
import { memo, useLayoutEffect, useRef, type RefObject, type ComponentProps } from "react";
import { openTabMenu, closeTabOrSelection } from "@/lib/tab-actions";
import { groupNotificationTitle, groupProblemTitle, useHeavyTabs } from "@/lib/tab-alert";
import { useTabDrag } from "@/lib/tab-drag";
import { sameFields } from "@/lib/tab-render";
import { TabRow } from "@/lib/tab-rows";
import { WindowTabsState } from "@/lib/use-browser";
import { TabGroupChip } from "./TabGroupChip";
import { TabItem } from "./TabItem";

type TabRowsViewProps = {
  snapshot: WindowTabsState;
  rows: TabRow[];
  orientation: "horizontal" | "vertical";
  /** Icons only, for the collapsed vertical sidebar. Pinned tabs are always icons. */
  compact: boolean;
  drag: ReturnType<typeof useTabDrag>;
};

/** Group chips and tabs in strip order, for the horizontal strip or the vertical sidebar. */
export function TabRowsView({ snapshot, rows, orientation, compact, drag }: TabRowsViewProps) {
  const dragRef = useRef(drag);
  useLayoutEffect(() => {
    dragRef.current = drag;
  }, [drag]);
  const selected = new Set(snapshot.selectedIds);
  const lastIndex = snapshot.tabs.length - 1;
  const heavy = useHeavyTabs();

  return (
    <>
      {rows.map((row) => {
        if (row.kind === "group") {
          return (
            <TabGroupChip
              key={`group-${row.group.id}`}
              group={row.group}
              tabs={row.tabs}
              orientation={orientation}
              compact={compact}
              alert={row.group.collapsed ? groupProblemTitle(row.tabs, heavy, snapshot.activeId) : null}
              notification={row.group.collapsed ? groupNotificationTitle(row.tabs, snapshot.activeId) : null}
            />
          );
        }
        const { tab, index } = row;
        const drop =
          drag.dropIndex === index && drag.dragging !== tab.id
            ? "before"
            : drag.dropIndex === index + 1 && index === lastIndex
              ? "after"
              : null;
        return (
          <TabRowItem
            key={tab.id}
            tab={tab}
            active={tab.id === snapshot.activeId}
            selected={selected.has(tab.id)}
            grouped={selected.size > 1 && selected.has(tab.id)}
            orientation={orientation}
            compact={compact || tab.pinned}
            groupColor={row.group?.color ?? null}
            heavy={heavy.get(tab.id) ?? null}
            split={row.split}
            drop={drop}
            dragRef={dragRef}
            index={index}
          />
        );
      })}
    </>
  );
}

type RowProps = Omit<ComponentProps<typeof TabItem>, `on${string}`> & {
  index: number;
  dragRef: RefObject<TabRowsViewProps["drag"]>;
};

const TabRowItem = memo(function TabRowItem({ dragRef, index, ...props }: RowProps) {
  const { tab, grouped } = props;
  return (
    <TabItem
      {...props}
      onContextMenu={(event) => openTabMenu(event, tab, grouped)}
      onClose={() => closeTabOrSelection(tab.id, grouped)}
      onDragStart={() => dragRef.current.start(tab.id)}
      onDrag={(event) => dragRef.current.track(event)}
      onDragEnd={(event) => dragRef.current.end(event)}
      onDragOver={(event) => dragRef.current.over(event, index)}
    />
  );
}, ({ tab, heavy, ...rest }, { tab: next, heavy: nextHeavy, ...other }) =>
  sameFields(rest, other) && sameFields(tab, next) &&
  (heavy === nextHeavy || !!(heavy && nextHeavy && sameFields(heavy, nextHeavy))));
