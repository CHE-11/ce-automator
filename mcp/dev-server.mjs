// Bridge an MCP stdio client to the running ce-automator development server.
import { createInterface } from "node:readline";

const port = process.env.CE_PASSAGE_PORT || "1434";
const url = `http://127.0.0.1:${port}/mcp`;
const input = createInterface({ input: process.stdin, crlfDelay: Infinity });

function send(message) {
  process.stdout.write(`${JSON.stringify(message)}\n`);
}

async function forward(message) {
  const hasId = Object.hasOwn(message, "id");
  try {
    const response = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify(message),
      signal: AbortSignal.timeout(120_000),
    });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    if (hasId && response.status !== 202 && response.status !== 204) {
      send(await response.json());
    }
  } catch (error) {
    if (hasId) {
      send({
        jsonrpc: "2.0",
        id: message.id,
        error: {
          code: -32603,
          message: `Could not reach ce-automator Passage at ${url}. Start the development build with pnpm tauri dev. (${error.message})`,
        },
      });
    }
  }
}

input.on("line", (line) => {
  try {
    const message = JSON.parse(line);
    if (!message || typeof message !== "object" || Array.isArray(message)) throw new Error("Expected a JSON-RPC object");
    void forward(message);
  } catch {
    send({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Invalid JSON-RPC message" } });
  }
});
