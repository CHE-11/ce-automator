// node --test frontend/tests/credential-ipc.test.cjs
const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const ts = require("typescript");
const sensitive = require("../../types/sensitive-commands.json");

test("credential IPC never serializes arguments, responses or errors", async () => {
  const source = fs.readFileSync(path.join(__dirname, "../src/lib/ipc.ts"), "utf8");
  const { outputText } = ts.transpileModule(source.replaceAll("import.meta.env.DEV", "false"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, esModuleInterop: true },
  });
  let flush;
  const records = [];
  let fail = false;
  const sentinel = { toJSON() { assert.fail("sensitive preview attempted"); } };
  const api = {
    debugCaptureOn: () => true,
    invoke: async (cmd, args) => {
      if (cmd === "debug_record_ipc") return records.push(...args.batch);
      if (fail) throw sentinel;
      return args;
    },
  };
  const ipc = {};
  new Function("exports", "require", "window", outputText)(
    ipc, name => name.endsWith(".json") ? sensitive : api,
    { setTimeout: callback => { flush = callback; return 1; } },
  );
  for (const cmd of sensitive) {
    fail = false;
    await ipc.invoke(cmd, sentinel);
    fail = true;
    await assert.rejects(ipc.invoke(cmd, sentinel), reason => reason === sentinel);
  }
  fail = false;
  await ipc.invoke("list_tabs", { normal: true });
  flush();
  assert.equal(records.pop().argsPreview, '{"normal":true}');
  assert.equal(records.length, sensitive.length * 2);
  assert.ok(records.every(r => !r.argsPreview && !r.resultPreview && !r.error && !r.bytes));
});
