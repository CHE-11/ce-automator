import { useEffect, useState } from "react";
import { RotateCcw, X } from "lucide-react";
import { Button } from "@/components/Button";
import { IconButton } from "@/components/IconButton";
import { DEFAULT_AGENT_FONT, FONTS, normalizeAgentFont } from "@/lib/appearance";
import { aiKeyStatus, clearAiKey, listAiModels, setAiKey, testAiConnection } from "@/lib/browser-client";
import type { AiKeyStatus, AiProviderId, AiProviderSlot, BrowserSettings } from "@type/browser";
import { cn } from "@/lib/cn";
import { AI_PROVIDERS, remoteProvider } from "../../../../lib/ai/ai-providers";
import { modelAcceptsThinking } from "../../../../lib/ai/model-label";
import { SETTINGS_SECTIONS } from "../../settings-sections";
import { errorText, inputClass, matchesQuery, Row, Section, useReportMatch, useSettingChanged, useSettingVisible, type SettingsSectionProps } from "../../SettingsControls";
import { useAiModels } from "../../../../lib/ai/useAiModels";
import { AiModelPicker } from "./AiModelPicker";
import { SiteList } from "./AutomationSection";

const section = SETTINGS_SECTIONS.find((item) => item.id === "settings-ai")!;

const PROVIDER_LABEL = "Provider";
const PROVIDER_HINT = "Used for AI services. Price tracking works with no provider.";
const ENDPOINT_LABEL = "Endpoint";
const ENDPOINT_HINT = "An OpenAI-compatible base URL. A local server may omit the key.";
const MODEL_LABEL = "Model";
const THINKING_LABEL = "Thinking";
const THINKING_HINT = "How long the model thinks before it answers. Higher costs more.";
const THINKING_LEVELS = [
  { value: "", label: "Default" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
];
const KEY_LABEL = "API key";
/** Keep in step with `AI_INPUT_TOKENS_*` in settings.rs. */
const INPUT_TOKENS_MIN = 256;
const INPUT_TOKENS_MAX = 1_000_000;
const INPUT_TOKENS_DEFAULT = 32_768;
const INPUT_TOKENS_LABEL = "Max input tokens";
const INPUT_TOKENS_HINT = "How much of the prompt is sent. Older text and screenshots are left out to fit.";
/** Keep in step with `AI_OUTPUT_TOKENS_*` in settings.rs. */
const OUTPUT_TOKENS_MIN = 64;
const OUTPUT_TOKENS_MAX = 128_000;
const OUTPUT_TOKENS_DEFAULT = 4_096;
const OUTPUT_TOKENS_LABEL = "Max output tokens";
const OUTPUT_TOKENS_HINT = "How long a reply may be. On Claude, thinking raises a number under 8192. Higher costs more.";
const SUGGESTIONS_LABEL = "Agent suggestions";
const SUGGESTIONS_HINT = "Shown in the agent panel. Click one to fill in the task.";
const AGENT_FONT_LABEL = "Agent font";
const AGENT_FONT_HINT = "Typeface for the agent panel and ce://agent. Separate from the rest of the browser. Defaults to Atkinson Hyperlegible.";
const BLOCKED_LABEL = "Blocked sites";
const BLOCKED_HINT = "The agent says it isn't allowed and won't take questions or screenshots. These sites are blocked for automation too.";
const SUGGESTION_LIMIT = 12;

function keyLabel(provider: AiProviderId) {
  if (provider === "openai") {
    return "OPENAI_API_KEY";
  }
  if (provider === "claude") {
    return "ANTHROPIC_API_KEY";
  }
  return "API key";
}

function slotOf(settings: SettingsSectionProps["settings"], provider: AiProviderId): AiProviderSlot {
  return settings.aiProviders[provider];
}

export function AiSection({ settings, query, onUpdate, onError, onMatch }: SettingsSectionProps) {
  const provider = settings.aiProvider;
  const blockedSites = settings.aiBlockedSites ?? [];
  const slot = slotOf(settings, provider);
  const remote = remoteProvider(provider);
  const showEndpoint = provider === "custom" || provider === "local";
  const fetched = useAiModels(provider, remote);
  const [localModels, setLocalModels] = useState<string[]>([]);
  const modelHint = !remote
    ? "Model name on this server."
    : fetched.loading
      ? "Loading text models…"
      : fetched.error
        ? fetched.error
        : fetched.models.length === 0
          ? "No text models were returned."
          : "The six newest text models. $ is cheaper and $$$$ costs more.";
  const visible = matchesQuery(
    query,
    section.title,
    "tools",
    PROVIDER_LABEL,
    PROVIDER_HINT,
    ENDPOINT_LABEL,
    ENDPOINT_HINT,
    MODEL_LABEL,
    modelHint,
    THINKING_LABEL,
    THINKING_HINT,
    INPUT_TOKENS_LABEL,
    INPUT_TOKENS_HINT,
    OUTPUT_TOKENS_LABEL,
    OUTPUT_TOKENS_HINT,
    SUGGESTIONS_LABEL,
    SUGGESTIONS_HINT,
    AGENT_FONT_LABEL,
    AGENT_FONT_HINT,
    ...FONTS.map((font) => font.label),
    "hyperlegible",
    "atkinson",
    BLOCKED_LABEL,
    BLOCKED_HINT,
    ...blockedSites,
    KEY_LABEL,
    keyLabel(provider),
    "openai",
    "claude",
    "ollama",
    "assistant",
    "dpapi",
  );
  useReportMatch(section.id, visible, onMatch);
  const [draftKey, setDraftKey] = useState("");
  const [status, setStatus] = useState<AiKeyStatus | null>(null);
  const [testing, setTesting] = useState(false);
  const [testMessage, setTestMessage] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);

  useEffect(() => {
    let active = true;
    void aiKeyStatus(provider)
      .then((next) => {
        if (active) {
          setStatus(next);
        }
      })
      .catch(() => {
        if (active) {
          setStatus(null);
        }
      });
    return () => {
      active = false;
    };
  }, [provider]);

  if (!visible) {
    return null;
  }

  const updateSlot = (patch: Partial<AiProviderSlot>) => {
    onUpdate({
      aiProviders: {
        ...settings.aiProviders,
        [provider]: { ...slot, ...patch },
      },
    });
  };

  const refreshLocal = () => {
    void listAiModels()
      .then(setLocalModels)
      .catch(() => setLocalModels([]));
  };

  const saveKey = () => {
    const key = draftKey.trim();
    if (!key) {
      return;
    }
    void setAiKey(provider, key)
      .then((next) => {
        setStatus(next);
        setDraftKey("");
        setConfirmClear(false);
        setTestMessage("Saved on this computer.");
        onError(null);
        if (remote) {
          fetched.refresh();
        }
      })
      .catch((reason: unknown) => onError(errorText(reason)));
  };

  const clearKey = () => {
    void clearAiKey(provider)
      .then((next) => {
        setStatus(next);
        setConfirmClear(false);
        setTestMessage("");
        onError(null);
      })
      .catch((reason: unknown) => onError(errorText(reason)));
  };

  const test = () => {
    setTesting(true);
    setTestMessage("");
    void testAiConnection()
      .then(() => {
        setTestMessage("Connected.");
        onError(null);
        if (remote) {
          fetched.refresh();
        } else {
          refreshLocal();
        }
      })
      .catch((reason: unknown) => setTestMessage(errorText(reason)))
      .finally(() => setTesting(false));
  };

  const keyHint = status?.unreadable
    ? "The saved key could not be read on this computer. Clear it and enter the key again."
    : status?.hasKey
      ? `Saved on this computer${status.hint ? ` · ends in ${status.hint}` : ""}.`
      : status?.fromEnv
        ? `Using ${keyLabel(provider)} from this computer's environment.`
        : "Encrypted with Windows DPAPI for this Windows user. Never synced and never exported.";

  return (
    <Section id={section.id} title={section.title}>
      <Row id="settings-ai-provider" setting="aiProvider" label={PROVIDER_LABEL} hint={PROVIDER_HINT}>
        <select
          id="settings-ai-provider-input"
          className={inputClass}
          value={provider}
          onChange={(event) => {
            setTestMessage("");
            setConfirmClear(false);
            onUpdate({ aiProvider: event.target.value as AiProviderId });
          }}
        >
          {AI_PROVIDERS.map((item) => (
            <option id={`settings-ai-provider-${item.id}`} key={item.id} value={item.id}>
              {item.label}
            </option>
          ))}
        </select>
      </Row>
      {showEndpoint ? (
        <Row id="settings-ai-endpoint" setting="aiProviders" label={ENDPOINT_LABEL} hint={ENDPOINT_HINT}>
          <input
            id="settings-ai-endpoint-input"
            className={inputClass}
            value={slot.endpoint}
            spellCheck={false}
            onChange={(event) => updateSlot({ endpoint: event.target.value })}
          />
        </Row>
      ) : null}
      <Row id="settings-ai-model" setting="aiProviders" label={MODEL_LABEL} hint={modelHint}>
        <AiModelPicker
          id="settings-ai-model"
          value={slot.model}
          models={remote ? fetched.models : localModels}
          loading={remote && fetched.loading}
          remote={remote}
          onChange={(model) => updateSlot({ model })}
          onRefresh={remote ? fetched.refresh : refreshLocal}
          onFocus={remote ? undefined : refreshLocal}
        />
      </Row>
      {modelAcceptsThinking(provider, slot.model) ? (
        <Row id="settings-ai-thinking" setting="aiProviders" label={THINKING_LABEL} hint={THINKING_HINT} search={["reasoning", "effort"]}>
          <select
            id="settings-ai-thinking-input"
            className={inputClass}
            value={THINKING_LEVELS.some((level) => level.value === slot.thinking) ? slot.thinking : ""}
            onChange={(event) => updateSlot({ thinking: event.target.value })}
          >
            {THINKING_LEVELS.map((level) => (
              <option id={`settings-ai-thinking-${level.value || "default"}`} key={level.label} value={level.value}>
                {level.label}
              </option>
            ))}
        </select>
      </Row>
      ) : null}
      <TokenLimit
        id="settings-ai-input-tokens"
        label={INPUT_TOKENS_LABEL}
        hint={INPUT_TOKENS_HINT}
        setting="aiMaxInputTokens"
        value={settings.aiMaxInputTokens ?? INPUT_TOKENS_DEFAULT}
        min={INPUT_TOKENS_MIN}
        max={INPUT_TOKENS_MAX}
        onChange={(aiMaxInputTokens) => onUpdate({ aiMaxInputTokens })}
      />
      <TokenLimit
        id="settings-ai-output-tokens"
        label={OUTPUT_TOKENS_LABEL}
        hint={OUTPUT_TOKENS_HINT}
        setting="aiMaxOutputTokens"
        value={settings.aiMaxOutputTokens ?? OUTPUT_TOKENS_DEFAULT}
        min={OUTPUT_TOKENS_MIN}
        max={OUTPUT_TOKENS_MAX}
        onChange={(aiMaxOutputTokens) => onUpdate({ aiMaxOutputTokens })}
      />
      <AgentFontPicker settings={settings} onUpdate={onUpdate} />
      <AgentSuggestions settings={settings} onUpdate={onUpdate} />
      <SiteList
        id="settings-ai-blocked"
        label={BLOCKED_LABEL}
        hint={BLOCKED_HINT}
        empty="No sites are blocked for AI."
        sites={blockedSites}
        onChange={(aiBlockedSites) => onUpdate({ aiBlockedSites })}
      />
      <Row id="settings-ai-key" setting="aiProvider" label={keyLabel(provider)} hint={keyHint}>
        <div id="settings-ai-key-row" className="flex flex-col gap-2">
          <input
            id="settings-ai-key-input"
            className={inputClass}
            type="password"
            value={draftKey}
            autoComplete="off"
            placeholder={status?.hasKey ? "Key saved" : ""}
            onChange={(event) => setDraftKey(event.target.value)}
          />
          <div id="settings-ai-key-actions" className="flex flex-wrap gap-2">
            <Button id="settings-ai-key-set" size="sm" variant="primary" disabled={!draftKey.trim()} onClick={saveKey}>
              Set
            </Button>
            {confirmClear ? (
              <>
                <Button id="settings-ai-key-clear-confirm" size="sm" variant="destructive" onClick={clearKey}>
                  Clear saved key
                </Button>
                <Button id="settings-ai-key-clear-cancel" size="sm" variant="ghost" onClick={() => setConfirmClear(false)}>
                  Cancel
                </Button>
              </>
            ) : (
              <Button id="settings-ai-key-clear" size="sm" variant="ghost" disabled={!status?.hasKey && !status?.unreadable} onClick={() => setConfirmClear(true)}>
                Clear
              </Button>
            )}
            <Button id="settings-ai-test" size="sm" variant="outline" disabled={testing} onClick={test}>
              {testing ? "Testing…" : "Test connection"}
            </Button>
          </div>
          {testMessage ? (
            <p id="settings-ai-test-message" className="text-xs text-zinc-300">
              {testMessage}
            </p>
          ) : null}
          <p id="settings-ai-key-privacy" className="text-xs text-zinc-500">
            Encrypted with Windows DPAPI for this Windows user, never synced, never exported.
          </p>
        </div>
      </Row>
    </Section>
  );
}

