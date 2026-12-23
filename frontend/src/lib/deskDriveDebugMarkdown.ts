import type { DeskDriveDebugFeed } from "@type/browser";

// The debug panel supplies the visible selection newest first.
export function deskDriveDebugMarkdown(rows: DeskDriveDebugFeed["rows"]) {
  const sections = ["# DeskDrive debug events", `${rows.length} selected · Oldest first · Times relative to capture`];
  const failures = rows.filter(row =>
    /^(Stale|Error)$/i.test(row.kind) ||
    /^(Targeting|Validation|Outcome|Verification|Result|Input dispatch)$/.test(row.kind) &&
    /stopped|failed|blocked|uncertain|unverified|ambiguous|partial_dispatch|mismatch|contradicted/i.test(row.text ?? "")
  );
  if (failures.length) {
    sections.push("## Recent failures", ...failures.slice(0, 5).map(row =>
      "- #" + row.id + " " + row.kind + " " + row.text?.replace(/\\s+/g, " ").slice(0, 220)
    ));
  }
  let turn: number | undefined;
  for (const row of [...rows].reverse()) {
    if (turn !== row.turn) {
      turn = row.turn;
      sections.push(turn ? `## Turn ${turn}` : "## Session events");
    }
    const meta = [`Event #${row.id}`, `+${(row.at / 1000).toFixed(3)}s`];
    if (row.request) meta.push(`Request #${row.request}`);
    if (row.model) meta.push(`Model: ${row.model.replace(/[\r\n]+/g, " ")}`);
    if (row.elapsed != null) meta.push(`Duration: ${row.elapsed} ms`);
    if (row.observation) meta.push(`Frame ${row.observation}`);
    if (row.bounds) meta.push(`${row.bounds.width}×${row.bounds.height} at (${row.bounds.x}, ${row.bounds.y})`);
    if (row.hasImage || row.kind === "Sent image") meta.push("Image omitted");
    if (row.audioMs != null) meta.push(`Audio omitted (${row.audioMs} ms)`);
    else if (row.kind === "Voice" || row.kind === "Speech input") meta.push("Audio unavailable");
    sections.push(`### ${row.kind}\n\n${meta.join(" · ")}`);
    if (!row.text) continue;
    // Preserve code, JSON, and Markdown inside model responses verbatim.
    let length = 3;
    for (const match of row.text.matchAll(/`+/g)) length = Math.max(length, match[0].length + 1);
    const fence = "`".repeat(length);
    sections.push(`${fence}text\n${row.text}\n${fence}`);
  }
  return sections.join("\n\n");
}
