export type GatewayFilterKey = "provider" | "hq" | "status" | "noTraining" | "zdr" | "region" | "capability";
export type GatewayFilters = { query: string } & Record<GatewayFilterKey, string[]>;
export type GatewaySort = {
  column: "enabled" | "provider" | "model" | "hq" | "noTraining" | "zdr" | "regions" | "tags";
  direction: "ascending" | "descending";
};
