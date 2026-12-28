({ recipe, url, offset, limit }) => {
  if (location.href !== url) throw Error("The page changed. Try again.");
  const started = performance.now();
  let visits = 0;
  function check() {
    if (++visits > 100000 || performance.now() - started > 4000) {
      throw Error("Page too complex. Use a more specific CSS selector.");
    }
  }
  let root;
  try {
    root = recipe.selector
      ? document.querySelector(recipe.selector)
      : document.querySelector("main, [role=main]") || document.querySelector("article") || document.body;
    if (recipe.exclude) document.querySelector(recipe.exclude);
  } catch {
    throw Error("Invalid CSS selector in this recipe.");
  }
  if (!root) throw Error("No content matched the selector.");
  const skip = "script,style,template,noscript,iframe,object,embed,svg,canvas,input,textarea,select,button,[hidden],[aria-hidden=true],[contenteditable=true]";
  function omitted(el) {
    return el.matches(skip) || (recipe.exclude && el.matches(recipe.exclude));
  }
  if (root.closest(skip) || (recipe.exclude && root.closest(recipe.exclude))) {
    throw Error("The selected content is excluded.");
  }
  function address(raw) {
    if (!raw) return "";
    try {
      const link = new URL(raw, document.baseURI);
      return /^https?:$/.test(link.protocol) && !link.username && !link.password ? link.href : "";
    } catch {
      return "";
    }
  }
  const md = recipe.operation === "markdown";
  const links = new Set();
  function table(el, depth) {
    const rows = [];
    for (const row of el.rows) {
      check();
      if (omitted(row)) continue;
      const cells = Array.from(row.cells, cell => omitted(cell) ? "" : walk(cell, depth + 1).trim().replace(/\s+/g, " ").replace(/\|/g, "\\|"));
      if (!cells.length) continue;
      rows.push("| " + cells.join(" | ") + " |");
      if (rows.length === 1) rows.push("| " + cells.map(() => "---").join(" | ") + " |");
    }
    return "\n\n" + rows.join("\n") + "\n\n";
  }
  function walk(node, depth, literal = false) {
    check();
    if (depth > 128) throw Error("Content nested too deeply. Narrow the selector.");
    if (node.nodeType === 3) return literal ? node.nodeValue : node.nodeValue.replace(/\s+/g, " ");
    if (node.nodeType !== 1 || omitted(node)) return "";
    const tag = node.localName;
    if (tag === "table" && (md || recipe.operation === "table")) {
      return recipe.includeTables || !md ? table(node, depth) : "";
    }
    if (tag === "br") return "\n";
    if (tag === "img") {
      const src = address(node.getAttribute("src"));
      return md && recipe.includeImages && src ? `![${node.alt || ""}](${src})` : "";
    }
    let body = "";
    for (const child of node.childNodes) {
      body += walk(child, depth + 1, literal || tag === "pre");
      if (body.length > 2000000) throw Error("Result too large. Narrow the selector.");
    }
    if (literal) return body;
    if (tag === "a") {
      const href = address(node.getAttribute("href"));
      if (href && recipe.operation === "links") links.add(href);
      if (href && md && recipe.includeLinks) return `[${body.trim() || href}](${href})`;
    }
    const text = body.trim();
    if (!text) return "";
    if (md) {
      if (/^h[1-6]$/.test(tag)) return "\n\n" + "#".repeat(Number(tag[1])) + " " + text + "\n\n";
      if (tag === "pre") {
        const fence = "`".repeat(Math.max(3, ...Array.from(text.matchAll(/`{3,}/g), m => m[0].length + 1).slice(0, 100)));
        return "\n\n" + fence + "\n" + body.trimEnd() + "\n" + fence + "\n\n";
      }
      if (tag === "code") return "`" + text + "`";
      if (tag === "strong" || tag === "b") return "**" + text + "**";
      if (tag === "em" || tag === "i") return "*" + text + "*";
      if (tag === "blockquote") return "\n\n> " + text.replace(/\n/g, "\n> ") + "\n\n";
      if (tag === "li") return (node.parentElement?.localName === "ol" ? "1. " : "- ") + text + "\n";
    }
    if (/^(p|section|article|div|h[1-6]|main|ul|ol|pre|li|tr|header|footer|aside|blockquote)$/.test(tag)) return "\n\n" + text + "\n\n";
    return tag === "td" || tag === "th" ? text + "\t" : body;
  }
  let result;
  if (recipe.operation === "table") {
    const tables = root.matches("table") ? [root] : root.querySelectorAll("table");
    result = Array.from(tables).filter(el => !el.closest(skip) && !(recipe.exclude && el.closest(recipe.exclude))).map(el => table(el, 0)).join("\n");
  } else {
    result = walk(root, 0);
    if (recipe.operation === "links") result = [...links].join("\n");
  }
  if (result.length > 2000000) throw Error("Result too large. Narrow the selector.");
  result = result.trim().replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, "\n\n");
  if (!result) throw Error("No readable content matched this recipe.");
  const page = Array.from(result);
  const end = offset + limit;
  return page.slice(offset, end).join("") + (page.length > end ? `\n\n[More content available. Continue with offset ${end}.]` : "");
}
