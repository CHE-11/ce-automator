import { useCallback, useEffect, useState } from "react";
import type { AiProviderId, GatewayModel, ModelPrice } from "@type/browser";
import { aiModelPrices, gatewayCatalog, listAiModelsForProvider } from "@/lib/browser-client";
import { errorText } from "@/features/Settings/SettingsControls";

/** Both Settings model pickers share this request. Local servers load on focus. */
export function useAiModels(provider: AiProviderId, validated: boolean) {
  const locked = provider === "vercel" && !validated;
  const [models, setModels] = useState<string[]>([]);
  const [gateway, setGateway] = useState<GatewayModel[]>([]);
  const [prices, setPrices] = useState<Record<string, ModelPrice>>({});
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision((value) => value + 1), []);

  useEffect(() => {
    if (provider === "local" && !revision) {
      setModels([]);
      setError("");
      setLoading(false);
      return;
    }
    let active = true;
    setLoading(true);
    setError("");
    const request = provider === "vercel"
      ? gatewayCatalog().then((rows) => {
          if (active) setGateway(rows);
          return rows.filter((row) => row.supported).map((row) => row.id);
        })
      : listAiModelsForProvider(provider);
    void request
      .then((next) => {
        if (active) setModels(next);
      })
      .catch((reason: unknown) => {
        if (!active) return;
        if (provider === "local") setModels([]);
        setError(errorText(reason));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [provider, revision]);

  useEffect(() => {
    setPrices({});
    if (locked || !models.length) return;
    let active = true;
    void aiModelPrices(models)
      .then((next) => {
        if (active) setPrices(next);
      })
      .catch(() => {
        // Price estimates are optional. Keep the model list usable offline.
      });
    return () => {
      active = false;
    };
  }, [locked, models]);

  return { models, gateway, prices, locked, loading, error, refresh };
}
