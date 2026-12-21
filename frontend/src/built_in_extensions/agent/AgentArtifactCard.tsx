import { useEffect, useId, useMemo, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  BarChart3,
  Check,
  ChevronLeft,
  ChevronRight,
  Code2,
  Copy,
  Database,
  Download,
  ExternalLink,
  FileCode2,
  FileText,
  Search,
  Table2,
  X,
} from "lucide-react";
import type { AgentArtifact, Dataset } from "@type/browser";
import { Button } from "@/components/Button";
import {
  chooseSavePath,
  copyDataset,
  copyText,
  exportDataset,
  getDataset,
  openAutomations,
  readAttachmentFile,
  writeTextFile,
} from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { openScriptDraft } from "@/lib/scripting-draft";
import { inputClassName } from "./agent-styles";

type ViewMode = "table" | "chart" | "json" | "preview";
type SortDir = "asc" | "desc";
type ChartOrientation = "horizontal" | "vertical";

type Props = {
  id?: string;
  artifact: AgentArtifact;
  compact?: boolean;
  onNotice?: (text: string) => void;
};

type ChartMeta = {
  labelColumns: string[];
  numericColumns: string[];
};

const MAX_INLINE_ROWS = 100;

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function cellToString(value: unknown): string {
  if (value === null || value === undefined) {
    return "";
  }
  if (typeof value === "string") {
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
}

function parseNumericValue(value: unknown): number | null {
  if (typeof value === "number") {
    return Number.isFinite(value) ? value : null;
  }
  if (typeof value !== "string") {
    return null;
  }
  const trimmed = value.trim();
  if (!trimmed) {
    return null;
  }
  const cleaned = trimmed.replace(/^[$€£¥+\s]+/, "").replace(/[%]+$/, "").replace(/,/g, "");
  if (!cleaned || !/^-?\d+(\.\d+)?$/.test(cleaned)) {
    return null;
  }
  const parsed = Number(cleaned);
  return Number.isFinite(parsed) ? parsed : null;
}

function formatNumber(value: number): string {
  if (Math.abs(value) >= 1_000_000) {
    return `${(value / 1_000_000).toFixed(1)}M`;
  }
  if (Math.abs(value) >= 10_000) {
    return `${(value / 1000).toFixed(1)}k`;
  }
  return Number.isInteger(value) ? String(value) : value.toFixed(2).replace(/\.?0+$/, "");
}

function collectColumns(rows: Record<string, unknown>[], explicit?: string[]): string[] {
  const seen = new Set<string>();
  const cols: string[] = [];
  for (const col of explicit ?? []) {
    if (col && !seen.has(col)) {
      seen.add(col);
      cols.push(col);
    }
  }
  for (const row of rows) {
    for (const key of Object.keys(row)) {
      if (!seen.has(key)) {
        seen.add(key);
        cols.push(key);
      }
    }
  }
  return cols;
}

function rowsToCsv(columns: string[], rows: Record<string, unknown>[]): string {
  const escapeCell = (raw: unknown) => {
    const text = cellToString(raw);
    if (/[",\r\n]/.test(text)) {
      return `"${text.replace(/"/g, '""')}"`;
    }
    return text;
  };
  const header = columns.map(escapeCell).join(",");
  const lines = rows.map((row) => columns.map((col) => escapeCell(row[col])).join(","));
  return [header, ...lines].join("\n");
}

function safeFileBase(name: string, fallback: string): string {
  const cleaned = name.replace(/[\\/:*?"<>|]+/g, " ").trim();
  return cleaned || fallback;
}

function splitMarkdownRow(line: string): string[] {
  const trimmed = line.trim();
  const stripped = trimmed.replace(/^\|/, "").replace(/\|$/, "");
  const cells: string[] = [];
  let current = "";
  for (let i = 0; i < stripped.length; i += 1) {
    const ch = stripped[i];
    if (ch === "\\" && i + 1 < stripped.length && stripped[i + 1] === "|") {
      current += "|";
      i += 1;
    } else if (ch === "|") {
      cells.push(current.trim());
      current = "";
    } else {
      current += ch;
    }
  }
  cells.push(current.trim());
  return cells;
}

function isMarkdownSeparatorRow(line: string): boolean {
  if (!line.includes("|")) {
    return false;
  }
  const cells = splitMarkdownRow(line);
  return cells.length >= 2 && cells.every((cell) => /^:?-{2,}:?$/.test(cell.replace(/\s+/g, "")));
}

/**
 * Detects a fenced `json` array-of-objects or a Markdown table (>= 2 data rows)
 * inside an agent answer when no explicit `step.artifact` is attached.
 */
export function extractInlineArtifact(text: string): AgentArtifact | null {
  if (!text || !text.trim()) {
    return null;
  }

  const fencePattern = /```json\s*\r?\n([\s\S]*?)```/gi;
  let fenceMatch: RegExpExecArray | null;
  while ((fenceMatch = fencePattern.exec(text)) !== null) {
    const raw = fenceMatch[1].trim();
    if (!raw.startsWith("[")) {
      continue;
    }
    try {
      const parsed: unknown = JSON.parse(raw);
      if (Array.isArray(parsed) && parsed.length > 0 && parsed.every(isPlainObject)) {
        const columns = collectColumns(parsed);
        if (columns.length > 0) {
          return {
            kind: "table",
            title: "JSON table",
            columns,
            rowsPreview: parsed.slice(0, MAX_INLINE_ROWS),
            totalRows: parsed.length,
            data: parsed,
          };
        }
      }
    } catch {
      // Ignore malformed JSON fence and keep scanning.
    }
  }

  // Strip fenced code blocks before scanning for Markdown tables.
  const withoutFences = text.replace(/```[\s\S]*?```/g, "\n");
  const lines = withoutFences.split(/\r?\n/);
  for (let i = 0; i + 3 < lines.length; i += 1) {
    const headerLine = lines[i];
    const sepLine = lines[i + 1];
    if (!headerLine.includes("|") || !isMarkdownSeparatorRow(sepLine)) {
      continue;
    }
    const rawHeaders = splitMarkdownRow(headerLine);
    const sepCells = splitMarkdownRow(sepLine);
    if (rawHeaders.length < 2 || rawHeaders.length !== sepCells.length) {
      continue;
    }
    const seenHeaders = new Map<string, number>();
    const columns = rawHeaders.map((header, idx) => {
      const base = header || `Column ${idx + 1}`;
      const count = seenHeaders.get(base) ?? 0;
      seenHeaders.set(base, count + 1);
      return count === 0 ? base : `${base} (${count + 1})`;
    });
    const rows: Record<string, string>[] = [];
    for (let j = i + 2; j < lines.length; j += 1) {
      const line = lines[j].trim();
      if (!line || !line.includes("|")) {
        break;
      }
      if (isMarkdownSeparatorRow(line)) {
        break;
      }
      const cells = splitMarkdownRow(line);
      if (cells.length === 0) {
        break;
      }
      const record: Record<string, string> = {};
      for (let c = 0; c < columns.length; c += 1) {
        record[columns[c]] = cells[c] ?? "";
      }
      rows.push(record);
    }
    if (rows.length >= 2) {
      return {
        kind: "table",
        title: "Markdown table",
        columns,
        rowsPreview: rows.slice(0, MAX_INLINE_ROWS),
        totalRows: rows.length,
      };
    }
  }

  return null;
}

function analyzeChartColumns(columns: string[], rows: Record<string, unknown>[]): ChartMeta {
  const sample = rows.slice(0, 60);
  const numericColumns: string[] = [];
  const labelColumns: string[] = [];

  for (const col of columns) {
    let nonEmpty = 0;
    let numeric = 0;
    for (const row of sample) {
      const raw = row[col];
      const str = cellToString(raw).trim();
      if (!str) {
        continue;
      }
      nonEmpty += 1;
      if (parseNumericValue(raw) !== null) {
        numeric += 1;
      }
    }
    if (nonEmpty > 0 && numeric / nonEmpty >= 0.7) {
      numericColumns.push(col);
    } else if (nonEmpty > 0) {
      labelColumns.push(col);
    }
  }

  return { labelColumns, numericColumns };
}

function errorOf(reason: unknown): string {
  return typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "Action failed.";
}

/**
 * Interactive card rendering agent-produced artifacts (`dataset`, `file`, `table`, `json`)
 * with Table, SVG Chart, and Pretty JSON views plus 1-click export and copy actions.
 */
export function AgentArtifactCard({ id, artifact, compact = false, onNotice }: Props) {
  const autoId = useId().replace(/:/g, "");
  const cardId = id ?? `agent-artifact-${autoId}`;

  const [dataset, setDataset] = useState<Dataset | null>(null);
  const [loadingDataset, setLoadingDataset] = useState(false);
  const [datasetError, setDatasetError] = useState<string | null>(null);
  const [filterQuery, setFilterQuery] = useState("");
  const [sort, setSort] = useState<{ column: string; dir: SortDir } | null>(null);
  const [pageIndex, setPageIndex] = useState(0);
  const [chartLabelCol, setChartLabelCol] = useState<string>("");
  const [chartValueCol, setChartValueCol] = useState<string>("");
  const [chartOrientation, setChartOrientation] = useState<ChartOrientation>("horizontal");
  const [statusFlash, setStatusFlash] = useState<string | null>(null);

  const rawRows = useMemo<Record<string, unknown>[]>(() => {
    if (dataset) {
      return dataset.data;
    }
    if (Array.isArray(artifact.rowsPreview) && artifact.rowsPreview.length > 0) {
      return artifact.rowsPreview;
    }
    if (Array.isArray(artifact.data) && artifact.data.every(isPlainObject)) {
      return artifact.data;
    }
    return [];
  }, [dataset, artifact.rowsPreview, artifact.data]);

  const columns = useMemo(
    () => collectColumns(rawRows, dataset?.columns ?? artifact.columns),
    [rawRows, dataset?.columns, artifact.columns],
  );

  const isTabular =
    artifact.kind === "dataset" ||
    artifact.kind === "table" ||
    (artifact.kind === "json" && rawRows.length > 0) ||
    columns.length > 0;

  const isFile = artifact.kind === "file";

  const chartMeta = useMemo(
    () => (isTabular && rawRows.length > 0 ? analyzeChartColumns(columns, rawRows) : { labelColumns: [], numericColumns: [] }),
    [isTabular, columns, rawRows],
  );
  const canChart = chartMeta.labelColumns.length >= 1 && chartMeta.numericColumns.length >= 1;

  const defaultMode: ViewMode = isTabular ? "table" : isFile ? "preview" : "json";
  const [mode, setMode] = useState<ViewMode>(defaultMode);

  useEffect(() => {
    setDataset(null);
    setDatasetError(null);
    setFilterQuery("");
    setSort(null);
    setPageIndex(0);
    setMode(defaultMode);
  }, [artifact.datasetId, artifact.title, artifact.kind, defaultMode]);

  useEffect(() => {
    if (!statusFlash) {
      return;
    }
    const timer = window.setTimeout(() => setStatusFlash(null), 1800);
    return () => window.clearTimeout(timer);
  }, [statusFlash]);

  const activeLabelCol = chartMeta.labelColumns.includes(chartLabelCol) ? chartLabelCol : (chartMeta.labelColumns[0] ?? "");
  const activeValueCol = chartMeta.numericColumns.includes(chartValueCol) ? chartValueCol : (chartMeta.numericColumns[0] ?? "");

  const totalCount = dataset ? dataset.data.length : (artifact.totalRows ?? rawRows.length);
  const needsDatasetFetch = Boolean(artifact.datasetId && !dataset && totalCount > rawRows.length);

  const loadFullDataset = async (): Promise<Dataset | null> => {
    if (!artifact.datasetId) {
      return null;
    }
    if (dataset) {
      return dataset;
    }
    setLoadingDataset(true);
    setDatasetError(null);
    try {
      const loaded = await getDataset(artifact.datasetId);
      setDataset(loaded);
      return loaded;
    } catch (reason: unknown) {
      const message = errorOf(reason);
      setDatasetError(message);
      onNotice?.(message);
      return null;
    } finally {
      setLoadingDataset(false);
    }
  };

  // Auto-load dataset on demand if preview has 0 rows or user filters/sorts beyond preview.
  useEffect(() => {
    if (!artifact.datasetId || dataset || loadingDataset) {
      return;
    }
    if (rawRows.length === 0 && totalCount > 0) {
      void loadFullDataset();
    }
  }, [artifact.datasetId, dataset, loadingDataset, rawRows.length, totalCount]);

  const filteredRows = useMemo(() => {
    const needle = filterQuery.trim().toLowerCase();
    if (!needle) {
      return rawRows;
    }
    return rawRows.filter((row) =>
      columns.some((col) => cellToString(row[col]).toLowerCase().includes(needle)),
    );
  }, [rawRows, columns, filterQuery]);

  const sortedRows = useMemo(() => {
    if (!sort) {
      return filteredRows;
    }
    const { column, dir } = sort;
    const factor = dir === "asc" ? 1 : -1;
    return [...filteredRows].sort((a, b) => {
      const av = a[column];
      const bv = b[column];
      const an = parseNumericValue(av);
      const bn = parseNumericValue(bv);
      if (an !== null && bn !== null) {
        return (an - bn) * factor;
      }
      return cellToString(av).localeCompare(cellToString(bv), undefined, { numeric: true, sensitivity: "base" }) * factor;
    });
  }, [filteredRows, sort]);

  const pageSize = compact ? 5 : 10;
  const pageCount = Math.max(1, Math.ceil(sortedRows.length / pageSize));
  const safePage = Math.min(pageIndex, pageCount - 1);
  const pageRows = sortedRows.slice(safePage * pageSize, (safePage + 1) * pageSize);

  const jsonContent = useMemo(() => {
    if (isTabular) {
      return JSON.stringify(sortedRows, null, 2);
    }
    if (artifact.data !== undefined) {
      return JSON.stringify(artifact.data, null, 2);
    }
    if (artifact.preview) {
      try {
        return JSON.stringify(JSON.parse(artifact.preview), null, 2);
      } catch {
        return JSON.stringify(
          {
            kind: artifact.kind,
            title: artifact.title,
            name: artifact.name,
            path: artifact.path,
            mime: artifact.mime,
            preview: artifact.preview,
          },
          null,
          2,
        );
      }
    }
    return JSON.stringify(artifact, null, 2);
  }, [isTabular, sortedRows, artifact]);

  const notify = (label: string) => {
    setStatusFlash(label);
    onNotice?.(label);
  };

  const toggleSort = (col: string) => {
    if (needsDatasetFetch && !loadingDataset) {
      void loadFullDataset();
    }
    setPageIndex(0);
    setSort((prev) => {
      if (!prev || prev.column !== col) {
        return { column: col, dir: "asc" };
      }
      if (prev.dir === "asc") {
        return { column: col, dir: "desc" };
      }
      return null;
    });
  };

  const onOpenScripting = async () => {
    try {
      const script = isFile && (/\.[cm]?js$/i.test(artifact.name || artifact.path || artifact.title)
        || artifact.mime?.includes("javascript"));
      if (!script) {
        await openScriptDraft(`const data = ${jsonContent};\nconsole.log(data);`);
        return;
      }
      // Saved file previews are clipped at 2,000 characters.
      const source = artifact.path ? (await readAttachmentFile(artifact.path)).data : artifact.preview;
      if (!source) throw new Error("No JavaScript source available.");
      await openScriptDraft(source);
    } catch (reason) {
      onNotice?.(errorOf(reason));
    }
  };

  const onCopyCsv = async () => {
    try {
      if (artifact.datasetId) {
        await copyDataset(artifact.datasetId, "csv");
      } else {
        await copyText(rowsToCsv(columns, sortedRows));
      }
      notify("Copied CSV");
    } catch (reason: unknown) {
      onNotice?.(errorOf(reason));
    }
  };

  const onCopyJson = async () => {
    try {
      if (artifact.datasetId) {
        await copyDataset(artifact.datasetId, "json");
      } else {
        await copyText(jsonContent);
      }
      notify("Copied JSON");
    } catch (reason: unknown) {
      onNotice?.(errorOf(reason));
    }
  };

  const onExport = async () => {
    try {
      const base = safeFileBase(artifact.title || artifact.name || "artifact", "artifact");
      if (artifact.datasetId) {
        const format = mode === "json" ? "json" : "csv";
        const ok = await exportDataset(artifact.datasetId, format, base);
        if (ok) {
          notify(`Exported ${format.toUpperCase()}`);
        }
        return;
      }
      if (isTabular && mode !== "json") {
        const path = await chooseSavePath(`${base}.csv`, "CSV", ["csv"]);
        if (!path) {
          return;
        }
        await writeTextFile(path, `${rowsToCsv(columns, sortedRows)}\n`);
        notify("Exported CSV");
        return;
      }
      if (isFile && mode === "preview" && artifact.preview !== undefined) {
        const ext = artifact.name?.split(".").pop()?.toLowerCase() || "txt";
        const path = await chooseSavePath(artifact.name || `${base}.${ext}`, "File", [ext]);
        if (!path) {
          return;
        }
        await writeTextFile(path, artifact.preview);
        notify("Exported file");
        return;
      }
      const path = await chooseSavePath(`${base}.json`, "JSON", ["json"]);
      if (!path) {
        return;
      }
      await writeTextFile(path, `${jsonContent}\n`);
      notify("Exported JSON");
    } catch (reason: unknown) {
      onNotice?.(errorOf(reason));
    }
  };


  const chartItems = useMemo(() => {
    if (!canChart || !activeLabelCol || !activeValueCol) {
      return [];
    }
    return sortedRows
      .map((row, idx) => {
        const value = parseNumericValue(row[activeValueCol]);
        if (value === null) {
          return null;
        }
        const rawLabel = cellToString(row[activeLabelCol]).trim() || `#${idx + 1}`;
        return { label: rawLabel, value };
      })
      .filter((entry): entry is { label: string; value: number } => entry !== null)
      .slice(0, compact ? 8 : 12);
  }, [canChart, activeLabelCol, activeValueCol, sortedRows, compact]);

  const KindIcon = artifact.kind === "dataset" ? Database : isFile ? FileText : artifact.kind === "json" ? Code2 : Table2;

  const availableModes: { id: ViewMode; label: string }[] = [
    ...(isTabular ? [{ id: "table" as const, label: "Table" }] : []),
    ...(canChart ? [{ id: "chart" as const, label: "Chart" }] : []),
    ...(isFile ? [{ id: "preview" as const, label: "Preview" }] : []),
    { id: "json" as const, label: "JSON" },
  ];

  return (
    <section
      id={cardId}
      aria-label={artifact.title || artifact.name || "Artifact"}
      className={cn(
        "mt-1.5 min-w-0 w-full rounded-lg bg-zinc-950/90 ring-1 ring-zinc-800",
        compact ? "p-2" : "p-2.5",
      )}
    >
      <div id={`${cardId}-header`} className="flex flex-wrap items-center justify-between gap-1.5">
        <div className="flex min-w-0 items-center gap-1.5">
          <KindIcon className="size-3.5 shrink-0 text-sky-400" aria-hidden />
          <span id={`${cardId}-title`} className="truncate text-xs font-medium text-zinc-100">
            {artifact.title || artifact.name || (artifact.kind === "dataset" ? "Extracted dataset" : "Artifact")}
          </span>
          {isTabular ? (
            <span id={`${cardId}-count`} className="shrink-0 rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] tabular-nums text-zinc-400 ring-1 ring-zinc-800">
              {totalCount} {totalCount === 1 ? "row" : "rows"}
              {columns.length > 0 ? ` · ${columns.length} cols` : ""}
            </span>
          ) : artifact.mime ? (
            <span className="shrink-0 rounded bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-800">
              {artifact.mime}
            </span>
          ) : null}
          {statusFlash ? (
            <span id={`${cardId}-flash`} className="inline-flex items-center gap-0.5 text-[10px] text-emerald-400">
              <Check className="size-2.5" aria-hidden />
              {statusFlash}
            </span>
          ) : null}
        </div>
        {availableModes.length > 1 ? (
          <div id={`${cardId}-modes`} role="tablist" aria-label="Artifact view mode" className="flex shrink-0 items-center gap-0.5 rounded-md bg-zinc-900 p-0.5 ring-1 ring-zinc-800">
            {availableModes.map((item) => (
              <button
                id={`${cardId}-mode-${item.id}`}
                key={item.id}
                type="button"
                role="tab"
                aria-selected={mode === item.id}
                className={cn(
                  "rounded px-1.5 py-0.5 text-[10px] font-medium transition-colors",
                  mode === item.id ? "bg-zinc-800 text-sky-300" : "text-zinc-400 hover:text-zinc-200",
                )}
                onClick={() => setMode(item.id)}
              >
                {item.label}
              </button>
            ))}
          </div>
        ) : null}
      </div>

      {datasetError ? (
        <p id={`${cardId}-error`} className="mt-1.5 text-[11px] text-red-400">
          {datasetError}
        </p>
      ) : null}

      {mode === "table" && isTabular ? (
        <div id={`${cardId}-table-view`} className="mt-2 flex flex-col gap-1.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <div className="relative min-w-[120px] flex-1">
              <Search className="pointer-events-none absolute left-2 top-1/2 size-3 -translate-y-1/2 text-zinc-500" aria-hidden />
              <input
                id={`${cardId}-filter`}
                type="text"
                className={cn(inputClassName, "h-6 py-0.5 pl-6 pr-6 text-[11px]")}
                placeholder="Filter rows…"
                aria-label="Filter artifact rows"
                value={filterQuery}
                onChange={(event) => {
                  const next = event.target.value;
                  setFilterQuery(next);
                  setPageIndex(0);
                  if (next.trim() && needsDatasetFetch && !loadingDataset) {
                    void loadFullDataset();
                  }
                }}
              />
              {filterQuery ? (
                <button
                  id={`${cardId}-filter-clear`}
                  type="button"
                  aria-label="Clear filter"
                  className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-zinc-500 hover:text-zinc-200"
                  onClick={() => {
                    setFilterQuery("");
                    setPageIndex(0);
                  }}
                >
                  <X className="size-2.5" aria-hidden />
                </button>
              ) : null}
            </div>
            {needsDatasetFetch ? (
              <Button
                id={`${cardId}-load-all`}
                size="xs"
                variant="outline"
                disabled={loadingDataset}
                onClick={() => void loadFullDataset()}
              >
                {loadingDataset ? "Loading…" : `Load all (${totalCount})`}
              </Button>
            ) : null}
          </div>

          {columns.length > 0 && pageRows.length > 0 ? (
            <div id={`${cardId}-table-wrap`} className="max-h-64 overflow-auto rounded-md border border-zinc-800 bg-zinc-950">
              <table id={`${cardId}-table`} className="w-full border-collapse text-left text-[11px]">
                <thead className="sticky top-0 z-10 bg-zinc-900 text-zinc-300">
                  <tr className="border-b border-zinc-800">
                    {columns.map((col) => {
                      const activeSort = sort?.column === col ? sort.dir : null;
                      return (
                        <th key={col} className="whitespace-nowrap px-2 py-1 font-medium">
                          <button
                            type="button"
                            className="inline-flex items-center gap-1 text-left hover:text-sky-300"
                            onClick={() => toggleSort(col)}
                          >
                            <span className="max-w-[140px] truncate">{col}</span>
                            {activeSort === "asc" ? (
                              <ArrowUp className="size-2.5 shrink-0 text-sky-400" aria-hidden />
                            ) : activeSort === "desc" ? (
                              <ArrowDown className="size-2.5 shrink-0 text-sky-400" aria-hidden />
                            ) : (
                              <ArrowUpDown className="size-2.5 shrink-0 text-zinc-600" aria-hidden />
                            )}
                          </button>
                        </th>
                      );
                    })}
                  </tr>
                </thead>
                <tbody>
                  {pageRows.map((row, rowIdx) => (
                    <tr key={rowIdx} className="border-b border-zinc-900 last:border-0 hover:bg-zinc-900/50">
                      {columns.map((col) => {
                        const text = cellToString(row[col]);
                        return (
                          <td key={col} title={text} className="max-w-[180px] truncate px-2 py-1 align-top text-zinc-300">
                            {text || <span className="text-zinc-600">—</span>}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p id={`${cardId}-empty`} className="rounded-md bg-zinc-900/50 px-2.5 py-2 text-[11px] text-zinc-500">
              {loadingDataset ? "Loading rows…" : filterQuery ? "No matching rows." : "No rows available."}
            </p>
          )}

          {pageCount > 1 ? (
            <div id={`${cardId}-pagination`} className="flex items-center justify-between gap-2 text-[10px] text-zinc-500">
              <span className="tabular-nums">
                Showing {safePage * pageSize + 1}–{Math.min((safePage + 1) * pageSize, sortedRows.length)} of {sortedRows.length}
                {needsDatasetFetch ? ` (${totalCount} total)` : ""}
              </span>
              <div className="flex items-center gap-1">
                <button
                  id={`${cardId}-prev-page`}
                  type="button"
                  disabled={safePage === 0}
                  aria-label="Previous page"
                  className="inline-flex size-5 items-center justify-center rounded border border-zinc-800 text-zinc-300 hover:bg-zinc-800 disabled:opacity-40"
                  onClick={() => setPageIndex((p) => Math.max(0, p - 1))}
                >
                  <ChevronLeft className="size-3" aria-hidden />
                </button>
                <span className="tabular-nums text-zinc-400">
                  {safePage + 1}/{pageCount}
                </span>
                <button
                  id={`${cardId}-next-page`}
                  type="button"
                  disabled={safePage >= pageCount - 1}
                  aria-label="Next page"
                  className="inline-flex size-5 items-center justify-center rounded border border-zinc-800 text-zinc-300 hover:bg-zinc-800 disabled:opacity-40"
                  onClick={() => {
                    const next = Math.min(pageCount - 1, safePage + 1);
                    setPageIndex(next);
                    if (needsDatasetFetch && next >= pageCount - 1 && !loadingDataset) {
                      void loadFullDataset();
                    }
                  }}
                >
                  <ChevronRight className="size-3" aria-hidden />
                </button>
              </div>
            </div>
          ) : null}
        </div>
      ) : null}

      {mode === "chart" && canChart ? (
        <div id={`${cardId}-chart-view`} className="mt-2 flex flex-col gap-2">
          <div className="flex flex-wrap items-center justify-between gap-1.5 text-[11px]">
            <div className="flex flex-wrap items-center gap-1.5">
              {chartMeta.labelColumns.length > 1 ? (
                <select
                  id={`${cardId}-chart-label-col`}
                  aria-label="Chart label column"
                  className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[11px] text-zinc-200"
                  value={activeLabelCol}
                  onChange={(event) => setChartLabelCol(event.target.value)}
                >
                  {chartMeta.labelColumns.map((col) => (
                    <option key={col} value={col}>
                      {col}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="text-zinc-400">{activeLabelCol}</span>
              )}
              <span className="text-zinc-600">→</span>
              {chartMeta.numericColumns.length > 1 ? (
                <select
                  id={`${cardId}-chart-value-col`}
                  aria-label="Chart numeric column"
                  className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[11px] text-zinc-200"
                  value={activeValueCol}
                  onChange={(event) => setChartValueCol(event.target.value)}
                >
                  {chartMeta.numericColumns.map((col) => (
                    <option key={col} value={col}>
                      {col}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="font-medium text-sky-300">{activeValueCol}</span>
              )}
            </div>
            <div className="flex items-center gap-1">
              <button
                id={`${cardId}-chart-orient`}
                type="button"
                className="inline-flex items-center gap-1 rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 text-[10px] text-zinc-300 hover:bg-zinc-800"
                onClick={() => setChartOrientation((prev) => (prev === "horizontal" ? "vertical" : "horizontal"))}
              >
                <BarChart3 className="size-3 text-sky-400" aria-hidden />
                {chartOrientation === "horizontal" ? "Horizontal" : "Vertical"}
              </button>
            </div>
          </div>

          {chartItems.length === 0 ? (
            <p className="rounded bg-zinc-900/50 px-2.5 py-2 text-[11px] text-zinc-500">
              No numeric rows to chart.
            </p>
          ) : chartOrientation === "horizontal" ? (
            <svg
              id={`${cardId}-chart-svg`}
              role="img"
              aria-label={`${activeValueCol} by ${activeLabelCol}`}
              viewBox={`0 0 320 ${Math.max(56, chartItems.length * 24 + 12)}`}
              className="w-full overflow-visible rounded-md bg-zinc-900/50 p-1.5 ring-1 ring-zinc-800/80"
            >
              {(() => {
                const maxVal = Math.max(1, ...chartItems.map((item) => Math.abs(item.value)));
                const labelWidth = 96;
                const barMaxWidth = 172;
                return chartItems.map((item, idx) => {
                  const y = 8 + idx * 24;
                  const barW = Math.max(2, (Math.abs(item.value) / maxVal) * barMaxWidth);
                  const shortLabel = item.label.length > 14 ? `${item.label.slice(0, 13)}…` : item.label;
                  return (
                    <g key={`${item.label}-${idx}`}>
                      <title>{`${item.label}: ${item.value}`}</title>
                      <text x={2} y={y + 12} fill="#a1a1aa" fontSize="10" fontFamily="sans-serif">
                        {shortLabel}
                      </text>
                      <rect x={labelWidth} y={y + 3} width={barMaxWidth} height={13} rx={3} fill="#18181b" />
                      <rect
                        x={labelWidth}
                        y={y + 3}
                        width={barW}
                        height={13}
                        rx={3}
                        fill={item.value < 0 ? "#f87171" : "#38bdf8"}
                      />
                      <text x={labelWidth + barMaxWidth + 6} y={y + 12} fill="#e4e4e7" fontSize="10" fontFamily="monospace">
                        {formatNumber(item.value)}
                      </text>
                    </g>
                  );
                });
              })()}
            </svg>
          ) : (
            <svg
              id={`${cardId}-chart-svg`}
              role="img"
              aria-label={`${activeValueCol} by ${activeLabelCol}`}
              viewBox="0 0 320 156"
              className="w-full overflow-visible rounded-md bg-zinc-900/50 p-1.5 ring-1 ring-zinc-800/80"
            >
              {(() => {
                const maxVal = Math.max(1, ...chartItems.map((item) => Math.abs(item.value)));
                const plotHeight = 104;
                const topPad = 18;
                const count = chartItems.length;
                const slot = 300 / count;
                const barW = Math.min(28, Math.max(8, slot * 0.62));
                return (
                  <>
                    <line x1={10} y1={topPad + plotHeight} x2={310} y2={topPad + plotHeight} stroke="#27272a" strokeWidth={1} />
                    <line x1={10} y1={topPad + plotHeight / 2} x2={310} y2={topPad + plotHeight / 2} stroke="#27272a" strokeDasharray="3 3" strokeWidth={1} />
                    {chartItems.map((item, idx) => {
                      const h = Math.max(2, (Math.abs(item.value) / maxVal) * plotHeight);
                      const x = 10 + idx * slot + (slot - barW) / 2;
                      const y = topPad + plotHeight - h;
                      const shortLabel = item.label.length > 7 ? `${item.label.slice(0, 6)}…` : item.label;
                      return (
                        <g key={`${item.label}-${idx}`}>
                          <title>{`${item.label}: ${item.value}`}</title>
                          <rect x={x} y={y} width={barW} height={h} rx={3} fill={item.value < 0 ? "#f87171" : "#38bdf8"} />
                          <text x={x + barW / 2} y={y - 4} textAnchor="middle" fill="#e4e4e7" fontSize="9" fontFamily="monospace">
                            {formatNumber(item.value)}
                          </text>
                          <text x={x + barW / 2} y={topPad + plotHeight + 14} textAnchor="middle" fill="#a1a1aa" fontSize="9" fontFamily="sans-serif">
                            {shortLabel}
                          </text>
                        </g>
                      );
                    })}
                  </>
                );
              })()}
            </svg>
          )}
        </div>
      ) : null}

      {mode === "preview" && isFile ? (
        <div id={`${cardId}-file-view`} className="mt-2 flex flex-col gap-1">
          {artifact.path ? (
            <div className="truncate font-mono text-[10px] text-zinc-500" title={artifact.path}>
              {artifact.path}
            </div>
          ) : null}
          {artifact.preview ? (
            <pre
              id={`${cardId}-file-preview`}
              className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-md bg-zinc-900/70 p-2 font-mono text-[11px] text-zinc-200 ring-1 ring-zinc-800"
            >
              {artifact.preview}
            </pre>
          ) : (
            <p className="text-[11px] text-zinc-500">No text preview available.</p>
          )}
        </div>
      ) : null}

      {mode === "json" ? (
        <pre
          id={`${cardId}-json-view`}
          className="mt-2 max-h-60 overflow-auto rounded-md bg-zinc-900/70 p-2 font-mono text-[11px] text-zinc-200 ring-1 ring-zinc-800"
        >
          {jsonContent}
        </pre>
      ) : null}

      <div id={`${cardId}-actions`} className="mt-2 flex flex-wrap items-center gap-1 border-t border-zinc-800/80 pt-1.5">
        {isTabular ? (
          <Button id={`${cardId}-copy-csv`} size="xs" variant="ghost" onClick={() => void onCopyCsv()}>
            <Copy className="size-3" aria-hidden />
            Copy CSV
          </Button>
        ) : null}
        <Button id={`${cardId}-copy-json`} size="xs" variant="ghost" onClick={() => void onCopyJson()}>
          <Code2 className="size-3" aria-hidden />
          Copy JSON
        </Button>
        <Button id={`${cardId}-export`} size="xs" variant="ghost" onClick={() => void onExport()}>
          <Download className="size-3" aria-hidden />
          Export…
        </Button>
        {artifact.datasetId ? (
          <>
            <Button
              id={`${cardId}-open-automations`}
              size="xs"
              variant="ghost"
              onClick={() => void openAutomations(`tab=datasets&dataset=${artifact.datasetId}`)}
            >
              <ExternalLink className="size-3" aria-hidden />
              Open in Automations
            </Button>
          </>
        ) : null}
        <Button
          id={`${cardId}-open-scripting`}
          size="xs"
          variant="ghost"
          onClick={() => void onOpenScripting()}
        >
          <FileCode2 className="size-3" aria-hidden />
          Open in Scripting
        </Button>
      </div>
    </section>
  );
}
