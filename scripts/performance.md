# Native performance benchmarks

Run these PowerShell commands from the repository root on Windows after **Run Dev** reports `passage: listening`. Leave the native window visible, finish any builds first and run one workload at a time. Use the same display, power mode and build for comparisons.

## Isolated guest

```powershell
./scripts/startup-bench.ps1 -Runs 10 -Tabs 0,5,25,50,100
./scripts/startup-bench.ps1 -Runs 1 -Tabs 5 -Exercise -Cycles 20
./scripts/startup-bench.ps1 -Runs 1 -Tabs 5 -Exercise -Inputs 100 -ObservePixels
```

The [startup script](startup-bench.ps1) launches debug guests one at a time with a temporary profile under `src-tauri/target/debug`. The debug workload uses the standard tab strip in an ephemeral profile. It does not test the minimal Guest shell. Port 1437 must be free. Use `-Port` for another guest port. Let the script close each guest. A changed dev process, a different guest PID or an unclosed guest stops the batch. Check the reported PID before closing a leftover window.

Each launch prints JSON. `readyMs` starts before launching the process and ends when polling observes a positioned page, the expected tab count, a selection and first contentful paint. It includes observation overhead. `pageFcpMs` uses the page's navigation clock. Native milestones use the Rust process clock. Avoid subtracting measurements from different clocks.

Zero tabs opens the default page. Positive counts use in-memory History entries with the last one selected. This exercises restoration and lazy page creation. It excludes reading a real session file, profile sync, extensions and normal Windows registration. These are fresh processes with potentially warm disk caches.

[Guest checks](../frontend/scripts/guest-checks.mjs) exercise workspaces, split views, sleep, window controls and popups. Layout previews send temporary settings events to the guest UI. `-Cycles` repeats creation, navigation, switching and closure. `-Inputs` alternates two loaded History tabs using Passage clicks and Enter presses and records selection and focus. With at least four inputs both input types run.

Optional `-ObservePixels` compiles the [Windows probe](guest-pixel.cs) with PowerShell Add-Type. Keep the guest unobscured and in front. The probe checks ownership and samples the centre point of the guest while test pages alternate red and blue. The reported interval runs from the webview's input event to detection of the incoming color. It includes polling and clock resolution error. `other_samples` counts readings classified as neither color. A zero count cannot rule out short flashes or gaps elsewhere on the screen. No screenshots are saved.

## Running dev profile

These commands create and close temporary History tabs in the running profile. Use a test profile with a single selected tab. Avoid interacting with the browser until cleanup finishes. Recent tabs and session metadata can change.

```powershell
./scripts/tab-switch-bench.ps1
./scripts/engine-bench.ps1 -Url ce://history -Tabs 5 -Switches 100 -IdleSeconds 5
```

[Tab switching](tab-switch-bench.ps1) times synthetic DOM input to React selection. [Engine measurements](engine-bench.ps1) include PowerShell, Passage and command completion. They also report native counts, summed working sets and CPU use for surviving process IDs. One fully occupied logical core is 100%. Shared memory can be counted multiple times.

## Windows measurements, December 17, 2026

Each batch below contains ten successful debug launches per row. Both batches already included startup and session optimizations. They illustrate run-to-run variability. There was no equivalent pre-change matrix, so the 30% and 40% startup goals remain unverified.

| Restored tabs | First batch median ready (ms) | Repeat median ready (ms) | Repeat maximum ready (ms) | Repeat median UI commits | Repeat median tab snapshots |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh | 5,575 | 3,726.5 | 4,406 | 35.5 | 31 |
| 5 | 5,038.5 | 3,567 | 3,833 | 35 | 43 |
| 25 | 6,140.5 | 3,745.5 | 4,363 | 37 | 40.5 |
| 50 | 4,940 | 2,849.5 | 3,030 | 32 | 33 |
| 100 | 5,107.5 | 3,002 | 3,127 | 28 | 32 |

Concurrent Guest work rebuilt the shared dev app after the 25-tab repeat. One partial 50-tab batch and one retry during a missing frontend import were excluded. The 50- and 100-tab repeats ran in fresh batches after the rebuild. At observed readiness the 100-tab runs had created at most three page views. The entry-size and release measurements below preceded those concurrent changes.

| Measurement | Earlier | Later |
| --- | ---: | ---: |
| Production entry JavaScript including module preloads, raw bytes | 2,329,888 | 690,022 |
| Five History tabs, 100 activation round trips, median / p95 | 355 / 563 ms | 240 / 569 ms |
| Synthetic mouse to selection, median / p95 | 62.45 / 128.6 ms | 31.9 / 59.4 ms |
| Synthetic keyboard to selection, median / p95 | 62.5 / 252.8 ms | 32.8 / 104.1 ms |

The final synthetic sample added 315 IPC calls and 320 commits without additional recorded long tasks or layout shifts. Command latency varied significantly, including a separate run at 92 / 210 ms. The final process-tree samples before, loaded and after cleanup were 2.09, 3.60 and 2.17 GB across 19, 24 and 19 processes. CPU was 86%, 108% and 80% of one logical core over five-second intervals. These short observations cannot establish long-term resource stability.

Two guest runs each focused the requested page on all 100 inputs. Neither sampled an intermediate color. The repeat reached exactly 50 ms p95, so the strict target of less than 50 ms was not consistently met. Website rendering, heavy profiles and monitors at different scales need separate tests.

| Guest workload | Selection median / p95 | Visible color change median / p95 |
| --- | ---: | ---: |
| Before concurrent Guest changes | 19.15 / 29.9 ms | 27 / 39 ms |
| After shared dev rebuild | 27.4 / 50 ms | 28 / 50 ms |

The second guest also completed 20 create, navigate, activate and close cycles. The test confirmed each closed webview disappeared. History and Reading popups took 138 and 240 ms to open, and History reopened in 71 ms. These are single samples including polling. A prior reopen timed out, so the script now waits for each popup to close before proceeding.

The optimized unsigned release guest had a responsive window at 1,320 ms and exited cleanly. This is one window observation. Passage is disabled in release builds. Ordinary launches can run Windows file-handler registration even with a temporary profile. The synthetic debug workload skips it.
