import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { appendFileSync, existsSync, readFileSync } from "node:fs";

const root = new URL("../", import.meta.url);
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();

export function formatNotes(subjects, link) {
  const sections = { feat: "What's new", fix: "Bug fixes", perf: "Performance" };
  const groups = new Map();
  for (const subject of subjects) {
    const match = /^(feat|fix|perf)(?:\([^)]+\))?(!)?:\s+(.+)$/i.exec(subject);
    if (!match) continue;
    const [, type, breaking, description] = match;
    const title = breaking ? "Breaking changes" : sections[type.toLowerCase()];
    const summary = description.trim();
    if (!summary) continue;
    if (!groups.has(title)) groups.set(title, new Set());
    groups.get(title).add("- " + summary[0].toUpperCase() + summary.slice(1));
  }
  const blocks = [];
  for (const title of ["Breaking changes", ...Object.values(sections)]) {
    if (groups.has(title)) blocks.push("## " + title + "\n" + [...groups.get(title)].join("\n"));
  }
  return [...blocks, "Full changelog: " + link].join("\n\n");
}

export function releaseNotes(repository, tag) {
  const file = new URL("release-notes/" + tag + ".md", root);
  const override = existsSync(file) && readFileSync(file, "utf8").trim();
  if (override) return override;

  // Skip the current tag on reruns and ignore tags from merged branches.
  const previous = git("describe", "--tags", "--first-parent", "--abbrev=0", "--always",
    "--match", "v[0-9]*.[0-9]*.[0-9]*", "--exclude", tag, "HEAD");
  const hasPrevious = previous.startsWith("v");
  const range = hasPrevious ? previous + "..HEAD" : "HEAD";
  const path = hasPrevious ? "compare/" + previous + "..." + tag : "commits/" + tag;
  const subjects = git("log", "--no-merges", "--format=%s", range).split(/\r?\n/);
  return formatNotes(subjects, "https://github.com/" + repository + "/" + path);
}

if (import.meta.main) {
  const { version } = JSON.parse(readFileSync(new URL("package.json", root), "utf8"));
  const repository = process.env.GITHUB_REPOSITORY ||
    git("remote", "get-url", "origin").match(/github\.com[:/]([^/]+\/[^/]+?)(?:\.git)?$/i)?.[1];
  if (!repository) throw new Error("Set GITHUB_REPOSITORY to owner/repo.");
  const notes = releaseNotes(repository, "v" + version);
  if (process.argv.includes("--github-output")) {
    const delimiter = randomUUID();
    appendFileSync(process.env.GITHUB_OUTPUT, `body<<${delimiter}\n${notes}\n${delimiter}\n`);
  } else {
    console.log(notes);
  }
}
