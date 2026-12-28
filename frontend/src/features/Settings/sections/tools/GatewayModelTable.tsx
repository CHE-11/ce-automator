import { useLayoutEffect, useRef, useState } from "react";
import { ArrowUpDown, ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import type { GatewayFilterKey, GatewaySort } from "@/types/GatewayFilters";
import { GatewayFilter } from "./GatewayFilter";
import { IconButton } from "@/components/IconButton";
import { cn } from "@/lib/cn";
import { capabilityName, emptyFilters, gatewayModelName, groupModels, modelHq, nextGatewaySort, regionName } from "@/lib/ai/gateway-models";
import type { useAiModels } from "@/lib/ai/useAiModels";
import { inputClass, useSettingVisible, type SettingsSectionProps } from "../../SettingsControls";

export const gatewaySearch = ["Gateway models", "enable", "disable", "provider", "HQ country", "no training", "ZDR", "regional inference country", "capabilities"];
const coverage: Record<string, string> = { all: "All", some: "Some", none: "None" };
const actions = "rounded px-2 py-1 text-xs text-sky-400 hover:bg-sky-500/10 disabled:text-zinc-500 disabled:hover:bg-transparent";

const columns: [GatewaySort["column"], string, string][] = [
  ["enabled", "Enabled", "w-[11%]"], ["provider", "Provider", "w-[13%]"],
  ["model", "Model", "w-[18%]"], ["hq", "HQ", "w-[11%]"],
  ["noTraining", "No Training", "w-[12%]"], ["zdr", "ZDR", "w-[8%]"],
  ["regions", "Inference", "w-[12%]"], ["tags", "Capabilities", "w-[15%]"],
];

export function GatewayModelTable({ settings, onUpdate, fetched }: Pick<SettingsSectionProps, "settings" | "onUpdate"> & {
  fetched: ReturnType<typeof useAiModels>;
}) {
  const [filters, setFilters] = useState(emptyFilters);
  const [group, setGroup] = useState(["provider"]);
  const [sort, setSort] = useState<GatewaySort | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    scroll.current?.scrollTo({ top: 0 });
  }, [group, filters, sort]);
  const visible = useSettingVisible(...gatewaySearch);
  if (!visible) return null;

  const { gateway, loading, error, refresh } = fetched;
  const rows = gateway.filter((row) => row.supported);
  const current = settings.aiProviders.vercel.model.toLowerCase();
  const hidden = new Set(settings.disabledGatewayModels ?? []);
  const groups = groupModels(rows, hidden, filters, group, sort);
  const shown = groups.flatMap(([, models]) => models);
  const editable = shown.filter((row) => row.id.toLowerCase() !== current);
  const change = (ids: string[], enabled: boolean) => {
    const next = new Set(hidden);
    for (const id of ids) {
      if (enabled) next.delete(id);
      else next.add(id);
    }
    onUpdate({ disabledGatewayModels: [...next] });
  };
  const options = (values: string[], format = (value: string) => value) =>
    Object.fromEntries([...new Set(values)].sort((a, b) => format(a).localeCompare(format(b))).map((key) => [key, format(key)]));
  const bind = (name: GatewayFilterKey) => ({
    name, value: filters[name], onChange: (value: string[]) => setFilters({ ...filters, [name]: value }),
  });

  return (
    <div id="settings-gateway-models" className="min-w-0 space-y-3 px-5 py-4">
      <div id="gateway-heading" className="flex items-center gap-2">
        <h3 id="gateway-title" className="text-sm font-medium text-zinc-100">Gateway models</h3>
        <span id="gateway-count" role="status" className="text-xs tabular-nums text-zinc-400">
          {loading ? "Loading…" : `${shown.length} of ${rows.length}`}
        </span>
        <IconButton id="gateway-refresh" className="ml-auto size-7" label="Refresh Gateway models" disabled={loading} onClick={refresh}>
          <RefreshCw id="gateway-refresh-icon" className={cn("size-4", loading && "animate-spin")} aria-hidden />
        </IconButton>
      </div>
      <p id="gateway-help" className="text-xs leading-5 text-zinc-400">
        Enable models for the Settings and Agent pickers. Choose another default before disabling the current one.
        Filters describe available providers and do not change request routing.
      </p>
      {error && <p id="gateway-error" role="alert" className="text-xs text-amber-400">{error} {rows.length ? "Showing the previous catalog." : "Use refresh to retry."}</p>}
      {!rows.length && !loading && !error && <p id="gateway-empty" className="text-xs text-zinc-400">Gateway returned no supported models.</p>}
      {rows.length > 0 && (
        <>
          <div id="gateway-filters" className="grid grid-cols-2 items-end gap-2 lg:grid-cols-4">
            <input id="gateway-search" type="search" className={cn(inputClass, "col-span-full text-xs")} placeholder="Search models, providers or HQ countries" aria-label="Search Gateway models"
              value={filters.query} onChange={(e) => setFilters({ ...filters, query: e.target.value })} />
            <GatewayFilter name="group" label="Group by" value={group} onChange={setGroup} options={{ provider: "Provider", hq: "HQ country" }} />
            <GatewayFilter label="Provider" {...bind("provider")} options={options(rows.map((row) => row.provider))} />
            <GatewayFilter label="HQ country" {...bind("hq")} options={options(rows.map((row) => modelHq(row.provider)))} />
            <GatewayFilter label="Availability" {...bind("status")} options={{ enabled: "Enabled", disabled: "Disabled" }} />
            <GatewayFilter label="No Training" {...bind("noTraining")} options={coverage} />
            <GatewayFilter label="ZDR" {...bind("zdr")} options={coverage} />
            <GatewayFilter label="Regional inference" {...bind("region")} options={options(rows.flatMap((row) => row.regions), regionName)} />
            <GatewayFilter label="Capabilities (match all)" {...bind("capability")} options={options(rows.flatMap((row) => row.tags), capabilityName)} />
          </div>
          <div id="gateway-actions" className="flex flex-wrap items-center gap-1">
            <button id="gateway-clear" type="button" className={cn(actions, "mr-auto")} onClick={() => setFilters(emptyFilters)}>Clear filters</button>
            {[true, false].map((enabled) => (
              <button id={enabled ? "gateway-enable" : "gateway-disable"} key={String(enabled)} type="button" className={actions}
                disabled={!editable.some((row) => hidden.has(row.id) === enabled)}
                onClick={() => change(editable.map((row) => row.id), enabled)}>
                {enabled ? "Enable" : "Disable"} filtered
              </button>
            ))}
          </div>
          <div id="gateway-scroll" ref={scroll} className="max-h-[32rem] overflow-auto rounded-lg border border-zinc-800">
            <table id="gateway-table" aria-label="Gateway model availability" className="w-full min-w-[42rem] table-fixed text-left text-xs text-zinc-300">
              <thead id="gateway-columns" className="sticky top-0 z-10 bg-zinc-800 text-zinc-300">
                <tr id="gateway-head">
                  {columns.map(([column, title, width], index) => {
                    const direction = sort?.column === column ? sort.direction : "none";
                    const Icon = direction === "none" ? ArrowUpDown : direction === "ascending" ? ChevronUp : ChevronDown;
                    const id = `gateway-column-${index}`;
                    return (
                      <th id={id} key={column} scope="col" aria-sort={direction} className={cn("font-medium", width)}>
                        <button
                          id={`${id}-sort`}
                          type="button"
                          className={cn("flex w-full items-center gap-1 px-1.5 py-2 text-left hover:bg-zinc-700 focus-visible:outline-sky-400 -outline-offset-2", direction !== "none" && "text-sky-300")}
                          onClick={() => setSort((current) => nextGatewaySort(current, column))}
                        >
                          {title}
                          <Icon id={`${id}-icon`} className={cn("size-3 shrink-0", direction === "none" && "text-zinc-400")} aria-hidden />
                        </button>
                      </th>
                    );
                  })}
                </tr>
              </thead>
              {groups.map(([key, models], index) => (
                <tbody id={`gateway-group-${index}`} key={key} className="divide-y divide-zinc-800">
                  {models.map((row) => {
                    const id = `gateway-model-${encodeURIComponent(row.id)}`;
                    const isDefault = current === row.id.toLowerCase();
                    const enabled = !hidden.has(row.id);
                    const capabilities = row.tags.map(capabilityName).join(", ") || "No capabilities listed";
                    return (
                      <tr id={id} key={row.id} className="hover:bg-zinc-800/40">
                        <td id={`${id}-state`} className="px-2 py-3 text-center">
                          <input
                            id={`${id}-toggle`}
                            type="checkbox"
                            aria-label={`Enable ${row.id}`}
                            className="size-3.5 cursor-pointer align-middle accent-sky-500 disabled:cursor-not-allowed disabled:opacity-50"
                            checked={enabled}
                            disabled={isDefault}
                            onChange={(event) => change([row.id], event.currentTarget.checked)}
                          />
                        </td>
                        <td id={`${id}-provider`} className="break-words px-2 py-2">{row.provider}</td>
                        <th id={`${id}-name`} scope="row" className="break-words px-2 py-3 font-normal">
                          <span id={`${id}-title`} title={row.name} className={cn("font-medium", enabled && "text-zinc-100")}>{gatewayModelName(row.id)}</span>
                          {isDefault && <div id={`${id}-default`} className="mt-1 text-sky-300">Default</div>}
                        </th>
                        <td id={`${id}-hq`} className="px-2 py-2 text-zinc-300">{modelHq(row.provider)}</td>
                        {[row.noTraining, row.zdr].map((value, i) => (
                          <td id={`${id}-privacy-${i}`} key={i} className={cn("px-2", value === "all" && "text-emerald-400", value === "some" && "text-amber-300")}>{coverage[value] ?? "—"}</td>
                        ))}
                        <td id={`${id}-regions`} className="px-2" title={row.regions.map(regionName).join(", ")}>{row.regions.join(", ").toUpperCase() || "—"}</td>
                        <td id={`${id}-tags`} className="px-2 py-2" title={capabilities}>
                          <span
                            id={`${id}-capability-count`}
                            className="inline-flex min-w-6 cursor-help justify-center rounded-full bg-sky-400/10 px-2 py-0.5 font-medium tabular-nums text-sky-300 ring-1 ring-inset ring-sky-400/20"
                          >
                            {row.tags.length}
                          </span>
                          <span id={`${id}-capability-names`} className="sr-only"> {capabilities}</span>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              ))}
            </table>
            {!shown.length && <p id="gateway-no-results" className="p-6 text-center text-sm text-zinc-400">No models match these filters.</p>}
          </div>
          <p id="gateway-legend" className="text-xs text-zinc-400">No Training and self-reported zero data retention (ZDR) show coverage across hosting providers. Groups use the model creator and its HQ where known. A dash means no data listed.</p>
        </>
      )}
    </div>
  );
}
