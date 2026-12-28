import { useEffect, useState } from "react";
import type { AiKeyStatus, AiProviderId } from "@type/browser";
import { aiKeyStatus, clearAiKey, setAiKey, testAiConnection } from "@/lib/browser-client";
import { errorText } from "@/features/Settings/SettingsControls";

/** The settings panel remounts on provider changes, including while validation is pending. */
export function useAiCredentials(provider: AiProviderId) {
  const gateway = provider === "vercel";
  const [status, setStatus] = useState<AiKeyStatus | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(true);
  const [verified, setVerified] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  useEffect(() => {
    let active = true;
    void aiKeyStatus(provider)
      .then(async (next) => {
        if (!active) return;
        setStatus(next);
        if (gateway && (next.hasKey || next.fromEnv)) {
          await testAiConnection(provider);
          if (active) setVerified(true);
        }
      })
      .catch((reason: unknown) => {
        if (active) setError(errorText(reason));
      })
      .finally(() => {
        if (active) setBusy(false);
      });
    return () => {
      active = false;
    };
  }, [gateway, provider]);

  const edit = (value: string) => {
    setDraft(value);
    setMessage("");
    setError("");
  };

  const run = async (action: "save" | "clear" | "test") => {
    if (busy) return false;
    setBusy(true);
    setMessage("");
    setError("");
    if (action !== "save") setVerified(false);
    try {
      if (action === "clear") {
        const next = await clearAiKey(provider);
        setStatus(next);
        setDraft("");
        if (gateway && next.fromEnv) {
          await testAiConnection(provider);
          setVerified(true);
        }
      } else if (action === "save") {
        // The native command checks a Gateway key before replacing the saved key.
        setStatus(await setAiKey(provider, draft.trim()));
        setDraft("");
        setVerified(gateway);
        if (!gateway) setMessage("Saved on this computer.");
      } else {
        await testAiConnection(provider);
        setVerified(gateway);
        if (!gateway) setMessage("Connected.");
      }
      return true;
    } catch (reason) {
      setError(errorText(reason));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const validated = verified && !draft.trim() && !busy;
  return { gateway, status, draft, busy, error, message, validated, edit, run };
}
