import type { ModelPrice } from "@type/browser";

export type ModelPickerProps = {
  id: string;
  value: string;
  /** Model used when `value` is blank. */
  fallback?: string;
  fallbackPrice?: ModelPrice | null;
  catalog: { models: string[]; prices: Record<string, ModelPrice>; loading: boolean };
  disabled?: boolean;
  disabledModels?: string[];
  onOpen?: () => void;
  onRefresh?: () => void;
  placement?: "above" | "auto";
  triggerClassName?: string;
  provider: string;
  /** `low`, `medium`, `high`, or blank for the provider default. */
  thinking: string;
  onChange: (model: string) => void;
  onThinking: (thinking: string) => void;
  className?: string;
};

export type ModelChoice = { value: string; label: string; detail: string; price: string };
