import { useEffect, useRef, useState } from "react";
import type { DeskDriveMicResult } from "@type/browser";
import { deskDrive, onDeskDriveMicTest } from "@/lib/browser-client";

export function MicrophoneTest({ microphone, disabled, buttonClass, onPlayback }: {
  microphone: string;
  disabled: boolean;
  buttonClass: string;
  onPlayback: () => void;
}) {
  const current = useRef<number | null>(null);
  const [running, setRunning] = useState(false);
  const [result, setResult] = useState<Partial<DeskDriveMicResult> | null>(null);

  useEffect(() => () => {
    const id = current.current;
    current.current = null;
    if (id !== null) void deskDrive("stopMeter", id).catch(() => {});
  }, []);

  async function test() {
    if (current.current !== null) return;
    const id = Date.now();
    current.current = id;
    setRunning(true);
    setResult({});
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await onDeskDriveMicTest(update => {
        if (current.current === id && update.id === id) {
          setResult(previous => ({ ...previous, ...update }));
        }
      });
      if (current.current !== id) return;
      const final = await deskDrive("meter", id, microphone);
      if (current.current === id) setResult(final);
    } catch (error) {
      if (current.current === id) setResult(previous => ({ ...previous, error: String(error) }));
    } finally {
      unlisten?.();
      if (current.current === id) {
        current.current = null;
        setRunning(false);
      }
    }
  }

  return (
    <div id="desk-drive-test-area" className="grid min-w-0 gap-3">
      <div id="desk-drive-tests" className="flex flex-wrap gap-2">
        <button id="desk-drive-mic-test" type="button" className={buttonClass}
          disabled={disabled || running} onClick={() => void test()} aria-describedby="desk-drive-mic-hint">
          {running ? result?.peak === undefined ? "Listening…" : "Transcribing…" : "Test microphone"}
        </button>
        <button id="desk-drive-output-test" type="button" className={buttonClass}
          disabled={disabled || running} onClick={onPlayback}>Play test tone</button>
      </div>
      <p id="desk-drive-mic-hint" className="text-xs text-zinc-400">
        The test sends three seconds of audio to your saved speech model.
      </p>
      {result && (
        <div id="desk-drive-mic-result" className="grid gap-2 rounded-lg border border-zinc-800 bg-zinc-950 p-3">
          <div id="desk-drive-transcript-heading" className="flex justify-between gap-2 text-xs text-zinc-400">
            <span id="desk-drive-transcript-label">Transcript</span>
            {result.peak !== undefined && <span id="desk-drive-mic-peak">Peak {result.peak}%</span>}
          </div>
          <output id="desk-drive-transcript" aria-labelledby="desk-drive-transcript-label"
            className="whitespace-pre-wrap break-words text-zinc-100">
            {result.text || (!result.error && (running
              ? result.peak === undefined ? "Speak now…" : "Waiting for transcription…"
              : "No speech detected. Try speaking closer to the microphone."))}
          </output>
          {result.error && <p id="desk-drive-mic-error" role="alert" className="text-sm text-amber-300">{result.error}</p>}
        </div>
      )}
    </div>
  );
}
