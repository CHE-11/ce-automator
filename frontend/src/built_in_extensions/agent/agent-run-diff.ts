import type { AgentRun, AgentRunStatus, AgentStep, ModelPrice } from "@type/browser";

export type DiffRowKind = "same" | "changed" | "added" | "removed";

export type DiffRow = {
  kind: DiffRowKind;
  leftIndex: number | null;
  rightIndex: number | null;
  left: AgentStep | null;
  right: AgentStep | null;
};

export type UrlDivergence = {
  leftUrls: string[];
  rightUrls: string[];
  /** Index of the first position where `leftUrls` and `rightUrls` differ, or null when identical. */
  firstDivergenceIndex: number | null;
  sharedPrefixLength: number;
};

export type KpiSnapshot = {
  status: AgentRunStatus;
  durationMs: number;
  actions: number;
  tokensIn: number;
  tokensOut: number;
  costUsd: number | null;
  assertionsPassed: number;
  assertionsTotal: number;
};

export type KpiDeltas = {
  statusChanged: boolean;
  leftStatus: AgentRunStatus;
  rightStatus: AgentRunStatus;
  durationMs: number;
  actions: number;
  tokensIn: number;
  tokensOut: number;
  costUsd: number | null;
  assertionsPassed: number;
  assertionsTotal: number;
};

export type AnswerDiffLine = {
  kind: "same" | "added" | "removed";
  text: string;
  leftLine: number | null;
  rightLine: number | null;
};

export type AnswerDiffSummary = {
  identical: boolean;
  leftText: string;
  rightText: string;
  addedLines: number;
  removedLines: number;
  unchangedLines: number;
  lines: AnswerDiffLine[];
};

export type RunDiffSummary = {
  left: KpiSnapshot;
  right: KpiSnapshot;
  deltas: KpiDeltas;
  rows: DiffRow[];
  stepStats: {
    same: number;
    changed: number;
    added: number;
    removed: number;
  };
  urls: UrlDivergence;
  answer: AnswerDiffSummary;
};

function normalizeText(text: string): string {
  return text.trim().replace(/\s+/g, " ");
}

function stepKey(step: AgentStep): string {
  return `${step.kind}:${step.toolName ?? ""}:${normalizeText(step.text)}`;
}

/** Computes LCS anchor index pairs `[leftIdx, rightIdx]` for arbitrary string arrays. */
function lcsAnchors(leftKeys: string[], rightKeys: string[]): Array<[number, number]> {
  const m = leftKeys.length;
  const n = rightKeys.length;
  let prefix = 0;
  while (prefix < m && prefix < n && leftKeys[prefix] === rightKeys[prefix]) {
    prefix++;
  }
  let suffix = 0;
  while (
    suffix < m - prefix &&
    suffix < n - prefix &&
    leftKeys[m - 1 - suffix] === rightKeys[n - 1 - suffix]
  ) {
    suffix++;
  }

  const anchors: Array<[number, number]> = [];
  for (let i = 0; i < prefix; i++) {
    anchors.push([i, i]);
  }

  const midM = m - prefix - suffix;
  const midN = n - prefix - suffix;

  if (midM > 0 && midN > 0) {
    if (midM * midN <= 250_000) {
      const cols = midN + 1;
      const dp = new Int32Array((midM + 1) * cols);
      for (let i = midM - 1; i >= 0; i--) {
        const li = prefix + i;
        const row = i * cols;
        const nextRow = (i + 1) * cols;
        for (let j = midN - 1; j >= 0; j--) {
          if (leftKeys[li] === rightKeys[prefix + j]) {
            dp[row + j] = 1 + dp[nextRow + j + 1];
          } else {
            const down = dp[nextRow + j];
            const right = dp[row + j + 1];
            dp[row + j] = down >= right ? down : right;
          }
        }
      }

      let i = 0;
      let j = 0;
      while (i < midM && j < midN) {
        if (leftKeys[prefix + i] === rightKeys[prefix + j]) {
          anchors.push([prefix + i, prefix + j]);
          i++;
          j++;
        } else if (dp[(i + 1) * cols + j] >= dp[i * cols + j + 1]) {
          i++;
        } else {
          j++;
        }
      }
    } else {
      // Fallback greedy alignment when sequences are extraordinarily long.
      let rCursor = 0;
      for (let i = 0; i < midM && rCursor < midN; i++) {
        const target = leftKeys[prefix + i];
        for (let j = rCursor; j < midN; j++) {
          if (rightKeys[prefix + j] === target) {
            anchors.push([prefix + i, prefix + j]);
            rCursor = j + 1;
            break;
          }
        }
      }
    }
  }

  for (let k = suffix - 1; k >= 0; k--) {
    anchors.push([m - 1 - k, n - 1 - k]);
  }

  return anchors;
}

