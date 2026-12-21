# ce-automator MCP commands

ce-automator has two local MCP servers. **Passage** is a developer server for inspecting the running app; it starts only with `pnpm tauri dev`. The **Settings MCP server** lets MCP clients use the browser's tabs in development and release builds. Their tools, ports, and access rules differ.

## Passage (development)

Start the app with `pnpm tauri dev` and wait for `passage: listening`. Passage listens at `http://127.0.0.1:1434/mcp` by default; set `CE_PASSAGE_PORT` to change the port. `GET /health` reports the process ID, version, port, and `startedAt`. After a Rust rebuild, check that `startedAt` changes before calling tools again.

An MCP client can connect directly to that HTTP URL. A client that needs a stdio command can use the adapter in this directory (replace the path with the absolute path to your checkout):

```json
{
  "mcpServers": {
    "ce-passage": {
      "command": "node",
      "args": ["C:\\path\\to\\ce-automator\\mcp\\dev-server.mjs"]
    }
  }
}
```

Set `CE_PASSAGE_PORT` in the adapter's environment when using a different port. The adapter forwards JSON-RPC messages to `/mcp`; it does not start the app.

For direct shell calls, `scripts/passage.ps1` sends `POST /call/<tool>` with a JSON argument object. `health` uses `GET /health` instead:

```powershell
./scripts/passage.ps1 health
./scripts/passage.ps1 webviews
./scripts/passage.ps1 logs '{"stream":"console","limit":50}'
./scripts/passage.ps1 query '{"label":"ui","selector":"button","limit":10}'
./scripts/passage.ps1 eval '{"label":"ui","expression":"document.title"}'
./scripts/passage.ps1 screenshot '{"mode":"screen"}'
```

Most webview tools default `label` to `ui` (the React browser chrome). Use `webviews` to find labels: `tab-<id>` is a page and `popup-<window>-<n>` is a popup. `screenshot` uses `webview` rather than `label` when capturing one webview. Tool names and argument keys are case sensitive.

### Passage tool reference

| Tool | Arguments | Result or action |
| --- | --- | --- |
| `status` | None | Process, profile, data paths, windows, and screenshot directory. |
| `webviews` | None | Webview labels, kinds, addresses, bounds, and visibility. |
| `tabs` | None | Tabs, groups and windows. |
| `settings` | None | Active profile settings. Treat the result as sensitive. |
| `logs` | `sinceId`, `stream` (`stdout`, `stderr`, `console`), `area`, `contains`, `limit` | Filtered backend and frontend log lines, plus `nextId`. Default limit: 200. Pass `nextId` as the next call's `sinceId` for new lines. |
| `ipc` | `sinceId`, `name`, `webview`, `failedOnly`, `limit` | Filtered frontend command and event records, plus `nextId`. Default limit: 100. |
| `eval` | **`expression`**, `label`, `timeoutSeconds` | Runs JavaScript in a webview and returns its JSON value; awaits promises. |
| `query` | **`selector`**, `label`, `styles`, `html`, `limit` | Matches CSS elements and returns their text, CSS pixel boxes, and visibility. `styles` is an array of computed CSS property names; `html` includes truncated `outerHTML`. Default limit: 20. |
| `click` | `label`, `selector` or `x` and `y`, `button`, `double` | Real mouse click on the first matching element or at CSS pixel coordinates. `button`: `left`, `right`, or `middle`. |
| `type` | **`text`**, `label`, `selector`, `clear`, `submit` | Types with real key input. A selector clicks the field first; `clear` defaults to true; `submit` presses Enter. |
| `press` | **`keys`**, `label` | Presses a key or chord such as `Enter`, `Escape`, or `Control+L`. |
| `invoke` | **`command`**, `args`, `label`, `timeoutSeconds` | Calls a Tauri command from a webview, as the frontend does. `args` uses camelCase keys; the call appears in `ipc`. |
| `screenshot` | `webview`, `window`, `mode` (`window` or `screen`) | Saves a PNG under `src-tauri/target/passage`. `screen` includes popups; `webview` captures only the named view. |
| `reload` | `label` | Reloads a webview. |
| `devtools` | `label` | Opens DevTools for a webview. |
| `wait` | `label`, `selector`, `gone`, `log`, `sinceId`, `timeoutSeconds` | Waits for a CSS selector to appear or disappear, or for a new log line containing `log`. Default timeout: 10 seconds. |
| `clear` | **`target`** (`logs` or `ipc`) | Clears the selected diagnostic feed. |

