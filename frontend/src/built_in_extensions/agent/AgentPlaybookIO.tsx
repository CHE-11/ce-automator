import { useEffect, useRef, useState } from "react";
import { AlertTriangle, CheckCircle2, FileCode2, FileDown, FileUp, KeyRound, ShieldAlert, ShieldCheck } from "lucide-react";
import type { Flow, PlaybookBundle, PlaybookExportPreview, PlaybookImportPreview, SanitizeFinding } from "@type/browser";
import { Button } from "@/components/Button";
import { Dialog } from "@/components/Dialog";
import { playbookExport, playbookExportPreview, playbookImportCommit, playbookImportPreview } from "@/lib/browser-client";
import { cn } from "@/lib/cn";
import { AgentError } from "./AgentError";
import { inputClassName } from "./agent-styles";

type Source = { flowId?: string; runId?: number };

const FINDING_TONES: Record<string, string> = {
  secret: "bg-rose-500/15 text-rose-300 ring-rose-500/30",
  credential: "bg-rose-500/15 text-rose-300 ring-rose-500/30",
  password: "bg-rose-500/15 text-rose-300 ring-rose-500/30",
  token: "bg-rose-500/15 text-rose-300 ring-rose-500/30",
  pii: "bg-amber-500/15 text-amber-300 ring-amber-500/30",
  email: "bg-amber-500/15 text-amber-300 ring-amber-500/30",
  cookie: "bg-amber-500/15 text-amber-300 ring-amber-500/30",
  url: "bg-sky-500/15 text-sky-300 ring-sky-500/30",
};

function findingTone(category: string) {
  return FINDING_TONES[category.toLowerCase()] ?? "bg-zinc-800 text-zinc-300 ring-zinc-700";
}

function describeError(reason: unknown) {
  return reason instanceof Error ? reason.message : String(reason);
}