function alignSteps(leftSteps: AgentStep[], rightSteps: AgentStep[]): DiffRow[] {
  const leftKeys = leftSteps.map(stepKey);
  const rightKeys = rightSteps.map(stepKey);
  const anchors = lcsAnchors(leftKeys, rightKeys);
  const rows: DiffRow[] = [];

  const emitGap = (lStart: number, lEnd: number, rStart: number, rEnd: number) => {
    const lCount = lEnd - lStart;
    const rCount = rEnd - rStart;
    const paired = Math.min(lCount, rCount);
    for (let k = 0; k < paired; k++) {
      rows.push({
        kind: "changed",
        leftIndex: lStart + k,
        rightIndex: rStart + k,
        left: leftSteps[lStart + k],
        right: rightSteps[rStart + k],
      });
    }
    for (let k = paired; k < lCount; k++) {
      rows.push({
        kind: "removed",
        leftIndex: lStart + k,
        rightIndex: null,
        left: leftSteps[lStart + k],
        right: null,
      });
    }
    for (let k = paired; k < rCount; k++) {
      rows.push({
        kind: "added",
        leftIndex: null,
        rightIndex: rStart + k,
        left: null,
        right: rightSteps[rStart + k],
      });
    }
  };

  let lCursor = 0;
  let rCursor = 0;
  for (const [li, ri] of anchors) {
    emitGap(lCursor, li, rCursor, ri);
    rows.push({
      kind: "same",
      leftIndex: li,
      rightIndex: ri,
      left: leftSteps[li],
      right: rightSteps[ri],
    });
    lCursor = li + 1;
    rCursor = ri + 1;
  }
  emitGap(lCursor, leftSteps.length, rCursor, rightSteps.length);

  return rows;
}

function collectUrls(run: AgentRun): string[] {
  const urls: string[] = [];
  const pushTrajectory = (raw: string | undefined) => {
    const url = raw?.trim();
    if (!url) {
      return;
    }
    if (urls[urls.length - 1] !== url) {
      urls.push(url);
    }
  };

  pushTrajectory(run.startUrl);
  for (const step of run.steps) {
    pushTrajectory(step.url);
  }
  const seen = new Set(urls);
  for (const source of run.sources ?? []) {
    const url = source.trim();
    if (url && !seen.has(url)) {
      seen.add(url);
      urls.push(url);
    }
  }
  return urls;
}

function computeUrlDivergence(left: AgentRun, right: AgentRun): UrlDivergence {
  const leftUrls = collectUrls(left);
  const rightUrls = collectUrls(right);
  let sharedPrefixLength = 0;
  while (
    sharedPrefixLength < leftUrls.length &&
    sharedPrefixLength < rightUrls.length &&
    leftUrls[sharedPrefixLength] === rightUrls[sharedPrefixLength]
  ) {
    sharedPrefixLength++;
  }
  const identical = leftUrls.length === rightUrls.length && sharedPrefixLength === leftUrls.length;
  return {
    leftUrls,
    rightUrls,
    firstDivergenceIndex: identical ? null : sharedPrefixLength,
    sharedPrefixLength,
  };
}

function durationMsOf(run: AgentRun): number {
  if (run.finished > 0 && run.finished >= run.started) {
    return run.finished - run.started;
  }
  if (run.steps.length > 0) {
    const lastAt = run.steps[run.steps.length - 1].at;
    return Math.max(0, lastAt - run.started);
  }
  return 0;
}

function costOf(run: AgentRun, price?: ModelPrice | null): number | null {
  if (!price) {
    return null;
  }
  if (price.local) {
    return 0;
  }
  return (run.tokensIn * price.input + run.tokensOut * price.output) / 1_000_000;
}

