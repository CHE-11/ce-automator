import { useEffect, useState } from "react";
import type { DeskDriveIconResult, DeskDriveTargeting, DeskDriveTargetingStatus } from "@type/browser";
import { benchmarkDeskDriveGrounding, deskDriveTargetingStatus, testDeskDriveGrounding } from "@/lib/browser-client";
import { DeskDriveSwitch, field } from "./DeskDriveControls";

const outcomes: Record<DeskDriveIconResult["outcome"], string> = {
  hit: "Inside target", miss: "Outside target", absent: "Correctly absent",
  falsePositive: "Selected a missing icon", unresolved: "No match",
  invalid: "Invalid position", error: "Request or response failed",
};

export function TargetingSettings({ profile, change }: {
  profile: DeskDriveTargeting;
  change: (value: DeskDriveTargeting) => void;
}) {
  const [status, setStatus] = useState<DeskDriveTargetingStatus>();
  const [result, setResult] = useState("");
  const [testing, setTesting] = useState<"connection" | "icons" | null>(null);
  const [rows, setRows] = useState<DeskDriveIconResult[]>([]);
  useEffect(() => {
    void deskDriveTargetingStatus().then(setStatus).catch(() => setResult("Unable to check local services."));
  }, []);
  function update(patch: Partial<DeskDriveTargeting>) {
    setResult("");
    setRows([]);
    change({ ...profile, ...patch });
  }
  async function test(kind: "connection" | "icons") {
    setTesting(kind);
    setRows([]);
    try {
      if (kind === "icons") {
        const scores = await benchmarkDeskDriveGrounding(profile);
        setRows(scores);
        const correct = scores.filter(row => row.outcome === "hit" || row.outcome === "absent").length;
        setResult(`${correct} of ${scores.length} generated cases correct. Live desktop accuracy is unmeasured.`);
      } else {
        await testDeskDriveGrounding(profile);
        setResult("Connected. The model accepted a text request.");
      }
    } catch (error) {
      setResult(String(error));
    } finally {
      setTesting(null);
    }
  }
  const configured = !!profile.model.trim() && !!profile.endpoint.trim();
  return <>
    <h2 className="font-semibold text-white">Local targeting</h2>
    <p id="targeting-automation">Windows UI Automation {status ? status.automation ? "available" : "unavailable" : "checking"}. Manage control lookup and click checks in Performance.</p>
    <label className="flex items-center justify-between gap-4">Accessibility lookup limit (ms)
      <input className={field} id="targeting-budget" type="number" min={50} max={1500} value={profile.automationMs}
        onChange={e => update({ automationMs: Number(e.target.value) })} />
    </label>
    <DeskDriveSwitch id="targeting-ocr" label="Read visible labels with Windows OCR" checked={profile.ocr} onChange={ocr => update({ ocr })} />
    <p id="targeting-ocr-status" className="text-zinc-400">{!status ? "Checking OCR availability" : status.ocr ? "Windows OCR is available. Recognition runs on this device." : "Windows OCR is unavailable. Check Windows language support."}</p>
    <h2 className="border-t border-zinc-800 pt-5 font-semibold text-white">Visual grounding</h2>
    <p className="text-zinc-400">Optional OpenAI-compatible server for controls local lookup cannot identify. Leave either field empty to disable it. The connection test sends only text.</p>
    <fieldset disabled={testing !== null} className="grid gap-4">
      <label className="grid gap-2">Endpoint
        <input id="targeting-endpoint" className={field} placeholder="http://127.0.0.1:8080/v1" value={profile.endpoint}
          onChange={e => update({ endpoint: e.target.value.trim(), allowRemote: false })} />
      </label>
      <label className="grid gap-2">Grounding model
        <input id="targeting-model" className={field} placeholder="Model served by your endpoint" value={profile.model}
          onChange={e => update({ model: e.target.value.trim() })} />
      </label>
      <DeskDriveSwitch id="targeting-remote" label="Allow sending target images to this remote HTTPS endpoint"
        checked={profile.allowRemote} onChange={allowRemote => update({ allowRemote })} />
      <p id="targeting-icon-help" className="text-zinc-400">Test icons sends five generated toolbar images to the selected server, including one with a missing target. It never captures your screen or moves the pointer.</p>
      <div className="flex flex-wrap gap-2">
        <button id="targeting-test" className="rounded-md border border-white/10 bg-white/5 px-3 py-2 hover:bg-white/10 disabled:opacity-40"
          disabled={!configured} onClick={() => void test("connection")}>Test connection</button>
        <button id="targeting-test-icons" aria-describedby="targeting-icon-help" className="rounded-md border border-white/10 bg-white/5 px-3 py-2 hover:bg-white/10 disabled:opacity-40"
          disabled={!configured} onClick={() => void test("icons")}>Test icons</button>
      </div>
    </fieldset>
    <p id="targeting-connection" role="status">{testing === "icons" ? "Testing five generated icon cases…" : testing ? "Checking connection" : result || (configured ? "Configured. Connection untested." : "Disabled. Local targeting remains available.")}</p>
    {rows.length > 0 && <table id="targeting-icon-results" className="w-full text-left text-sm tabular-nums">
      <thead className="text-zinc-400"><tr><th>Icon</th><th>Result</th><th className="text-right">Elapsed</th></tr></thead>
      <tbody>{rows.map(row => <tr key={row.icon} className="border-t border-white/10">
        <td className="py-2">{row.icon}</td>
        <td className={row.outcome === "hit" || row.outcome === "absent" ? "text-emerald-300" : "text-amber-300"}>{outcomes[row.outcome]}</td>
        <td className="text-right">{row.elapsedMs} ms</td>
      </tr>)}</tbody>
    </table>}
    <p className="text-zinc-400">DeskDrive checks the foreground window and target before input, asks about ambiguous controls and reports unverified results.</p>
  </>;
}
