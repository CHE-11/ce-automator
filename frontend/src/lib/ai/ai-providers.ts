import type { AiProviderId } from "@type/browser";

export const AI_PROVIDERS: { id: AiProviderId; label: string }[] = [
  { id: "vercel", label: "Vercel AI Gateway" },
  { id: "local", label: "Local AI" },
];

export function providerName(provider: AiProviderId) {
  return AI_PROVIDERS.find((item) => item.id === provider)?.label ?? "Local AI";
}

export function remoteProvider(provider: AiProviderId) {
  return provider === "vercel";
}
