export interface ContextDiffLine {
  /** 1-based display index in the merged view */
  displayLine: number;
  op: " " | "+" | "-" | "@@";
  text: string;
  oldLine: number | null;
  newLine: number | null;
  /** True if this line is inside (or within a few context lines of) a diff hunk */
  inHunk: boolean;
  /** Index of the hunk (0-based) if op is + or - */
  hunkIndex: number | null;
}

export interface MergedDiffResult {
  lines: ContextDiffLine[];
  /** Complete unified diff string (space/+/- per line, no @@ headers) for Visual view */
  fullUnifiedDiff: string;
  /** 1-based displayLine of the first changed line in each hunk */
  hunkAnchors: number[];
  /** True when successfully merged onto the PR's base atlas file */
  hasBaseContext: boolean;
}

interface ParsedHunk {
  oldStart: number;
  oldCount: number;
  newStart: number;
  newCount: number;
  lines: { op: " " | "+" | "-"; text: string }[];
}

function parseUnifiedHunks(diffBody: string): ParsedHunk[] {
  const hunks: ParsedHunk[] = [];
  let current: ParsedHunk | null = null;
  const rawLines = diffBody.endsWith("\n")
    ? diffBody.slice(0, -1).split("\n")
    : diffBody.split("\n");

  for (const raw of rawLines) {
    const hm = raw.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
    if (hm) {
      current = {
        oldStart: parseInt(hm[1], 10),
        oldCount: hm[2] !== undefined ? parseInt(hm[2], 10) : 1,
        newStart: parseInt(hm[3], 10),
        newCount: hm[4] !== undefined ? parseInt(hm[4], 10) : 1,
        lines: [],
      };
      hunks.push(current);
      continue;
    }
    if (!current) continue;
    if (raw.startsWith("\\")) continue; // "\ No newline at end of file"
    if (raw.startsWith("+")) {
      current.lines.push({ op: "+", text: raw.slice(1) });
    } else if (raw.startsWith("-")) {
      current.lines.push({ op: "-", text: raw.slice(1) });
    } else if (raw.startsWith(" ")) {
      current.lines.push({ op: " ", text: raw.slice(1) });
    } else if (raw === "") {
      // Only treat empty line as context if the hunk still expects old/new lines
      const oldSeen = current.lines.filter((l) => l.op !== "+").length;
      const newSeen = current.lines.filter((l) => l.op !== "-").length;
      if (oldSeen < current.oldCount && newSeen < current.newCount) {
        current.lines.push({ op: " ", text: "" });
      }
    }
  }

  return hunks;
}

function buildHunkOnlyResult(diffBody: string): MergedDiffResult {
  const lines: ContextDiffLine[] = [];
  const hunkAnchors: number[] = [];
  let oldLine = 1;
  let newLine = 1;
  let hunkIdx = -1;
  let recordedAnchorForHunk = false;

  for (const raw of diffBody.split("\n")) {
    const hm = raw.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
    if (hm) {
      oldLine = parseInt(hm[1], 10);
      newLine = parseInt(hm[3], 10);
      hunkIdx += 1;
      recordedAnchorForHunk = false;
      lines.push({
        displayLine: lines.length + 1,
        op: "@@",
        text: raw,
        oldLine: null,
        newLine: null,
        inHunk: true,
        hunkIndex: hunkIdx,
      });
      continue;
    }
    if (raw.startsWith("+")) {
      const displayLine = lines.length + 1;
      if (!recordedAnchorForHunk) {
        hunkAnchors.push(displayLine);
        recordedAnchorForHunk = true;
      }
      lines.push({
        displayLine,
        op: "+",
        text: raw.slice(1),
        oldLine: null,
        newLine: newLine++,
        inHunk: true,
        hunkIndex: Math.max(0, hunkIdx),
      });
    } else if (raw.startsWith("-")) {
      const displayLine = lines.length + 1;
      if (!recordedAnchorForHunk) {
        hunkAnchors.push(displayLine);
        recordedAnchorForHunk = true;
      }
      lines.push({
        displayLine,
        op: "-",
        text: raw.slice(1),
        oldLine: oldLine++,
        newLine: null,
        inHunk: true,
        hunkIndex: Math.max(0, hunkIdx),
      });
    } else {
      const text = raw.startsWith(" ") ? raw.slice(1) : raw;
      lines.push({
        displayLine: lines.length + 1,
        op: " ",
        text,
        oldLine: oldLine++,
        newLine: newLine++,
        inHunk: true,
        hunkIndex: null,
      });
    }
  }

  return {
    lines,
    fullUnifiedDiff: diffBody,
    hunkAnchors,
    hasBaseContext: false,
  };
}