function TokenLimit({
  id,
  label,
  hint,
  setting,
  value,
  min,
  max,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  setting: "aiMaxInputTokens" | "aiMaxOutputTokens";
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => {
    setDraft(String(value));
  }, [value]);
  const commit = () => {
    const parsed = Math.round(Number(draft));
    const next = Number.isFinite(parsed) ? Math.min(max, Math.max(min, parsed)) : value;
    setDraft(String(next));
    if (next !== value) {
      onChange(next);
    }
  };
  return (
    <Row id={id} setting={setting} label={label} hint={hint} search={["tokens", "context", "length"]}>
      <input
        id={`${id}-input`}
        className={cn(inputClass, "text-right")}
        type="number"
        inputMode="numeric"
        min={min}
        max={max}
        step={1}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.currentTarget.blur();
          }
        }}
      />
    </Row>
  );
}

function AgentFontPicker({ settings, onUpdate }: { settings: SettingsSectionProps["settings"]; onUpdate: SettingsSectionProps["onUpdate"] }) {
  const labels = FONTS.map((font) => font.label);
  const visible = useSettingVisible(AGENT_FONT_LABEL, AGENT_FONT_HINT, ...labels, "agent", "hyperlegible", "atkinson");
  const { changed, reset } = useSettingChanged(["agentFont"]);
  if (!visible) {
    return null;
  }
  const selected = normalizeAgentFont(settings.agentFont);
  return (
    <div id="settings-agent-font" className="px-5 py-3">
      <div id="settings-agent-font-heading" className="mb-1 flex items-center gap-2">
        <div id="settings-agent-font-label" className="text-sm text-zinc-100">
          {AGENT_FONT_LABEL}
        </div>
        {changed ? (
          <span
            id="settings-agent-font-changed"
            role="img"
            aria-label="Changed from default"
            title="Changed from default"
            className="size-1.5 shrink-0 rounded-full bg-sky-400"
          />
        ) : null}
        {changed && reset ? (
          <IconButton
            id="settings-agent-font-reset"
            label={`Reset ${AGENT_FONT_LABEL} to default`}
            className="size-7 opacity-60 hover:opacity-100 focus-visible:opacity-100"
            onClick={reset}
          >
            <RotateCcw id="settings-agent-font-reset-icon" aria-hidden />
          </IconButton>
        ) : null}
      </div>
      <p id="settings-agent-font-hint" className="mb-3 text-xs text-zinc-500">
        {AGENT_FONT_HINT}
      </p>
      <div id="settings-agent-font-options" className="flex flex-wrap gap-2">
        {FONTS.map((font) => {
          const active = selected === font.id;
          return (
            <button
              key={font.id}
              id={`settings-agent-font-${font.id}`}
              type="button"
              aria-pressed={active}
              className={cn(
                "h-8 rounded-md border px-3 text-sm",
                active ? "border-sky-500 text-zinc-100" : "border-zinc-700 text-zinc-300 hover:border-zinc-500",
              )}
              style={{ fontFamily: font.stack }}
              onClick={() => onUpdate({ agentFont: font.id })}
            >
              {font.label}
              {font.id === DEFAULT_AGENT_FONT ? (
                <span id={`settings-agent-font-${font.id}-default`} className="ml-1 text-[10px] text-zinc-500">
                  default
                </span>
              ) : null}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function AgentSuggestions({ settings, onUpdate }: { settings: BrowserSettings; onUpdate: SettingsSectionProps["onUpdate"] }) {
  const suggestions = settings.agentSuggestions ?? [];
  const [draft, setDraft] = useState("");
  const { changed, reset } = useSettingChanged(["agentSuggestions"]);
  const visible = useSettingVisible(SUGGESTIONS_LABEL, SUGGESTIONS_HINT, "Add", draft, ...suggestions);
  if (!visible) {
    return null;
  }
  const full = suggestions.length >= SUGGESTION_LIMIT;
  const add = () => {
    const text = draft.trim();
    if (!text || full || suggestions.includes(text)) {
      return;
    }
    onUpdate({ agentSuggestions: [...suggestions, text] });
    setDraft("");
  };
  return (
    <div id="settings-ai-suggestions" className="px-5 py-3">
      <div id="settings-ai-suggestions-heading" className="flex items-center gap-2">
        <div id="settings-ai-suggestions-label" className="text-sm text-zinc-100">
          {SUGGESTIONS_LABEL}
        </div>
        {changed && reset ? (
          <IconButton id="settings-ai-suggestions-reset" label="Reset agent suggestions to default" className="size-7" onClick={reset}>
            <RotateCcw id="settings-ai-suggestions-reset-icon" aria-hidden />
          </IconButton>
        ) : null}
      </div>
      <div id="settings-ai-suggestions-hint" className="mb-2 text-xs text-zinc-500">
        {SUGGESTIONS_HINT}
      </div>
      <div id="settings-ai-suggestions-add" className="mb-2 flex gap-2">
        <input
          id="settings-ai-suggestions-input"
          value={draft}
          placeholder="Add a suggestion"
          className={cn(inputClass, "min-w-0 flex-1")}
          disabled={full}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
        />
        <Button id="settings-ai-suggestions-add-button" size="sm" disabled={full || !draft.trim()} onClick={add}>
          Add
        </Button>
      </div>
      {suggestions.length === 0 ? (
        <div id="settings-ai-suggestions-empty" className="text-xs text-zinc-500">
          No suggestions. The agent panel hides the list.
        </div>
      ) : (
        <ul id="settings-ai-suggestions-list" className="flex flex-col gap-1">
          {suggestions.map((suggestion, index) => (
            <SuggestionRow
              key={`${index}-${suggestion}`}
              id={`settings-ai-suggestions-${index}`}
              value={suggestion}
              onCommit={(next) => {
                if (suggestions.some((item, at) => at !== index && item === next)) {
                  return;
                }
                onUpdate({ agentSuggestions: suggestions.map((item, at) => (at === index ? next : item)) });
              }}
              onRemove={() => onUpdate({ agentSuggestions: suggestions.filter((_, at) => at !== index) })}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

function SuggestionRow({ id, value, onCommit, onRemove }: { id: string; value: string; onCommit: (next: string) => void; onRemove: () => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => {
    setDraft(value);
  }, [value]);
  return (
    <li id={id} className="flex items-center gap-1">
      <input
        id={`${id}-input`}
        value={draft}
        className={cn(inputClass, "min-w-0 flex-1")}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={() => {
          const next = draft.trim();
          if (!next || next === value) {
            setDraft(value);
            return;
          }
          onCommit(next);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            event.currentTarget.blur();
          }
        }}
      />
      <IconButton id={`${id}-remove`} label="Remove suggestion" onClick={onRemove}>
        <X id={`${id}-remove-icon`} aria-hidden />
      </IconButton>
    </li>
  );
}
