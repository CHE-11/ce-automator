# Run alongside Run Dev. Launch a separate debug guest with synthetic tabs.
# Results cover a new guest profile, excluding registration, tray and sync.
param(
    [ValidateRange(1, 20)][int]$Runs = 10,
    [ValidateSet(0, 5, 25, 50, 100)][int[]]$Tabs = @(0, 5, 25, 50, 100),
    [ValidateRange(1024, 65535)][int]$Port = 1437,
    [switch]$Exercise,
    [ValidateRange(0, 30)][int]$Cycles = 0,
    [ValidateRange(0, 200)][int]$Inputs = 0,
    [switch]$ObservePixels
)
$ErrorActionPreference = "Stop"
$devPort = if ($env:CE_PASSAGE_PORT) { [int]$env:CE_PASSAGE_PORT } else { 1434 }
if ($devPort -eq $Port) { throw "Choose a different port from the dev process" }
$dev = "http://127.0.0.1:$devPort/health"
$devStart = (Invoke-RestMethod $dev -TimeoutSec 5).startedAt
if (!$devStart) { throw "Run Dev must be ready before starting a guest workload" }
if ($ObservePixels -and !$Inputs) { throw "Use -Inputs with -ObservePixels" }
if ($ObservePixels -and !("GuestPixel" -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot "guest-pixel.cs")
}
if (($Cycles -or $Inputs) -and !$Exercise) { throw "Use -Exercise for navigation cycles or input tests" }
if ($Exercise -and ($Runs -ne 1 -or $Tabs.Count -ne 1 -or $Tabs[0] -ne 5)) {
    throw "Use -Runs 1 -Tabs 5 for the separate interaction checks"
}
$exe = (Resolve-Path (Join-Path $PSScriptRoot "../src-tauri/target/debug/ce-automator.exe")).Path
$base = "http://127.0.0.1:$Port"
$scratch = Join-Path (Split-Path $exe) ("startup-" + [guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $scratch

function Read-BenchmarkView([string]$Label, [string]$Expression, [int]$Timeout = 4) {
    $payload = @{ label = $Label; expression = $Expression; timeoutSeconds = $Timeout } | ConvertTo-Json -Compress
    $response = Invoke-RestMethod "$base/call/eval" -Method Post -ContentType "application/json" -Body $payload -TimeoutSec ($Timeout + 2)
    if ($response.ok) { return $response.result }
    if ($Timeout -gt 4) { throw $response.error }
}

function Test-GuestInputs([int]$Owner) {
    $targets = @(Read-BenchmarkView "ui" @'
(async () => {
  const api = await import("/src/lib/browser-client.ts");
  const state = await api.listTabs();
  const ids = state.tabs.filter(t => t.window === "main" && t.url === "ce://history").map(t => t.id);
  const active = state.windows.find(w => w.label === "main").activeId;
  const other = ids.find(id => id !== active);
  await api.activateTab(other);
  const start = performance.now();
  while (true) {
    const tab = (await api.listTabs()).tabs.find(t => t.id === other);
    if (tab?.loaded && !tab.loading) break;
    if (performance.now() - start > 6000) throw Error("Tab warmup timed out");
    await new Promise(resolve => setTimeout(resolve, 50));
  }
  await api.activateTab(active);
  return [other, active];
})()
'@ 10)
    if (!$targets[0] -or !$targets[1]) { throw "Need two loaded guest tabs" }
    $focused = 0
    $times = @()
    $presented = @()
    $otherSamples = 0
    if ($ObservePixels) {
        $colors = @("#e11b31","#1439de")
        for ($k = 0; $k -lt 2; $k++) {
            $null = Read-BenchmarkView "tab-$($targets[$k])" @"
(() => {
  const swatch = document.createElement('div');
  swatch.id = 'guest-swatch';
  swatch.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;background:$($colors[$k])';
  document.body.appendChild(swatch);
})()
"@ 8
        }
        Start-Sleep -Milliseconds 400
    }
    for ($i = 0; $i -lt $Inputs; $i++) {
        if ((Invoke-RestMethod "$base/health" -TimeoutSec 4).pid -ne $Owner) { throw "Guest was replaced" }
        $id = [int]$targets[$i % 2]
        $keyboard = $i % 4 -ge 2
        $eventName = if ($keyboard) { "keydown" } else { "mousedown" }
        $null = Read-BenchmarkView "ui" @"
(() => {
  const target = document.getElementById("tab-$id");
  if (!target || target.getAttribute("aria-selected") === "true") throw Error("Unexpected selection");
  if ("$eventName" === "keydown") target.focus();
  window.ceSelectedMs = null;
  target.addEventListener("$eventName", () => {
    window.ceInputEpoch = Date.now();
    const start = performance.now();
    const observer = new MutationObserver(() => {
      if (!document.querySelector('#tab-$id[aria-selected="true"]')) return;
      observer.disconnect();
      window.ceSelectedMs = performance.now() - start;
    });
    observer.observe(document.body, {subtree:true, childList:true, attributes:true, attributeFilter:["aria-selected"]});
  }, {once:true, capture:true});
})()
"@ 10
        if ($keyboard) {
            $tool = "press"
            $inputArgs = @{ label = "ui"; keys = "Enter" }
        } else {
            $tool = "click"
            $inputArgs = @{ label = "ui"; selector = "#tab-$id" }
        }
        if ($ObservePixels) { $probe = [GuestPixel]::Observe((Get-Process -Id $Owner).MainWindowHandle, ($i % 2)) }
        $response = Invoke-RestMethod "$base/call/$tool" -Method Post -Body ($inputArgs | ConvertTo-Json -Compress) -ContentType "application/json" -TimeoutSec 10
        if (!$response.ok) { throw $response.error }
        $elapsed = Read-BenchmarkView "ui" 'new Promise(resolve => { const start=performance.now(); function check(){ if(window.ceSelectedMs!=null || performance.now()-start>4000) resolve(window.ceSelectedMs); else setTimeout(check,10); } check(); })' 8
        if ($null -eq $elapsed) { throw "Guest $tool failed to select tab $id on input $i" }
        $times += [double]$elapsed
        if ($ObservePixels) {
            $observation = $probe.GetAwaiter().GetResult()
            $presented += $observation[0] - [long](Read-BenchmarkView "ui" "window.ceInputEpoch" 8)
            $otherSamples += $observation[1]
        }
        if (Read-BenchmarkView "tab-$id" 'document.hasFocus()' 8) { $focused++ }
    }
    $times = @($times | Sort-Object)
    $median = ($times[[math]::Floor(($Inputs - 1)/2)] + $times[[math]::Floor($Inputs/2)]) / 2
    Write-Host "Passage inputs=$Inputs focused=$focused selection_median_ms=$median p95_ms=$($times[[math]::Ceiling($Inputs * 0.95) - 1])"
    if ($ObservePixels) {
        $ordered = @($presented | Sort-Object)
        $median = ($ordered[[math]::Floor(($Inputs - 1)/2)] + $ordered[[math]::Floor($Inputs/2)]) / 2
        Write-Host "Guest centre pixel median_ms=$median p95_ms=$($ordered[[math]::Ceiling($Inputs * 0.95) - 1]) min_ms=$($ordered[0]) other_samples=$otherSamples"
        foreach ($target in $targets) {
            $null = Read-BenchmarkView "tab-$target" "document.getElementById('guest-swatch')?.remove()" 8
        }
    }
    $null = Read-BenchmarkView "ui" "import('/src/lib/browser-client.ts').then(api => api.activateTab($($targets[1])))" 8
}

function Measure-GuestLaunch([int]$Count) {
    if ((Invoke-RestMethod $dev -TimeoutSec 5).startedAt -ne $devStart) {
        throw "Run Dev was replaced during measurement"
    }
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $exe
    $start.Arguments = "--guest"
    $start.UseShellExecute = $false
    $start.EnvironmentVariables["CE_PASSAGE_PORT"] = "$Port"
    $start.EnvironmentVariables["CE_BENCH_TABS"] = "$Count"
    foreach ($key in @("TMP", "TEMP", "LOCALAPPDATA", "APPDATA")) {
        $start.EnvironmentVariables[$key] = $scratch
    }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $child = [Diagnostics.Process]::Start($start)
    try {
        while ($watch.Elapsed.TotalSeconds -lt 75) {
            if ($child.HasExited) { throw "Guest exited early. Check for another guest window." }
            Start-Sleep -Milliseconds 150
            try {
                $health = Invoke-RestMethod "$base/health" -TimeoutSec 2
            } catch { continue }
            if ($health.pid -ne $child.Id) { throw "Port $Port belongs to a different process" }
            $metrics = $health.performance
            if (!$metrics.restored -or !$metrics.page_positioned) { continue }
            $ui = Read-BenchmarkView "ui" '({ count: document.querySelectorAll("[data-tab-id]").length, active: document.querySelector("[data-tab-id][aria-selected=true]")?.dataset.tabId, commits: window.cePerformance?.commits })'
            if (!$ui.active -or $ui.count -ne [Math]::Max(1, $Count)) {
                if ($watch.Elapsed.TotalSeconds -gt 10 -and (Invoke-RestMethod $dev -TimeoutSec 4).startedAt -ne $devStart) {
                    throw "Run Dev was replaced before the UI mounted"
                }
                continue
            }
            $paint = Read-BenchmarkView "tab-$($ui.active)" 'performance.getEntriesByName("first-contentful-paint")[0]?.startTime || 0'
            if (!$paint) { continue }
            $sample = [pscustomobject]@{
                tabs = $Count
                readyMs = [int]$watch.Elapsed.TotalMilliseconds
                windowMs = [int]($metrics.window.first_us / 1000)
                restoredMs = [int]($metrics.restored.first_us / 1000)
                positionedMs = [int]($metrics.page_positioned.first_us / 1000)
                pageFcpMs = [int]$paint
                commits = $ui.commits
                snapshots = $metrics.snapshot.count
                views = $metrics.create_view.count
            }
            if ($Exercise) {
                if ($Inputs) { Test-GuestInputs $child.Id }
                $page = "tab-$($ui.active)"
                $original = Read-BenchmarkView $page @'
(() => {
  const field = document.createElement("textarea");
  field.id = "bench-form";
  field.rows = 2;
  field.value = "test\n".repeat(50);
  document.body.appendChild(field);
  field.scrollTop = 72;
  return [field.value.length, field.scrollTop, history.length];
})()
'@ 10
                $checks = Read-BenchmarkView "ui" "import('/scripts/guest-checks.mjs').then(m => m.exercise($Cycles))" 115
                if (!$checks -or !$checks.finalSelection) { throw "Guest checks did not finish" }
                Write-Host ($checks | ConvertTo-Json -Depth 5 -Compress)
                $after = Read-BenchmarkView $page '(() => {const field=document.getElementById("bench-form");return [field.value.length,field.scrollTop,history.length]})()' 10
                if ($original[1] -lt 1 -or ($original -join ",") -ne ($after -join ",")) {
                    throw "Form, scroll or history changed across activations"
                }
                Write-Host "Form, scroll and history preserved"
                $failures = @($checks.PSObject.Properties | Where-Object { $_.Value -is [string] })
                if ($failures.Count) {
                    throw "Guest interaction failures: $($failures.Name -join ', ')"
                }
            }
            return $sample
        }
        $diagnostic = Read-BenchmarkView "ui" '({state:document.readyState, children:document.getElementById("root")?.childElementCount, perf:window.cePerformance})'
        throw "Timed out waiting for $Count tabs. Last UI state: $($ui | ConvertTo-Json -Compress), diagnostic: $($diagnostic | ConvertTo-Json -Compress)"
    } finally {
        if (!$child.HasExited) {
            # A guest may have an auxiliary window. Never dismiss an unrelated
            # window or close any content outside the synthetic tab set.
            $child.Refresh()
            $null = $child.CloseMainWindow()
            if (!$child.WaitForExit(5000)) {
                $owner = Invoke-RestMethod "$base/health" -TimeoutSec 3
                if ($owner.pid -eq $child.Id) {
                    $remaining = (Invoke-RestMethod "$base/call/tabs" -Method Post -Body '{}' -ContentType "application/json" -TimeoutSec 4)
                    if ($remaining.ok -and $remaining.result.tabs.Count -eq 1 -and
                        $remaining.result.tabs[0].url -eq "ce://newtab") {
                        $child.Refresh()
                        $null = $child.CloseMainWindow()
                    }
                }
            }
            if (!$child.WaitForExit(15000)) {
                throw "Guest $($child.Id) is still open. No further launches attempted."
            }
        }
        $child.Dispose()
    }
}

foreach ($count in $Tabs) {
    $times = for ($i = 0; $i -lt $Runs; $i++) {
        $sample = Measure-GuestLaunch $count
        Write-Host ($sample | ConvertTo-Json -Compress)
        $sample.readyMs
    }
    $ordered = @($times | Sort-Object)
    $median = ($ordered[[math]::Floor(($Runs - 1)/2)] + $ordered[[math]::Floor($Runs/2)]) / 2
    Write-Output "guest tabs=$count samples=$Runs observed_ready_median_ms=$median"
}
