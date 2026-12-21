import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import ts from "typescript";

function loadHelper(name, globals = {}) {
  const source = readFileSync(new URL(`../src/lib/${name}.ts`, import.meta.url), "utf8");
  const exports = {};
  runInNewContext(ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText, { exports, ...globals });
  return exports;
}

test("toolbar reserves the last valid height and tolerates unavailable storage", () => {
  const store = new Map();
  const { readToolbarHeight, rememberToolbarHeight } = loadHelper("browser-insets", {
    localStorage: { getItem: key => store.get(key), setItem: (key, value) => store.set(key, value) },
  });
  assert.equal(readToolbarHeight(), 0);
  rememberToolbarHeight(34);
  assert.equal(readToolbarHeight(), 34);
  rememberToolbarHeight(100000);
  assert.equal(readToolbarHeight(), 0);
  assert.equal(loadHelper("browser-insets").readToolbarHeight(), 0);
});

test("a collapsed group retains every member and shows only its active split tab", () => {
  const { buildTabRows } = loadHelper("tab-rows");
  const tabs = Array.from({ length: 100 }, (_, id) => ({ id, groupId: id < 99 ? 1 : 2 }));
  const rows = buildTabRows(tabs, [{ id: 1, collapsed: true }], 44, { left: 44, right: 99 });
  assert.equal(rows.length, 3);
  assert.equal(rows[0].tabs.length, 99);
  assert.equal(rows[1].tab.id, 44);
  assert.equal(rows[1].split, "left");
  assert.equal(rows[2].group, null);
  assert.equal(rows[2].split, "right");
});

test("pointer movement leaves unrelated tab snapshots unchanged and unsubscribes cleanly", () => {
  const handlers = new Map();
  const window = {
    addEventListener: (type, callback) => handlers.set(type, callback),
    removeEventListener: type => handlers.delete(type),
  };
  class Element { closest() { return this; } }
  const target = Object.assign(new Element(), { dataset: { tabId: "1" } });
  const document = { elementsFromPoint: () => [target] };
  const { useTabUnderPointer } = loadHelper("tab-pointer", {
    window, document, Element, HTMLElement: Element,
    require: () => ({ useSyncExternalStore: (subscribe, get) => ({ get, stop: subscribe(() => {}) }) }),
  });
  const first = useTabUnderPointer(1), other = useTabUnderPointer(3);
  const initial = other.get();
  handlers.get("pointermove")({ clientX: 10, clientY: 10 });
  assert.equal(first.get().tabId, 1);
  assert.equal(other.get(), initial);
  first.stop();
  other.stop();
  assert.equal(handlers.size, 0);
});

test("a background update invalidates only the changed tab", () => {
  const { sameFields } = loadHelper("tab-render");
  const tabs = Array.from({ length: 100 }, (_, id) => ({ id, title: "Page", loading: false }));
  const next = tabs.map((tab) => ({ ...tab }));
  next[42].title = "Changed";
  assert.deepEqual(tabs.filter((tab, i) => !sameFields(tab, next[i])).map(t => t.id), [42]);
  assert.equal(sameFields(tabs[0], { ...tabs[0], loading: true }), false);
  assert.equal(sameFields(tabs[0], { ...tabs[0], failure: {} }), false);
  assert.equal(sameFields({ active: false }, { active: true }), false);
});

test("insets ignore transient zero headers and preserve hidden bars", () => {
  const { insetKey } = loadHelper("browser-insets");
  assert.equal(insetKey(0, 0, 0, 0), null);
  assert.equal(insetKey(81.25, 5, 2, 0), insetKey(81.75, 5, 2, 0));
  assert.notEqual(insetKey(82, 5, 2, 0), insetKey(82, 5, 2, 20));
  assert.notEqual(insetKey(82, 5, 2, 0), insetKey(82, 2, 5, 0));
});