/**
 * Merge a unified diff onto the PR's base atlas file so human reviewers see
 * the full base file with all changes inline in exact context.
 * Falls back cleanly to hunk-only mode if baseContent is unavailable or doesn't match.
 */
export function mergeDiffWithBase(
  baseContent: string | null,
  diffBody: string,
  change: "new" | "changed" | "removed",
): MergedDiffResult {
  if (!baseContent || change !== "changed") {
    return buildHunkOnlyResult(diffBody);
  }

  const hunks = parseUnifiedHunks(diffBody);
  if (hunks.length === 0) {
    return buildHunkOnlyResult(diffBody);
  }

  const baseLines = baseContent.split("\n");
  // Drop trailing empty line caused by final \n when aligning line counts
  const hasTrailingNewline = baseLines.length > 0 && baseLines[baseLines.length - 1] === "";
  const effectiveBase = hasTrailingNewline ? baseLines.slice(0, -1) : baseLines;

  // Verify every hunk aligns cleanly with the base file before merging
  for (const h of hunks) {
    let cursor = h.oldStart - 1;
    let checked = 0;
    let matched = 0;
    for (const hl of h.lines) {
      if (hl.op === " " || hl.op === "-") {
        if (cursor < 0 || cursor > effectiveBase.length) {
          return buildHunkOnlyResult(diffBody);
        }
        checked++;
        if (effectiveBase[cursor] === hl.text) matched++;
        cursor++;
      }
    }
    // Require exact alignment (allow at most trailing EOF newline ambiguity)
    if (checked > 0 && matched < checked) {
      return buildHunkOnlyResult(diffBody);
    }
  }

  const merged: ContextDiffLine[] = [];
  const fullUnifiedLines: string[] = [];
  const hunkAnchors: number[] = [];

  let baseCursor = 0; // 0-based index into effectiveBase
  let newCursor = 1; // 1-based new line number

  for (let hIdx = 0; hIdx < hunks.length; hIdx++) {
    const h = hunks[hIdx];
    const targetBaseIdx = Math.max(0, h.oldStart - 1);

    // Emit unchanged lines before this hunk
    while (baseCursor < targetBaseIdx && baseCursor < effectiveBase.length) {
      const text = effectiveBase[baseCursor];
      merged.push({
        displayLine: merged.length + 1,
        op: " ",
        text,
        oldLine: baseCursor + 1,
        newLine: newCursor++,
        inHunk: false,
        hunkIndex: null,
      });
      fullUnifiedLines.push(` ${text}`);
      baseCursor++;
    }

    // Emit the hunk lines
    let recordedAnchor = false;
    for (const hl of h.lines) {
      if (hl.op === " ") {
        merged.push({
          displayLine: merged.length + 1,
          op: " ",
          text: hl.text,
          oldLine: baseCursor + 1,
          newLine: newCursor++,
          inHunk: true,
          hunkIndex: null,
        });
        fullUnifiedLines.push(` ${hl.text}`);
        baseCursor++;
      } else if (hl.op === "-") {
        const displayLine = merged.length + 1;
        if (!recordedAnchor) {
          hunkAnchors.push(displayLine);
          recordedAnchor = true;
        }
        merged.push({
          displayLine,
          op: "-",
          text: hl.text,
          oldLine: baseCursor + 1,
          newLine: null,
          inHunk: true,
          hunkIndex: hIdx,
        });
        fullUnifiedLines.push(`-${hl.text}`);
        baseCursor++;
      } else if (hl.op === "+") {
        const displayLine = merged.length + 1;
        if (!recordedAnchor) {
          hunkAnchors.push(displayLine);
          recordedAnchor = true;
        }
        merged.push({
          displayLine,
          op: "+",
          text: hl.text,
          oldLine: null,
          newLine: newCursor++,
          inHunk: true,
          hunkIndex: hIdx,
        });
        fullUnifiedLines.push(`+${hl.text}`);
      }
    }
  }

  // Emit remaining unchanged lines after the final hunk
  while (baseCursor < effectiveBase.length) {
    const text = effectiveBase[baseCursor];
    merged.push({
      displayLine: merged.length + 1,
      op: " ",
      text,
      oldLine: baseCursor + 1,
      newLine: newCursor++,
      inHunk: false,
      hunkIndex: null,
    });
    fullUnifiedLines.push(` ${text}`);
    baseCursor++;
  }

  return {
    lines: merged,
    fullUnifiedDiff: fullUnifiedLines.join("\n"),
    hunkAnchors,
    hasBaseContext: true,
  };
}
