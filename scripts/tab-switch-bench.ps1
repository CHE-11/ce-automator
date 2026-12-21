# Run only in a foreground dev UI. Measures selection in the React chrome,
# not the composited page surface. Keep Passage transport outside the timer.
param([ValidateRange(2, 200)][int]$Switches = 100)
$ErrorActionPreference = "Stop"
$passage = Join-Path $PSScriptRoot "passage.ps1"
$expression = @'
(async () => {
  const client = await import("/src/lib/browser-client.ts");
  const before = await client.listTabs();
  const original = before.windows.find(w => w.label === "main")?.activeId;
  if (!original || document.hidden || before.selectedIds.length > 1) {
    throw Error("Show the main browser window with one tab selected");
  }
  const tabs = [];
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  const wait = async check => {
    const deadline = performance.now() + 10000;
    while (!await check()) {
      if (performance.now() >= deadline) throw Error("Timed out waiting for tab");
      await sleep(10);
    }
  };
  const samples = { mouse: [], keyboard: [] };
  const metrics = () => ({ ...window.cePerformance });
  try {
    for (let i = 0; i < 2; i++) {
      const id = await client.createTab("ce://history", true);
      if (before.tabs.some(t => t.id === id) || tabs.includes(id)) throw Error("Reused tab");
      tabs.push(id);
    }
    await wait(async () => {
      const state = await client.listTabs();
      return tabs.every(id => state.tabs.some(t => t.id === id && t.loaded && !t.loading));
    });
    for (const id of tabs) await client.activateTab(id);
    const selected = id => document.querySelector('#tab-' + id + '[aria-selected="true"]');
    await wait(() => selected(tabs[1]));
    const initial = metrics();
    for (let i = 0; i < SWITCHES; i++) {
      const id = tabs[i % 2];
      const tab = document.getElementById("tab-" + id);
      if (!tab || !selected(tabs[1 - i % 2])) throw Error("Selection interrupted");
      const keyboard = i % 4 >= 2;
      const input = keyboard ? new KeyboardEvent("keydown", { key: "Enter", bubbles: true })
        : new MouseEvent("mousedown", { button: 0, bubbles: true });
      const start = performance.now();
      await new Promise((resolve, reject) => {
        const observer = new MutationObserver(() => {
          if (!selected(id)) return;
          observer.disconnect();
          clearTimeout(timer);
          resolve();
        });
        const timer = setTimeout(() => {
          observer.disconnect();
          reject(Error("Selection timeout at " + i + ", connected=" + tab.isConnected +
            ", selected=" + document.querySelector('[data-tab-id][aria-selected="true"]')?.id));
        }, 6000);
        observer.observe(document.body, {
          childList: true, subtree: true, attributes: true, attributeFilter: ["aria-selected"],
        });
        tab.dispatchEvent(input);
      });
      samples[keyboard ? "keyboard" : "mouse"].push(performance.now() - start);
      await sleep(50);
    }
    const result = { initial, final: metrics() };
    for (const [name, times] of Object.entries(samples)) {
      if (!times.length) continue;
      times.sort((a, b) => a - b);
      const mid = Math.floor(times.length / 2);
      result[name] = {
        count: times.length,
        medianMs: (times[mid] + times[Math.floor((times.length - 1) / 2)]) / 2,
        p95Ms: times[Math.ceil(times.length * 0.95) - 1],
      };
    }
    return result;
  } finally {
    try {
      const state = await client.listTabs();
      if (state.tabs.some(t => t.id === original) &&
          tabs.includes(state.windows.find(w => w.label === "main")?.activeId)) {
        await client.activateTab(original);
      }
    } finally {
      for (const id of tabs) await client.closeTab(id);
    }
  }
})()
'@
$body = @{ label = "ui"; expression = $expression.Replace('SWITCHES', "$Switches"); timeoutSeconds = 110 } | ConvertTo-Json -Compress
$response = & $passage eval $body | ConvertFrom-Json
if (!$response.ok) { throw $response.error }
$response.result | ConvertTo-Json -Depth 6
