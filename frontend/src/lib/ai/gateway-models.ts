import type { GatewayModel } from "@type/browser";
import type { GatewayFilters, GatewaySort } from "@/types/GatewayFilters";

// Gateway publishes inference regions, but no creator headquarters.
// Leave unrecognized creators unknown rather than inferring HQ from hosting.
const headquarters = new Map<string, string>();
for (const [code, providers] of Object.entries({
  US: "amazon anthropic assemblyai baseten cerebras deepinfra deepgram fireworks fish-audio google groq heygen inference-net inworld langchain liquid meta microsoft morph nace-ai nvidia openai parallel perplexity recursive reflection scaledown spacexai subquadratic thinkingmachines togetherai topaz typesafe-ai vercel voyage xai",
  CN: "alibaba deepseek inclusionai klingai meituan minimax moonshotai qwen stepfun tencent xiaomi zai",
  JP: "sakana",
  CA: "cohere",
  DE: "bfl",
  FR: "mistral",
  KR: "upstage",
  GB: "recraft",
  IL: "ai21",
})) {
  for (const provider of providers.split(" ")) headquarters.set(provider, code);
}

const countries = new Intl.DisplayNames("en", { type: "region" });
export function regionName(region: string) {
  return /^[a-z]{2}$/i.test(region) ? countries.of(region.toUpperCase()) ?? region : region;
}

export function modelHq(provider: string) {
  const code = headquarters.get(provider);
  if (code === "US") return "USA";
  return code ? regionName(code) : "Unknown";
}

export function capabilityName(tag: string) {
  return tag.replaceAll("-", " ").replace(/^./, (letter) => letter.toUpperCase());
}

export const emptyFilters: GatewayFilters = {
  query: "", provider: [], hq: [], status: [], noTraining: [], zdr: [], region: [], capability: [],
};

function matches(selected: string[], value: string) {
  return !selected.length || selected.includes(value);
}

export function nextGatewaySort(current: GatewaySort | null, column: GatewaySort["column"]): GatewaySort | null {
  if (current?.column !== column) return { column, direction: "ascending" };
  return current.direction === "ascending" ? { column, direction: "descending" } : null;
}

const collator = new Intl.Collator("en", { numeric: true, sensitivity: "base" });

export function gatewayModelName(id: string) {
  return id.slice(id.indexOf("/") + 1) || id;
}

function sortValue(row: GatewayModel, column: GatewaySort["column"], hidden: Set<string>) {
  switch (column) {
    case "enabled": return hidden.has(row.id) ? "0" : "1";
    case "provider": return row.provider;
    case "model": return gatewayModelName(row.id);
    case "hq": return modelHq(row.provider);
    case "noTraining":
    case "zdr": return String(["none", "some", "all"].indexOf(row[column]));
    case "regions": return row.regions.join(", ");
    case "tags": return String(row.tags.length);
  }
}

export function groupModels(rows: GatewayModel[], hidden: Set<string>, filters: GatewayFilters, group: string[], sort: GatewaySort | null = null) {
  const groups = new Map<string, GatewayModel[]>();
  const needle = filters.query.trim().toLowerCase();
  for (const row of rows) {
    const hq = modelHq(row.provider);
    const status = hidden.has(row.id) ? "disabled" : "enabled";
    if (!matches(filters.hq, hq) || !matches(filters.provider, row.provider)) continue;
    if (!matches(filters.status, status)) continue;
    if (!matches(filters.noTraining, row.noTraining) || !matches(filters.zdr, row.zdr)) continue;
    if (filters.region.length && !filters.region.some((region) => row.regions.includes(region))) continue;
    if (!filters.capability.every((tag) => row.tags.includes(tag))) continue;
    const hqSearch = hq === "USA" ? "USA United States" : hq;
    if (needle && ![row.id, row.name, row.provider, row.kind, hqSearch].some((v) => v.toLowerCase().includes(needle))) continue;
    const key = group.map((field) => field === "hq" ? hq : row.provider).join(" / ");
    const models = groups.get(key) ?? [];
    models.push(row);
    groups.set(key, models);
  }
  const result = [...groups].sort(([a], [b]) => a.localeCompare(b));
  if (!sort) return result;
  const direction = sort.direction === "ascending" ? 1 : -1;
  const compare = (a: GatewayModel, b: GatewayModel) => direction * collator.compare(
    sortValue(a, sort.column, hidden), sortValue(b, sort.column, hidden),
  );
  for (const [, models] of result) models.sort(compare);
  // HQ is constant within each provider or country group.
  if (sort.column === "hq" || (sort.column === "provider" && group.includes("provider"))) {
    result.sort(([, a], [, b]) => compare(a[0], b[0]));
  }
  return result;
}
