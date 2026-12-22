# ce-automator

ce-automator is a Windows desktop browser for building, recording and running browser automations. It uses Tauri 2 and WebView2. Work with tabs directly, use the Agent panel, or connect an MCP client.

## Start automating

- Open **Automations** to manage saved flows. **Record Flow** records actions in a tab for replay. **Extract data** turns page tables and lists into exportable datasets.
- Configure your AI provider in Settings before running Agent tasks.
- Use the DeskDrive monitor icon below Browser to [start DeskDrive](#deskdrive-on-windows) for voice and text control across Windows applications.
- To connect an external client, enable automation and the local MCP server in Settings. See [MCP setup and tools](mcp/MCP.md#settings-mcp-server-browser-automation).
- Open `ce://extensions` to enable built-in tools and choose their toolbar positions. Third-party extensions are disabled.
- Each window shows its own tabs. Use tab groups and pinned tabs to organize them.

## DeskDrive on Windows

DeskDrive runs inside CE Automator. The browser Agent has separate settings and tasks. Finish any active Agent desktop session before starting DeskDrive.

1. Open **Settings → Automation → Saved secrets**. Save a provider key under a name you recognize. Open **Settings → DeskDrive → Open DeskDrive settings** or visit `ce://desk-drive`. Under **Credentials**, select that name for the corresponding profile. Only the name belongs in settings. Never put credentials in routing text or endpoint URLs.
2. For Gemini Live, select a credential for **live**, set the live model to one available to your account, and keep the **brain** and **speech** routes at `live` and `passthrough`. For separate recognition, use `fast` with its own credential and `whisper` with a running OpenAI-compatible transcription endpoint. Select **Text only** to disable recording and playback.
3. Choose a microphone. **Test microphone** samples three seconds locally. **Play test tone** uses the default output. Select **Model audio**, a speech service or **Silent**. OpenAI speech requires a credential for **synthesis**.
4. Choose **Apply**, then **Check connections**. This validates selected profiles and checks TCP connectivity. Provider authentication and model availability are tested when you use the model. Restart the session to apply changes.
5. Click the DeskDrive monitor icon to open the settings tab and start the floating HUD. Clicking again focuses the tab and leaves the session running. Expand the floating bar to type commands or select another microphone. Review protected actions and choose **Confirm action** or **Reject**. Pause interrupts the current action. Use **Stop** on the HUD, press Escape twice or use Ctrl+Shift+S to end the session.

The selected models can receive screen captures, instructions, microphone audio and replies. Close sensitive windows before starting. Physical takeover can pause automation. Muting silences input while keeping the device open. Stop ends the session.

For local operation, use a running local model service such as Ollama, set the brain profile adapter to `ollama`, and supply its model name and endpoint. Optional local workers run separately. The preset endpoints are port 8080 for Whisper, 8765 for Dexter, 8000 for VLX and 8880 for local synthesis. Use `direct` for pointer control and `os` for verification without extra workers. The browser does not download weights or import standalone DeskDrive settings.

The [embedded DeskDrive source](src-tauri/crates/deskdrive) includes its licenses, [attribution](src-tauri/crates/deskdrive/NOTICE) and third-party notices.


## Running

```powershell
pnpm install
pnpm tauri dev
```

Run the commands above from the repository root with pnpm, Rust, the Visual Studio C++ build tools and WebView2 installed. The UI runs in the native Tauri window. If the window fails to appear, check the terminal for compilation errors and confirm that the Vite port is available.

## Rust build storage

Run the read-only report from the repository root. It measures the main build folders under `src-tauri/target`. Logical sizes can count hard links more than once. The default cutoff is seven days. To preview a shorter retention period, run the second command.

```powershell
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\scripts\rust-storage.ps1
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\scripts\rust-storage.ps1 -Days 3 -Prune -WhatIf
```

To permanently remove the eligible caches, review the preview, close ce-automator and wait for all Cargo and rustc processes to exit. Repeat the second command without `-WhatIf`. The script rescans at execution time and requires exclusive access to Cargo's debug lock files. If the checkout is synced, check how deletions propagate to other machines first.

Only recognized crate directories in `debug/incremental` qualify. The script keeps the two most recently modified directories per crate and any with changes inside the cutoff. Cargo regenerates missing caches on demand, so the next build of an affected variant may take longer. Dependencies, installers, release builds and browser profiles stay in place.

## MCP and Developer Tools

A dev build (`pnpm tauri dev`) starts Passage, a local MCP server that lets a coding agent inspect and drive the running app. Release builds never start it. It listens on `http://127.0.0.1:1434` (`CE_PASSAGE_PORT` overrides the port) and is ready when the app prints `passage: listening`. `GET /health` returns the process id, version, port and `startedAt`.

Use the adapter in `.ce-ade/mcp.json` or call Passage from PowerShell.

For MCP clients using a stdio command, use the adapter below (replace the path with the absolute path to this checkout). The dev build must be running; set `CE_PASSAGE_PORT` in the adapter's environment if the server uses a custom port.

```json
{
  "mcpServers": {
    "ce-automator": {
      "command": "node",
      "args": ["C:\\path\\to\\ce-automator\\mcp\\dev-server.mjs"]
    }
  }
}
```

The shell commands are:

```powershell
./scripts/passage.ps1 health
./scripts/passage.ps1 logs '{"stream":"console","limit":50}'
./scripts/passage.ps1 eval '{"label":"ui","expression":"document.title"}'
./scripts/passage.ps1 screenshot
```

`POST /call/<tool>` takes a JSON object of that tool's arguments. `POST /mcp` speaks MCP JSON-RPC (`initialize`, `tools/list`, `tools/call`).

After a Rust edit, `tauri dev` rebuilds and restarts the app. Call `health` again and wait until `startedAt` changes before testing. Frontend edits reload through Vite and leave Passage running.

See [Native performance benchmarks](scripts/performance.md) for guest launches, tab switching, visible page timing and process-tree measurements.

Webviews are addressed by label. `ui` is the React browser chrome. `tab-<id>` is a page. `popup-<window>-<n>` is a menu or panel. `webviews` lists them.

| Tool | What it does |
| --- | --- |
| `status` | Process id, start time, version, profile, data folders and windows |
| `webviews` | Every webview: kind, address, bounds and whether it is parked off screen |
| `tabs` | Tabs, groups and windows |
| `settings` | The active profile's settings |
| `logs` | Backend stdout and stderr, and frontend console errors and warnings. `sinceId` from the last result reads only newer lines. `stream` is `stdout`, `stderr` or `console` |
| `ipc` | Commands and events from the frontend. `failedOnly` keeps the ones that failed |
| `eval` | Run a JavaScript expression in a webview. Promises are awaited |
| `query` | Elements matching a CSS selector, with their box and optional computed styles |
| `click`, `type`, `press` | Real mouse and keyboard input. `type` can click a field first and press Enter |
| `invoke` | Call a Tauri command through the browser UI, the way the frontend does |
| `screenshot` | A PNG under `src-tauri/target/passage`. `mode` `screen` includes popups. `webview` captures one webview |
| `wait` | Wait until a selector appears or disappears, or until a new log line contains text |
| `reload`, `devtools` | Reload a webview, or open its DevTools |
| `clear` | Clear the log feed or the IPC feed |

Passage binds to `127.0.0.1` only. It has no token, so any local process can use it while a dev build is running. Requests that carry a browser `Origin` are refused, so a page loaded in the browser cannot call it.

Ctrl+Shift+F12, or **Toggle Debug HUD** in the browser menu, opens a window beside the browser. It shows the same IPC feed, logs, webview list and browser state that Passage reads. The menu item and the shortcut exist only in a dev build.

The MCP server in Settings is a different server. It ships in release builds, drives the user's tabs, and requires the bearer token shown on that page. Passage is only for working on ce-automator itself.


## Tabs

Every tab is its own WebView2 page view, so a crashed or heavy page stays in its own tab. Tabs can be dragged to reorder, pinned, duplicated and reopened after closing (Ctrl+Shift+T). Pinned tabs sit at the left edge, show only their icon and survive "Close other tabs".

On startup the browser restores the last session, pinned tabs first. Pinned tabs load in the background one at a time right after the window opens, and never sleep. Other restored tabs load the first time you select them. Settings can switch startup to the home page instead.

| Shortcut | Action |
| --- | --- |
| Ctrl+T / Ctrl+W | New tab / close tab |
| Ctrl+Shift+T | Reopen closed tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+1 to Ctrl+8, Ctrl+9 | Select tab, select last tab |
| Ctrl+L, Alt+D, F6 | Focus the address bar |
| Ctrl+R, F5 | Reload |
| Alt+Left / Alt+Right | Back / forward |
| Ctrl+D | Bookmark this page |
| Ctrl+Shift+B | Show or hide the bookmarks bar |
| Ctrl+J | Downloads |
| Ctrl+F | Find in page |
| Ctrl+= / Ctrl+- / Ctrl+0 | Zoom in / out / reset |
| F12 | Developer tools |
| Shift+click a link | Open it in a peek |
| Esc (in a peek) | Close the peek |
| [ / ] | Slow down or speed up a video on the page |

## Vertical tabs

Settings > Tabs (or the browser menu) moves the tabs into a sidebar left of the page. The sidebar can be collapsed to icons with the button at its bottom, and dragged wider or narrower from its right edge.

## Tab groups

Right-click a tab and choose **Add to new group**. A group gets a color and an optional name. Click the group's label to collapse it into one chip. Hover a collapsed chip to see its tabs and pick one. Right-click the label to rename it, change its color, add a tab, ungroup it or close it. Links opened from a grouped tab join the group.

## Split view

The split button in the toolbar, or **Split with current tab** in a tab's right-click menu, shows two tabs side by side. Drag the divider to resize them, or double-click it to make both sides equal. Click into either side to make it the active tab. Selecting another tab leaves split view, and selecting either half again brings it back.

## Peek

Shift+click a link, or choose **Open link in peek** from its right-click menu, to open it in a card over the current tab. Esc, the close button, or a click on the tab behind closes it. **Open as tab** and **Open in split view** keep the page. Settings > Tabs can turn Shift+click peeks off.

## Sleeping tabs and muting

Tabs that stay in the background for 30 minutes go to sleep: the page is suspended and wakes when you select it. Sleeping tabs are dimmed and show a moon. Tabs playing sound, the tabs on screen, and sites in the never-sleep list stay awake. Settings > Tabs changes the delay or turns sleep off.

A speaker icon on a tab shows it is playing sound. Click it to mute or unmute the tab. Settings > Tabs can mute every tab that is not on screen.

## Bookmarks

The star in the address bar adds or edits a bookmark. Bookmarks live in a **Bookmarks bar** folder and an **Other bookmarks** folder. `ce://bookmarks` manages folders and imports or exports the Netscape HTML format that Chrome, Edge and Firefox use.

## Media

The page-capture menu saves a PNG of the whole page or the visible area. **Region** lets you drag a rectangle. **Edit** opens `ce://capture-editor` with that image: pen, arrow, rectangle, text, and blur.

**Record tab**, **Record area**, and **Record window** write a GIF, about 8 frames a second, for up to 15 seconds. The long side stays at 1280 pixels. Record window includes the tab strip of this browser and leaves other apps out. There is no MP4 file.

**Media on this page** in Page Capture shows media from the current tab.

**Save HTML** writes one file and inlines styles the page can read. **Save Markdown** writes the title, article text, links, and image addresses. **Copy text from image** uses Windows OCR on the visible page or a dragged region and copies the words. If Windows has no OCR language pack, the menu says so.

## Downloads

Downloads go to your Downloads folder, or to a folder you choose in settings. An existing file is never overwritten: the new file gets a ` (1)` suffix. The toolbar button shows progress. Downloads can be paused, resumed, cancelled, opened and shown in Explorer. `ce://downloads` keeps the history.

**Accelerate large downloads** is on by default. A file of 8 MB or more is fetched in 4 pieces when the server accepts ranges, using the cookies of the tab that started it. Smaller files, and servers that do not accept ranges, stay on the single download. Pause, resume, and cancel work for both. An accelerated file that was still running when the browser quit can be resumed from the shelf.

**File name** in Settings > Downloads is empty by default, which keeps the name the site suggested. `{site}-{date}-{name}` builds a name from the host (without `www`), the date (`YYYY-MM-DD`), and the file stem. `{ext}` is the extension. The extension is kept when the template does not mention it. "Ask where to save" offers that name in the dialog.


## Page control

The sliders button in the toolbar changes how the current site behaves. A rule for a site also covers its subdomains, and it is remembered in `site-controls.json`.

- **Allow copy, paste and selection** turns those back on, including the right-click menu, on sites that block them.
- **Clean page** hides sticky bars, cookie notices and subscribe popups.
- **Force dark mode** inverts the page, with brightness and contrast sliders. Photos stay as they are.
- **Video speed** applies to every video and audio element. `[` and `]` change it while you watch.
- **User agent**, **block JavaScript**, **block images** and **block fonts** take effect on the next load of that site.
- **Pick an element to hide** outlines elements as you move the pointer. Click one to hide it on that site from then on. Esc cancels.
- **Auto-refresh** reloads that tab on an interval. **Notify when the page changes** puts a dot on the tab when the text differs.
- **Site scripts** opens `ce://scripts`, where CSS and JavaScript can be saved for one site or for every site. `styles.css` still styles the browser itself.

## Productivity


The address bar accepts keywords. `gh react` or `!yt cats` searches GitHub or YouTube. The built-in keywords are `gh`, `yt`, `w` and `r`. Add your own under Settings > Search. A keyword's address uses `%s` for the query.

The address bar also answers `2*(3+4)`, `10 km to mi` and `32 f to c`. `10 usd to eur` uses the day's exchange rates when the computer is online. Enter on an answer leaves it in the address bar.

`ce://shortcuts` lists every shortcut. Record captures the next key, and a second key within one second makes a chord. Reset one row, or reset all.

## Privacy

Settings > Privacy holds three switches. **Strip tracking parameters** is on by default and removes `utm_*`, `fbclid`, `gclid` and similar from addresses and from links you copy. **Fingerprint shield** adds a little noise to canvas, WebGL and audio reads; each site gets the same noise until the browser exits. **HTTPS-only** loads `http` pages over `https`. Localhost stays on `http`, and a site can be excepted from the page-controls menu or from the list in settings.

The page-controls menu also sets the **referrer** for the current site: browser default, never send, site only, or same site only.

**Network log** in that menu lists the recent requests for the tab, with status codes. It is kept in memory only.

`ce://permissions` lists camera, microphone, location and notification requests. Revoke blocks the next request from that site.

A tab group can use a **container**. The container has its own cookies, logins and cache, in `%LOCALAPPDATA%\com.ce.automator\containers\<id>`. Extensions stay on the default profile. Changing a group's container loads its pages again.

An **ephemeral tab** is InPrivate. Right-click the new-tab button, or use the tab menu or the browser menu. It is not saved and it is left out of history. Ephemeral tabs share one private session, which is dropped when the last one closes.

## Developer tools


Page controls can size the active page as a phone (390×844), a tablet (768×1024), or a laptop (1280×800). The page is centered. A split view is set aside until the device size is turned off. The choice lasts for that window.

The tab menu and the browser menu can open the current site in Chrome, Firefox, or Edge when that browser is installed. `ce://` pages stay here.

`ce://storage` lists the cookies and localStorage of the site in the tab. You can add and delete them. localStorage needs that site to be loaded.

Page errors, unhandled rejections, and `console.error` put a count on the tab. It clears when the tab navigates and is not kept in the session. **Color and font** in page controls follows the pointer and copies the element's color, background, and font. Esc cancels.

## Customization

Drag pinned tools to reorder them. Right-click a tool to change its placement.

**Site accent** in Settings > Appearance is on by default. The active tab and the address bar take a tint from the site's theme color, or from its favicon when the page has no theme color. Other tabs for that site show a thin edge in the same color.

## System

**Install site** in the tab menu adds a Start menu shortcut for that website. Opening it shows one window, with the site's name and icon, and Windows can give it a separate taskbar button.

Ctrl+Alt+Space restores the browser and focuses the address bar. Change it under Settings > System. The shortcut is read when the browser starts.

A finished download shows a Windows toast. Activating it opens the file. A site can raise a toast only after its notification permission is allow.

ce-automator registers for `http`, `https`, and HTML files. **Make default** opens Windows settings so you can confirm. A website address on the command line opens in the running window.

The tray icon lists recent tabs, Show, Quick search, and Quit. Clicking it shows the window.

**Battery saver** is on by default. On battery, background tabs sleep after a few seconds and the visible page stays near 30 frames a second. Plugged in, the normal sleep delay returns.


## Internal Pages

These addresses open inside the browser. Type one in the address bar, or open it from a menu.
- `ce://newtab` is a new tab. Ctrl+T and the browser menu open it, and the address bar takes focus.
- `ce://bookmarks` manages bookmark folders. It imports and exports the Netscape HTML format that Chrome, Edge and Firefox use.
- `ce://history` lists pages you have opened. You can search it, remove one entry, or clear it.
- `ce://downloads` keeps the download history. Items can be paused, resumed, cancelled, opened and shown in Explorer.
- `ce://settings` is the browser settings. A link such as `ce://settings?focus=settings-profiles` opens a section.
- `ce://extensions` manages built-in tools and toolbar placement.
- `ce://scripts` saves CSS and JavaScript for one site or for every site. `styles.css` still styles the browser itself.
- `ce://shortcuts` lists every shortcut. Record captures the next key, and a second key within one second makes a chord.
- `ce://permissions` lists camera, microphone, location and notification requests. Revoke blocks the next request from that site.
- `ce://storage` lists the cookies and localStorage of the site in the tab. You can add and delete them. `ce://storage?tab=<id>` opens a chosen tab's site.
- `ce://capture-editor` edits a page capture: pen, arrow, rectangle, text and blur.
- `ce://agent` opens the agent interface.
- `ce://automations` manages flows and datasets.
- `ce://whats-new` shows the release notes for the version that is running. A newer version opens it once after an update.


## Data

Each profile keeps its settings, session, bookmarks, downloads and history as JSON files in its own folder. The folder is named after the profile. The first profile is named "Default". The root folder is the sync folder when one is selected, otherwise `%APPDATA%\com.ce.automator`.

- Root folder (the selected sync folder or `%APPDATA%\com.ce.automator`)
  - profiles.json
  - Default
    - bookmarks.json
    - downloads.json
    - history.json
    - session.json
    - settings.json
    - containers.json
    - permissions.json
    - site-controls.json
    - styles.css
  - Profile 2
    - bookmarks.json
    - downloads.json
    - history.json
    - session.json
    - settings.json
    - containers.json
    - permissions.json
    - site-controls.json
    - styles.css

Cookies, logins and the WebView2 profile stay in `%LOCALAPPDATA%\com.ce.automator` on each computer. Data written by an older build (default profile files loose in the root, other profiles under `profiles\<id>`, or a `ce-automator` folder in the sync folder) moves into this layout the next time the browser starts.


