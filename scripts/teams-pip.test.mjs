import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const script = readFileSync(new URL("../src-tauri/src/teams_pip.js", import.meta.url), "utf8");

function meeting() {
  let visibility, action, timer;
  const calls = { native: 0, actions: 0, windows: 0, closes: 0 };
  const document = {
    hidden: false,
    querySelector: () => true,
    addEventListener: (_, handler) => { visibility = handler; },
  };
  const mediaSession = { setActionHandler: (_, handler) => { action = handler; } };
  const pip = new class {
    get window() { return null; }
    requestWindow() { calls.native++; }
    dispatchEvent() {}
  }();
  const window = {
    documentPictureInPicture: pip,
    addEventListener() {},
    open() {
      calls.windows++;
      return {
        document: {}, addEventListener() {},
        close() { this.closed = true; calls.closes++; },
      };
    },
  };
  runInNewContext(script, {
    window, top: window, document, navigator: { mediaSession },
    location: { origin: "https://teams.microsoft.com" },
    DocumentPictureInPictureEvent: class {},
    setInterval() {},
    setTimeout(fn) { timer = fn; return fn; },
    clearTimeout(fn) { if (fn === timer) timer = undefined; },
  });
  mediaSession.setActionHandler("enterpictureinpicture", () => {
    calls.actions++;
    return pip.requestWindow();
  });
  return {
    calls, pip, action, tick: () => timer?.(),
    hide(hidden) { document.hidden = hidden; visibility(); },
  };
}

for (const first of ["action", "tick"]) {
  test(first + " first opens one meeting window per switch", async () => {
    const m = meeting();
    for (let i = 0; i < 2; i++) {
      m.hide(true);
      await m[first]();
      await m[first === "tick" ? "action" : "tick"]();
      m.hide(false);
    }
    assert.deepEqual(m.calls, { actions: 2, native: 0, windows: 2, closes: 2 });
  });
}

test("returning early cancels auto-PiP and visible manual requests stay native", async () => {
  const m = meeting();
  m.hide(true);
  m.hide(false);
  await m.tick();
  await m.pip.requestWindow();
  assert.deepEqual(m.calls, { actions: 0, native: 1, windows: 0, closes: 0 });
});
