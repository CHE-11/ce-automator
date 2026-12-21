// Run with Run Dev Hidden. Exercise real CSSOM rules and hit-testing in a disposable WebView2 frame.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const resource = name => readFileSync(new URL("../src-tauri/resources/adblock/" + name, import.meta.url), "utf8");
const elements = resource("elements.js");
const picker = resource("pick-element.js");
const port = process.env.CE_PASSAGE_PORT || 1434;

async function fixture(scenario) {
  const expression = `(async () => {
    const frame = document.createElement("iframe");
    frame.style.cssText = "position:fixed;left:-2000px;width:800px;height:400px";
    document.body.append(frame);
    try {
      return await (async (window, document, globalThis, location) => {
        const apply = ${elements};
        const pick = ${picker};
        const display = selector => window.getComputedStyle(document.querySelector(selector)).display;
        return await (${scenario})({window, document, apply, pick, display, host:location.hostname});
      })(frame.contentWindow, frame.contentDocument, frame.contentWindow, {protocol:"https:",hostname:"www.example.org"});
    } finally { frame.remove(); }
  })()`;
  const response = await fetch(`http://127.0.0.1:${port}/call/eval`, {
    method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ label: "ui", expression }),
  });
  const data = await response.json();
  assert.ok(data.ok, data.error);
  return data.result;
}

test("pick an iframe, expand to its column, preview, save, re-render and undo", async () => {
  const result = await fixture(async ({ window, document, apply, pick, display, host }) => {
    document.body.innerHTML = '<main style="display:flex;width:700px"><section style="flex:1">Mail</section>' +
      '<div class="random" style="width:300px"><div><div><div id="owaadbar0"><iframe></iframe></div></div><span>Ad choices</span></div></div></main>';
    const main = document.querySelector("main");
    const width = () => main.firstChild.offsetWidth;
    const initial = width();
    const pending = pick(host);
    const shield = document.getElementById("ce-adblock-picker");
    shield.dispatchEvent(new window.MouseEvent("click", { bubbles:true, clientX:450, clientY:30 }));
    const { choices } = await pending;
    const column = choices.find(selector => document.querySelector(selector) === main.lastChild);
    const preview = apply(host, [column], true);
    const outline = window.getComputedStyle(main.lastChild).outlineStyle;
    const before = width();
    apply(host, [], true);
    apply(host, [column]);
    const after = width();
    main.lastChild.className = "changed";
    main.lastChild.replaceWith(main.lastChild.cloneNode(true));
    const replaced = width();
    apply(host, []);
    return [initial, choices[0], column, preview.matches, outline, before, after, replaced, width(), shield.isConnected];
  });
  assert.deepEqual(result, [400, "#owaadbar0 > iframe", "div:has(> div > div > #owaadbar0)", 1, "solid", 400, 700, 700, 400, false]);
});

test("selectors apply only to exact hosts, cover late matches and reject unsafe or invalid input", async () => {
  const result = await fixture(({ document, apply, display, host }) => {
    document.body.innerHTML = '<div class="ad">Ad</div><div id="keep">Article</div>';
    apply("example.org", [".ad"]);
    const initial = display(".ad");
    const errors = [];
    for (const bad of ["[broken", "body", "html, .ad", ".ad {color:red} #keep"]) {
      try { apply(host, [bad], true); } catch { errors.push(bad); }
    }
    apply(host, ["[broken", ".ad {color:red} #keep", ".ad"]);
    document.body.insertAdjacentHTML("beforeend", '<div class="ad" id="late"></div>');
    const count = apply(host, [".ad"], true).matches;
    const values = [initial, errors.length, count, display(".ad"), display("#late"), display("#keep")];
    apply(host, [], true);
    apply(host, []);
    return [...values, display("#late"), document.adoptedStyleSheets.length];
  });
  assert.deepEqual(result, ["block", 4, 2, "none", "none", "block", "block", 0]);
});

test("Escape and popup cancellation leave the page untouched", async () => {
  const result = await fixture(async ({ window, document, pick, host }) => {
    document.body.innerHTML = "<button>Keep</button>";
    const first = pick(host);
    window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape" }));
    const second = pick(host);
    window.__ceCancelAdPick();
    return [(await first).choices, (await second).choices, !!document.getElementById("ce-adblock-picker"), document.body.innerHTML];
  });
  assert.deepEqual(result, [[], [], false, "<button>Keep</button>"]);
});