**Bold arguments are required.** Optional arguments can be omitted. For MCP clients, the same tools are exposed through `initialize`, `tools/list`, and `tools/call` at `/mcp`; `resources/list` and `prompts/list` return empty lists. Passage binds to loopback and has no bearer token, so other local processes can access it while the dev build runs. Requests with a browser `Origin` are refused.

## Settings MCP server (browser automation)

In ce-automator Settings, enable automation and **Local MCP server**. The default URL is `http://127.0.0.1:17345/mcp`; the port is configurable. Copy **Client setup** from Settings into your MCP client's configuration. It includes the current URL and `Authorization: Bearer <token>` header. The token is stored per profile; **New token** invalidates existing client configurations. This server is available in release builds and operates on the user's real tabs.

Unless stated otherwise, `tabId` is optional and selects the session's last tab or the active tab. Get IDs with `list_tabs`. Call `snapshot` for element refs before using interaction tools; take another snapshot after the page changes. Actions appear in the agent panel, and sensitive actions may require user approval.

| Tool | Main arguments | Purpose |
| --- | --- | --- |
| `list_tabs` | None | List tab IDs, titles, URLs, and active/loading state. |
| `open_tab` | **`url`**, `background` | Open a URL or search in the MCP tab group; returns its tab ID. |
| `close_tab` | **`tabId`** | Close a tab opened by this MCP server. |
| `navigate` | **`url`**, `tabId` | Load a URL or search in a tab. |
| `back` | `tabId` | Go back one page. |
| `snapshot` | `tabId` | Read page title, headings, and interactive elements with refs. |
| `screenshot` | `tabId`, `marks`, `width` | Return a JPEG; `marks` labels snapshot refs. Default maximum width: 1280 pixels. |
| `read_markdown` | `tabId` | Read the page's main content as Markdown. |
| `read_text` | `tabId`, `links` | Read visible text, optionally with link URLs. |
| `click` | `tabId`, `ref` or `x` and `y`, `button`, `double` | Click an element or CSS pixel point. |
| `drag` | `tabId`, `fromRef` or `x`/`y`, `toRef` or `toX`/`toY` | Drag between elements or points. |
| `answer_dialog` | `tabId`, `accept`, `text` | Accept or dismiss an open JavaScript dialog; `text` answers a prompt. |
| `type` | **`text`**, `tabId`, `ref`, `clear`, `submit` | Type into a ref or the focused field. `{{secret:name}}` inserts a saved secret. |
| `press` | **`keys`**, `tabId` | Press a key or chord. |
| `hover` | **`ref`**, `tabId` | Move the pointer over an element. |
| `scroll` | **`direction`**, `tabId`, `screens`, `ref` | Scroll the page or an element; direction is `up`, `down`, `left`, or `right`. |
| `select` | **`ref`**, **`values`**, `tabId` | Select options by text or value. |
| `upload` | **`ref`**, **`paths`**, `tabId` | Attach local files to an input; always asks the user first. |
| `wait_for` | `tabId`, `text`, `selector`, `gone`, `timeoutSeconds` | Wait for text or a selector; `gone` waits for text to disappear. With no condition, wait for page load. |
| `extract` | `tabId`, `spec` or `prompt`, `save` | Extract rows via CSS specification or AI prompt; `save` names a dataset. |
| `list_flows` | None | List saved automation flows. |
| `run_flow` | **`flowId`**, `tabId`, `timeoutSeconds` | Run a saved flow and wait for its result. |
| `downloads` | `limit` | List recent downloads, paths, states, and byte counts. Default limit: 20. |
| `evaluate` | **`expression`**, `tabId` | Evaluate JavaScript in a page; listed only when **Allow running scripts** is enabled. |

**Read only** mode advertises only `list_tabs`, `open_tab`, `navigate`, `back`, `snapshot`, `screenshot`, `read_markdown`, `read_text`, `scroll`, `wait_for`, `extract`, `list_flows`, and `downloads`. Navigation and scrolling remain available in that mode. `evaluate` also requires its separate setting. Both servers support `ping`, `resources/list`, and `prompts/list`; the latter two expose no entries.
