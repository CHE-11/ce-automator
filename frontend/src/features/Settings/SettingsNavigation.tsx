import { useEffect, useState } from "react";
import { PageNav, pageNavOutlineClass } from "@/components/PageShell";

type SettingsNavSection = {
  id: string;
  title: string;
};

export function SettingsNavigation({ sections, enabled, agentSetup }: {
  sections: readonly SettingsNavSection[];
  enabled: boolean;
  agentSetup: boolean;
}) {
  const [activeId, setActiveId] = useState<string | undefined>(sections[0]?.id);
  const visibleKey = sections.map((section) => section.id).join("|");
  const currentId = sections.some((section) => section.id === activeId) ? activeId : sections[0]?.id;
  const mainSections = sections
    .map((section) => section.id === "settings-ai" ? { ...section, title: "AI" } : section);

  useEffect(() => {
    if (!enabled) {
      return undefined;
    }
    const root = document.getElementById("settings-page-body");
    if (!root) {
      return undefined;
    }
    const ids = visibleKey.length > 0 ? visibleKey.split("|") : [];
    const nodes = ids
      .map((id) => document.getElementById(id))
      .filter((node): node is HTMLElement => node instanceof HTMLElement);
    if (nodes.length === 0) {
      return undefined;
    }
    let frame = 0;
    const pickActive = () => {
      const atBottom = root.scrollTop > 8 && root.scrollTop + root.clientHeight >= root.scrollHeight - 8;
      if (atBottom) {
        setActiveId(nodes[nodes.length - 1].id);
        return;
      }
      const rootTop = root.getBoundingClientRect().top;
      let passed: { id: string; top: number } | null = null;
      let next: { id: string; top: number } | null = null;
      for (const node of nodes) {
        const top = node.getBoundingClientRect().top - rootTop;
        if (top <= 32) {
          if (passed === null || top > passed.top) {
            passed = { id: node.id, top };
          }
        } else if (next === null || top < next.top) {
          next = { id: node.id, top };
        }
      }
      const best = passed ?? next;
      if (best) {
        setActiveId(best.id);
      }
    };
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(pickActive);
    };
    schedule();
    const observer = new IntersectionObserver(schedule, { root, threshold: 0 });
    for (const node of nodes) {
      observer.observe(node);
    }
    root.addEventListener("scroll", schedule, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      root.removeEventListener("scroll", schedule);
    };
  }, [enabled, visibleKey]);

  return (
    <PageNav id="settings-page" page="settings" activePage={agentSetup ? "agent-ai-settings" : "settings"} label="Settings" lockHorizontalScroll>
      {enabled && sections.length > 0 ? (
        <div id="settings-page-nav-outline" className="ml-3 flex flex-col gap-0.5 border-l border-zinc-800 pl-1">
          {mainSections.map((section) => (
            <button
              key={section.id}
              id={`settings-page-nav-outline-${section.id}`}
              type="button"
              title={section.title}
              aria-current={section.id === currentId ? "location" : undefined}
              className={pageNavOutlineClass(section.id === currentId)}
              onClick={() => document.getElementById(section.id)?.scrollIntoView({ behavior: "smooth", block: "start" })}
            >
              <span id={`settings-page-nav-outline-${section.id}-label`} className="min-w-0 flex-1 truncate">
                {section.title}
              </span>
            </button>
          ))}
        </div>
      ) : null}
    </PageNav>
  );
}