function BundleSummary({ id, bundle }: { id: string; bundle: PlaybookBundle }) {
  return (
    <div id={id} className="rounded-md bg-zinc-950 px-3 py-2 ring-1 ring-zinc-800">
      <div className="flex flex-wrap items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-sm font-medium text-zinc-100">{bundle.metadata.name || "Untitled playbook"}</span>
        <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-zinc-300">{bundle.kind}</span>
        <span className="text-[10px] text-zinc-500">v{bundle.cePlaybook}</span>
      </div>
      {bundle.metadata.description ? <p className="mt-1 text-xs text-zinc-400">{bundle.metadata.description}</p> : null}
      <p className="mt-1 text-[11px] text-zinc-500">
        {bundle.metadata.sourceHost ? `From ${bundle.metadata.sourceHost}` : "Unknown source"}
        {bundle.baseline ? ` · ${bundle.baseline.stepCount} steps · ${bundle.baseline.assertionCount} assertions` : ""}
        {bundle.minAppVersion ? ` · needs app ${bundle.minAppVersion}+` : ""}
      </p>
      {bundle.metadata.tags.length > 0 ? (
        <div className="mt-1.5 flex flex-wrap gap-1">
          {bundle.metadata.tags.map((tag) => (
            <span key={tag} className="rounded-full bg-zinc-800 px-1.5 py-0.5 text-[10px] text-zinc-400">
              {tag}
            </span>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function HashRow({ id, sha256, verdict }: { id: string; sha256: string; verdict?: boolean }) {
  return (
    <div id={id} className="flex flex-wrap items-center gap-2 text-[11px]">
      <span className="font-medium text-zinc-400">SHA-256</span>
      <code className="min-w-0 flex-1 break-all rounded bg-zinc-950 px-1.5 py-1 font-mono text-[10px] text-zinc-300 ring-1 ring-zinc-800" title={sha256}>
        {sha256 || "—"}
      </code>
      {verdict === undefined ? null : verdict ? (
        <span className="inline-flex items-center gap-1 text-emerald-300">
          <ShieldCheck className="size-3.5" aria-hidden />
          Integrity verified
        </span>
      ) : (
        <span className="inline-flex items-center gap-1 text-rose-300">
          <ShieldAlert className="size-3.5" aria-hidden />
          Hash mismatch
        </span>
      )}
    </div>
  );
}

function FindingBadges({ id, findings }: { id: string; findings: SanitizeFinding[] }) {
  if (findings.length === 0) {
    return (
      <p id={id} className="inline-flex items-center gap-1.5 text-xs text-emerald-300">
        <CheckCircle2 className="size-3.5" aria-hidden />
        Nothing sensitive found. Safe to share.
      </p>
    );
  }
  return (
    <div id={id} className="flex flex-col gap-1.5">
      <p className="inline-flex items-center gap-1.5 text-xs text-amber-300">
        <AlertTriangle className="size-3.5" aria-hidden />
        {findings.length} item{findings.length === 1 ? "" : "s"} scrubbed before export
      </p>
      <ul className="flex flex-col gap-1">
        {findings.map((finding, index) => (
          <li key={`${finding.category}-${finding.location}-${index}`} className="flex flex-wrap items-baseline gap-1.5 text-[11px]">
            <span className={cn("rounded-full px-2 py-0.5 text-[10px] font-semibold uppercase ring-1", findingTone(finding.category))}>{finding.category}</span>
            <span className="font-mono text-zinc-400">{finding.location}</span>
            <span className="text-zinc-500">{finding.detail}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

type ExportProps = {
  id?: string;
  open: boolean;
  source: Source;
  onClose: () => void;
  onNotice?: (text: string) => void;
};

/** Previews what a portable playbook will contain, then saves it as a bundle or a Playwright test. */
export function AgentPlaybookExportModal({ id = "agent-playbook-export", open, source, onClose, onNotice }: ExportProps) {
  const [preview, setPreview] = useState<PlaybookExportPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState<"ceplaybook" | "playwright" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showCode, setShowCode] = useState(false);
  const flowId = source.flowId;
  const runId = source.runId;

  useEffect(() => {
    if (!open) {
      return;
    }
    let cancelled = false;
    setPreview(null);
    setError(null);
    setShowCode(false);
    setLoading(true);
    playbookExportPreview({ flowId, runId })
      .then((next) => {
        if (!cancelled) {
          setPreview(next);
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          setError(describeError(reason));
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open, flowId, runId]);

  const exportAs = async (format: "ceplaybook" | "playwright") => {
    setBusy(format);
    setError(null);
    try {
      const path = await playbookExport({ flowId, runId }, format);
      if (path) {
        onNotice?.(`Exported ${format === "playwright" ? "Playwright test" : "playbook"} to ${path}`);
        onClose();
      }
    } catch (reason: unknown) {
      setError(describeError(reason));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Dialog id={id} title="Export playbook" open={open} onClose={onClose} panelClassName="max-w-xl">
      <div id={`${id}-content`} className="flex flex-col gap-3">
        {loading ? <p className="text-xs text-zinc-500">Scrubbing secrets and building the bundle…</p> : null}
        {error ? <AgentError id={`${id}-error`} text={error} alert /> : null}
        {preview ? (
          <>
            <BundleSummary id={`${id}-summary`} bundle={preview.bundle} />
            <FindingBadges id={`${id}-findings`} findings={preview.findings} />
            <HashRow id={`${id}-hash`} sha256={preview.bundle.integrity.sha256} />
            {preview.playwrightPreview ? (
              <div id={`${id}-code`}>
                <button
                  type="button"
                  className="inline-flex items-center gap-1 text-[11px] text-sky-400 hover:text-sky-300"
                  aria-expanded={showCode}
                  onClick={() => setShowCode((value) => !value)}
                >
                  <FileCode2 className="size-3.5" aria-hidden />
                  {showCode ? "Hide" : "Show"} Playwright preview
                </button>
                {showCode ? (
                  <pre className="mt-1.5 max-h-56 overflow-auto rounded-md bg-zinc-950 p-2 font-mono text-[10px] leading-relaxed text-zinc-300 ring-1 ring-zinc-800">
                    {preview.playwrightPreview}
                  </pre>
                ) : null}
              </div>
            ) : null}
          </>
        ) : null}
        <div id={`${id}-actions`} className="flex flex-wrap justify-end gap-2">
          <Button id={`${id}-cancel`} variant="ghost" onClick={onClose}>
            Close
          </Button>
          <Button id={`${id}-export-spec`} variant="outline" disabled={!preview || busy !== null} onClick={() => void exportAs("playwright")}>
            <FileCode2 className="size-3.5" aria-hidden />
            Export .spec.ts
          </Button>
          <Button id={`${id}-export-bundle`} variant="primary" disabled={!preview || busy !== null} onClick={() => void exportAs("ceplaybook")}>
            <FileDown className="size-3.5" aria-hidden />
            Export .ceplaybook.json
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

type ImportProps = {
  id?: string;
  open: boolean;
  onClose: () => void;
  onImported?: (flow: Flow) => void;
  onNotice?: (text: string) => void;
};

/** Picks a bundle file, shows what it needs and what it can do, then imports it with triggers paused. */
export function AgentPlaybookImportModal({ id = "agent-playbook-import", open, onClose, onImported, onNotice }: ImportProps) {
  const [preview, setPreview] = useState<PlaybookImportPreview | null>(null);
  const [overrides, setOverrides] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [importing, setImporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [acceptUnverified, setAcceptUnverified] = useState(false);
  const openRef = useRef(open);
  const pickingRef = useRef(false);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  const pick = async (closeIfCancelled: boolean) => {
    if (pickingRef.current) {
      return;
    }
    pickingRef.current = true;
    setLoading(true);
    setError(null);
    try {
      const next = await playbookImportPreview();
      if (!openRef.current) {
        return;
      }
      if (next === null) {
        if (closeIfCancelled) {
          closeRef.current();
        }
        return;
      }
      setPreview(next);
      setAcceptUnverified(false);
      setOverrides(Object.fromEntries(next.variableSpecs.filter((spec) => spec.kind !== "secret").map((spec) => [spec.name, spec.defaultValue])));
    } catch (reason: unknown) {
      if (openRef.current) {
        setError(describeError(reason));
      }
    } finally {
      pickingRef.current = false;
      setLoading(false);
    }
  };

  useEffect(() => {
    openRef.current = open;
    if (open) {
      setPreview(null);
      setOverrides({});
      setError(null);
      void pick(true);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const commit = async () => {
    if (!preview) {
      return;
    }
    setImporting(true);
    setError(null);
    try {
      const flow = await playbookImportCommit(preview.bundle, overrides, false);
      onNotice?.(`Imported “${flow.name}”. Its triggers are paused until you enable them.`);
      onImported?.(flow);
      onClose();
    } catch (reason: unknown) {
      setError(describeError(reason));
    } finally {
      setImporting(false);
    }
  };

  const verified = preview?.validIntegrity ?? false;
  const canImport = preview !== null && !importing && (verified || acceptUnverified);

  return (
    <Dialog id={id} title="Import playbook" open={open} onClose={onClose} panelClassName="max-w-xl">
      <div id={`${id}-content`} className="flex flex-col gap-3">
        {loading && !preview ? <p className="text-xs text-zinc-500">Waiting for a file…</p> : null}
        {error ? <AgentError id={`${id}-error`} text={error} alert /> : null}
        {!preview && !loading ? (
          <div className="flex justify-center py-4">
            <Button id={`${id}-choose`} variant="outline" onClick={() => void pick(false)}>
              <FileUp className="size-3.5" aria-hidden />
              Choose .ceplaybook.json…
            </Button>
          </div>
        ) : null}
        {preview ? (
          <>
            <BundleSummary id={`${id}-summary`} bundle={preview.bundle} />
            <HashRow id={`${id}-hash`} sha256={preview.bundle.integrity.sha256} verdict={preview.validIntegrity} />
            {!verified ? (
              <label className="flex items-start gap-2 rounded-md bg-rose-950/40 px-2.5 py-1.5 text-xs text-rose-200 ring-1 ring-rose-900/60" htmlFor={`${id}-accept`}>
                <input id={`${id}-accept`} type="checkbox" className="mt-0.5 accent-rose-500" checked={acceptUnverified} onChange={(event) => setAcceptUnverified(event.target.checked)} />
                This file was changed after it was exported. Import it anyway.
              </label>
            ) : null}

            {preview.missingSecrets.length > 0 ? (
              <div id={`${id}-secrets`} className="rounded-md bg-amber-950/30 px-2.5 py-2 ring-1 ring-amber-900/50">
                <p className="inline-flex items-center gap-1.5 text-xs font-medium text-amber-300">
                  <KeyRound className="size-3.5" aria-hidden />
                  Secrets you'll need to add
                </p>
                <div className="mt-1 flex flex-wrap gap-1">
                  {preview.missingSecrets.map((secret) => (
                    <code key={secret} className="rounded bg-zinc-950 px-1.5 py-0.5 font-mono text-[10px] text-amber-200 ring-1 ring-zinc-800">
                      {secret}
                    </code>
                  ))}
                </div>
                <p className="mt-1 text-[11px] text-zinc-500">Secrets never travel in a bundle. Add them in Flow variables after importing.</p>
              </div>
            ) : null}

            {preview.capabilityWarnings.length > 0 ? (
              <ul id={`${id}-warnings`} className="flex flex-col gap-1">
                {preview.capabilityWarnings.map((warning) => (
                  <li key={warning} className="flex items-start gap-1.5 rounded-md bg-amber-950/30 px-2.5 py-1.5 text-xs text-amber-200 ring-1 ring-amber-900/50">
                    <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                    {warning}
                  </li>
                ))}
              </ul>
            ) : null}

            {preview.variableSpecs.length > 0 ? (
              <div id={`${id}-variables`} className="flex flex-col gap-1.5">
                <h3 className="text-xs font-semibold text-zinc-200">Variables</h3>
                {preview.variableSpecs.map((spec) => {
                  const inputId = `${id}-var-${spec.name}`;
                  const secret = spec.kind === "secret";
                  return (
                    <label key={spec.name} htmlFor={inputId} className="flex flex-col gap-0.5 text-[11px] text-zinc-400">
                      <span className="font-medium">
                        {spec.label || spec.name}
                        <code className="ml-1.5 font-mono text-[10px] text-zinc-600">{`{{${spec.name}}}`}</code>
                        {spec.required ? <span className="ml-1 text-rose-400">*</span> : null}
                      </span>
                      <input
                        id={inputId}
                        type={secret ? "password" : spec.kind === "number" ? "number" : spec.kind === "date" ? "date" : "text"}
                        className={inputClassName}
                        disabled={secret}
                        placeholder={secret ? "Add after import" : spec.defaultValue}
                        value={secret ? "" : (overrides[spec.name] ?? "")}
                        onChange={(event) => setOverrides((prev) => ({ ...prev, [spec.name]: event.target.value }))}
                      />
                      {spec.description ? <span className="text-zinc-600">{spec.description}</span> : null}
                    </label>
                  );
                })}
              </div>
            ) : null}
          </>
        ) : null}

        <div id={`${id}-actions`} className="flex flex-wrap items-center justify-end gap-2">
          <Button id={`${id}-cancel`} variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button id={`${id}-commit`} variant="primary" disabled={!canImport} onClick={() => void commit()}>
            {importing ? "Importing…" : "Import (Triggers Paused)"}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
