import { useState } from "react";
import { Button } from "@/components/Button";
import type { useAiCredentials } from "@/lib/ai/useAiCredentials";
import { cn } from "@/lib/cn";
import { inputClass, Row } from "../../SettingsControls";

export function AiCredentials({
  credentials, onLocalTest,
}: {
  credentials: ReturnType<typeof useAiCredentials>;
  onLocalTest: () => void;
}) {
  const [confirmClear, setConfirmClear] = useState(false);
  const { gateway, status, draft, busy, validated, error, message, edit, run } = credentials;
  const saved = status?.hasKey || status?.unreadable;
  const canTest = status?.hasKey || status?.fromEnv;
  const label = gateway ? "Vercel AI Gateway API key" : "Local API key (optional)";
  const hint = status?.unreadable
    ? "The saved key is unreadable. Clear it or enter a replacement."
    : status?.hasKey
      ? `Saved on this computer${status.hint ? ` · ends in ${status.hint}` : ""}.`
      : status?.fromEnv
        ? "Using AI_GATEWAY_API_KEY from this computer."
        : "Keys are encrypted for your Windows account and never synced.";
  const submit = () => {
    setConfirmClear(false);
    if (draft.trim()) void run("save");
    else if (gateway && canTest) void run("test");
  };

  return (
    <Row id="settings-ai-key" label={label} hint={hint} search={["credentials", "validate", "dpapi"]}>
      <div id="settings-ai-key-row" className="flex w-full flex-col gap-2">
        <input
          id="settings-ai-key-input"
          aria-label={label}
          className={inputClass}
          type="password"
          value={draft}
          autoComplete="off"
          spellCheck={false}
          disabled={busy && !status}
          readOnly={busy}
          placeholder={saved ? "Enter a replacement key" : "Enter API key"}
          onChange={(event) => {
            setConfirmClear(false);
            edit(event.target.value);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              submit();
            }
          }}
        />
        <div id="settings-ai-key-actions" className="flex flex-wrap gap-2">
          <Button
            id="settings-ai-key-set"
            size="sm"
            variant="primary"
            disabled={busy || (!draft.trim() && !(gateway && canTest))}
            onClick={submit}
          >
            {gateway ? (draft.trim() || !canTest ? "Validate and save" : "Validate key") : "Set"}
          </Button>
          {confirmClear ? (
            <>
              <Button id="settings-ai-key-clear-confirm" size="sm" variant="destructive" disabled={busy} onClick={() => {
                setConfirmClear(false);
                void run("clear");
              }}>
                Clear saved key
              </Button>
              <Button id="settings-ai-key-clear-cancel" size="sm" variant="ghost" onClick={() => setConfirmClear(false)}>
                Cancel
              </Button>
            </>
          ) : saved ? (
            <Button id="settings-ai-key-clear" size="sm" variant="ghost" disabled={busy} onClick={() => setConfirmClear(true)}>
              Clear
            </Button>
          ) : null}
          {!gateway && (
            <Button id="settings-ai-test" size="sm" variant="outline" disabled={busy || !!draft.trim()} onClick={async () => {
              if (await run("test")) onLocalTest();
            }}>
              Test connection
            </Button>
          )}
        </div>
        <p
          id="settings-ai-test-message"
          role="status"
          className={cn("text-xs empty:hidden", error ? "text-red-400" : validated ? "text-emerald-400" : "text-zinc-300")}
        >
          {busy ? (gateway ? "Checking credentials…" : "Checking…") : error || (validated ? "API key validated." : message)}
        </p>
      </div>
    </Row>
  );
}
