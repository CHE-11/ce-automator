import type { AgentToolRecipe } from "@type/browser";

export const operations = {
  page: { markdown: "Clean Markdown", text: "Plain text", links: "Link URLs", table: "Markdown tables" },
  transform: { unique: "Unique lines", sort: "Sort lines", filter: "Keep matching lines", pretty_json: "Format JSON", compact_json: "Compact JSON" },
  flow: { run: "Run saved flow" },
};

export function newRecipe(kind: AgentToolRecipe["kind"] = "page"): AgentToolRecipe {
  return {
    name: "", description: "", enabled: true, kind, site: "",
    operation: kind === "page" ? "markdown" : kind === "flow" ? "run" : "unique",
    selector: "", exclude: kind === "page" ? "nav, aside, footer, [role=navigation], [role=banner], .ads" : "",
    includeLinks: true, includeImages: false, includeTables: true, filter: "", flowId: "",
  };
}

export function importRecipes(raw: string, existing: AgentToolRecipe[]): AgentToolRecipe[] {
  const data = JSON.parse(raw);
  if (data?.version !== 1 || !Array.isArray(data.tools) || !data.tools.length) {
    throw new Error("Choose a version 1 tool library with at least one recipe.");
  }
  const names = new Set(existing.map((item) => item.name));
  return data.tools.map((item: AgentToolRecipe) => {
    if (!item || typeof item.name !== "string" || !item.name || !["page", "flow", "transform"].includes(item.kind)
      || !Object.hasOwn(operations[item.kind], item.operation)) {
      throw new Error("The library contains an invalid tool.");
    }
    let name = item.name;
    for (let n = 2; names.has(name); n++) {
      const suffix = "_" + n;
      name = item.name.slice(0, 56 - suffix.length) + suffix;
    }
    names.add(name);
    return { ...item, name, enabled: false };
  });
}