function kpiOf(run: AgentRun, price?: ModelPrice | null): KpiSnapshot {
  const assertionsTotal = run.verifications?.length ?? run.assertions?.length ?? 0;
  const assertionsPassed = run.verifications ? run.verifications.filter((item) => item.passed).length : 0;
  return {
    status: run.status,
    durationMs: durationMsOf(run),
    actions: run.actions,
    tokensIn: run.tokensIn,
    tokensOut: run.tokensOut,
    costUsd: costOf(run, price),
    assertionsPassed,
    assertionsTotal,
  };
}

function finalAnswerText(run: AgentRun): string {
  const direct = run.result.trim();
  if (direct) {
    return direct;
  }
  for (let i = run.steps.length - 1; i >= 0; i--) {
    if (run.steps[i].kind === "answer") {
      const text = run.steps[i].text.trim();
      if (text) {
        return text;
      }
    }
  }
  return "";
}

function diffAnswers(left: AgentRun, right: AgentRun): AnswerDiffSummary {
  const leftText = finalAnswerText(left);
  const rightText = finalAnswerText(right);
  const leftLines = leftText ? leftText.split(/\r?\n/) : [];
  const rightLines = rightText ? rightText.split(/\r?\n/) : [];
  const anchors = lcsAnchors(leftLines, rightLines);

  const lines: AnswerDiffLine[] = [];
  let addedLines = 0;
  let removedLines = 0;
  let unchangedLines = 0;

  const emitGap = (lStart: number, lEnd: number, rStart: number, rEnd: number) => {
    for (let i = lStart; i < lEnd; i++) {
      removedLines++;
      lines.push({ kind: "removed", text: leftLines[i], leftLine: i + 1, rightLine: null });
    }
    for (let j = rStart; j < rEnd; j++) {
      addedLines++;
      lines.push({ kind: "added", text: rightLines[j], leftLine: null, rightLine: j + 1 });
    }
  };

  let lCursor = 0;
  let rCursor = 0;
  for (const [li, ri] of anchors) {
    emitGap(lCursor, li, rCursor, ri);
    unchangedLines++;
    lines.push({ kind: "same", text: leftLines[li], leftLine: li + 1, rightLine: ri + 1 });
    lCursor = li + 1;
    rCursor = ri + 1;
  }
  emitGap(lCursor, leftLines.length, rCursor, rightLines.length);

  return {
    identical: leftText === rightText,
    leftText,
    rightText,
    addedLines,
    removedLines,
    unchangedLines,
    lines,
  };
}

/** Pure side-by-side diff of two agent runs: KPIs, URL trajectory, LCS-aligned steps, and final answer. */
export function computeRunDiff(
  left: AgentRun,
  right: AgentRun,
  priceLeft?: ModelPrice | null,
  priceRight?: ModelPrice | null,
): RunDiffSummary {
  const leftKpi = kpiOf(left, priceLeft);
  const rightKpi = kpiOf(right, priceRight);
  const rows = alignSteps(left.steps, right.steps);

  const stepStats = { same: 0, changed: 0, added: 0, removed: 0 };
  for (const row of rows) {
    stepStats[row.kind]++;
  }

  return {
    left: leftKpi,
    right: rightKpi,
    deltas: {
      statusChanged: leftKpi.status !== rightKpi.status,
      leftStatus: leftKpi.status,
      rightStatus: rightKpi.status,
      durationMs: rightKpi.durationMs - leftKpi.durationMs,
      actions: rightKpi.actions - leftKpi.actions,
      tokensIn: rightKpi.tokensIn - leftKpi.tokensIn,
      tokensOut: rightKpi.tokensOut - leftKpi.tokensOut,
      costUsd:
        leftKpi.costUsd !== null && rightKpi.costUsd !== null ? rightKpi.costUsd - leftKpi.costUsd : null,
      assertionsPassed: rightKpi.assertionsPassed - leftKpi.assertionsPassed,
      assertionsTotal: rightKpi.assertionsTotal - leftKpi.assertionsTotal,
    },
    rows,
    stepStats,
    urls: computeUrlDivergence(left, right),
    answer: diffAnswers(left, right),
  };
}
