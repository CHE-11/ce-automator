// Only called behind import.meta.env.DEV guards. Passage reads this per webview.
const metrics = { commits: 0, ipc: 0, longTasks: 0, blockedMs: 0, shifts: 0, shiftScore: 0 };

export function startPerformanceTracking() {
  Object.assign(window, { cePerformance: metrics });
  performance.mark("ce-bootstrap");
  for (const type of ["longtask", "layout-shift"]) {
    if (!PerformanceObserver.supportedEntryTypes.includes(type)) continue;
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        if (type === "longtask") {
          metrics.longTasks++;
          metrics.blockedMs += Math.max(0, entry.duration - 50);
        } else if ("hadRecentInput" in entry && !entry.hadRecentInput && "value" in entry) {
          metrics.shifts++;
          metrics.shiftScore += Number(entry.value);
        }
      }
    }).observe({ type, buffered: true });
  }
}

export function recordCommit() {
  if (++metrics.commits === 1) {
    performance.mark("ce-first-commit");
    requestAnimationFrame(() => requestAnimationFrame(() => performance.mark("ce-after-frame")));
  }
}

export function recordIpc() {
  metrics.ipc++;
}
