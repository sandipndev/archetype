export type DiffOpKind = "equal" | "del" | "add";

export interface DiffOp {
  kind: DiffOpKind;
  text: string;
  leftLine?: number;
  rightLine?: number;
}

export interface SplitRow {
  kind: "row";
  leftLine?: number;
  leftText?: string;
  leftKind: "equal" | "del" | "empty";
  rightLine?: number;
  rightText?: string;
  rightKind: "equal" | "add" | "empty";
}

export interface FoldMarker {
  kind: "fold";
  foldId: number;
  count: number;
  hiddenSplit: SplitRow[];
  hiddenUnified: DiffOp[];
}

export type DisplaySplitRow = SplitRow | FoldMarker;
export type DisplayUnifiedRow = (DiffOp & { rowKind: "op" }) | FoldMarker;

export interface DiffStats {
  added: number;
  removed: number;
}

export function splitLines(text: string): string[] {
  if (!text) return [];
  return text.split("\n");
}

export function computeLineDiff(before: string, after: string): DiffOp[] {
  const a = splitLines(before);
  const b = splitLines(after);

  if (a.length === 0 && b.length === 0) return [];
  if (a.length === 0) {
    return b.map((text, idx) => ({ kind: "add", text, rightLine: idx + 1 }));
  }
  if (b.length === 0) {
    return a.map((text, idx) => ({ kind: "del", text, leftLine: idx + 1 }));
  }

  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) {
    start++;
  }

  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }

  const ops: DiffOp[] = [];
  for (let i = 0; i < start; i++) {
    ops.push({ kind: "equal", text: a[i], leftLine: i + 1, rightLine: i + 1 });
  }

  const midA = a.slice(start, endA);
  const midB = b.slice(start, endB);
  const m = midA.length;
  const n = midB.length;

  if (m === 0) {
    for (let j = 0; j < n; j++) {
      ops.push({ kind: "add", text: midB[j], rightLine: start + j + 1 });
    }
  } else if (n === 0) {
    for (let i = 0; i < m; i++) {
      ops.push({ kind: "del", text: midA[i], leftLine: start + i + 1 });
    }
  } else if (m * n > 2_000_000) {
    for (let i = 0; i < m; i++) {
      ops.push({ kind: "del", text: midA[i], leftLine: start + i + 1 });
    }
    for (let j = 0; j < n; j++) {
      ops.push({ kind: "add", text: midB[j], rightLine: start + j + 1 });
    }
  } else {
    const dp = new Uint32Array((m + 1) * (n + 1));
    const cols = n + 1;
    for (let i = m - 1; i >= 0; i--) {
      const rowOff = i * cols;
      const nextOff = (i + 1) * cols;
      for (let j = n - 1; j >= 0; j--) {
        if (midA[i] === midB[j]) {
          dp[rowOff + j] = dp[nextOff + j + 1] + 1;
        } else {
          const down = dp[nextOff + j];
          const right = dp[rowOff + j + 1];
          dp[rowOff + j] = down >= right ? down : right;
        }
      }
    }

    let i = 0;
    let j = 0;
    while (i < m && j < n) {
      if (midA[i] === midB[j]) {
        ops.push({
          kind: "equal",
          text: midA[i],
          leftLine: start + i + 1,
          rightLine: start + j + 1,
        });
        i++;
        j++;
      } else if (dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)]) {
        ops.push({ kind: "del", text: midA[i], leftLine: start + i + 1 });
        i++;
      } else {
        ops.push({ kind: "add", text: midB[j], rightLine: start + j + 1 });
        j++;
      }
    }
    while (i < m) {
      ops.push({ kind: "del", text: midA[i], leftLine: start + i + 1 });
      i++;
    }
    while (j < n) {
      ops.push({ kind: "add", text: midB[j], rightLine: start + j + 1 });
      j++;
    }
  }

  for (let k = 0; k < a.length - endA; k++) {
    ops.push({
      kind: "equal",
      text: a[endA + k],
      leftLine: endA + k + 1,
      rightLine: endB + k + 1,
    });
  }

  return ops;
}

export function diffStats(ops: DiffOp[]): DiffStats {
  let added = 0;
  let removed = 0;
  for (const op of ops) {
    if (op.kind === "add") added++;
    else if (op.kind === "del") removed++;
  }
  return { added, removed };
}

export function toSplitRows(ops: DiffOp[]): SplitRow[] {
  const rows: SplitRow[] = [];
  let i = 0;
  while (i < ops.length) {
    const op = ops[i];
    if (op.kind === "equal") {
      rows.push({
        kind: "row",
        leftLine: op.leftLine,
        leftText: op.text,
        leftKind: "equal",
        rightLine: op.rightLine,
        rightText: op.text,
        rightKind: "equal",
      });
      i++;
      continue;
    }

    const dels: DiffOp[] = [];
    const adds: DiffOp[] = [];
    while (i < ops.length && ops[i].kind !== "equal") {
      if (ops[i].kind === "del") dels.push(ops[i]);
      else adds.push(ops[i]);
      i++;
    }

    const maxLen = Math.max(dels.length, adds.length);
    for (let k = 0; k < maxLen; k++) {
      const d = dels[k];
      const a = adds[k];
      rows.push({
        kind: "row",
        leftLine: d?.leftLine,
        leftText: d?.text,
        leftKind: d ? "del" : "empty",
        rightLine: a?.rightLine,
        rightText: a?.text,
        rightKind: a ? "add" : "empty",
      });
    }
  }
  return rows;
}

export function foldSplitRows(
  rows: SplitRow[],
  context: number,
  expandedFolds: Set<number>,
): DisplaySplitRow[] {
  const n = rows.length;
  const keep = new Uint8Array(n);
  let hasChange = false;

  for (let i = 0; i < n; i++) {
    if (rows[i].leftKind !== "equal" || rows[i].rightKind !== "equal") {
      hasChange = true;
      const lo = Math.max(0, i - context);
      const hi = Math.min(n - 1, i + context);
      for (let k = lo; k <= hi; k++) keep[k] = 1;
    }
  }

  if (!hasChange) return rows;

  const out: DisplaySplitRow[] = [];
  let foldId = 0;
  let i = 0;
  while (i < n) {
    if (keep[i]) {
      out.push(rows[i]);
      i++;
    } else {
      const start = i;
      while (i < n && !keep[i]) i++;
      const count = i - start;
      if (count <= 2 || expandedFolds.has(foldId)) {
        for (let k = start; k < i; k++) out.push(rows[k]);
      } else {
        out.push({
          kind: "fold",
          foldId,
          count,
          hiddenSplit: rows.slice(start, i),
          hiddenUnified: [],
        });
      }
      foldId++;
    }
  }
  return out;
}

export function foldUnifiedOps(
  ops: DiffOp[],
  context: number,
  expandedFolds: Set<number>,
): DisplayUnifiedRow[] {
  const n = ops.length;
  const keep = new Uint8Array(n);
  let hasChange = false;

  for (let i = 0; i < n; i++) {
    if (ops[i].kind !== "equal") {
      hasChange = true;
      const lo = Math.max(0, i - context);
      const hi = Math.min(n - 1, i + context);
      for (let k = lo; k <= hi; k++) keep[k] = 1;
    }
  }

  if (!hasChange) {
    return ops.map((op) => ({ ...op, rowKind: "op" as const }));
  }

  const out: DisplayUnifiedRow[] = [];
  let foldId = 0;
  let i = 0;
  while (i < n) {
    if (keep[i]) {
      out.push({ ...ops[i], rowKind: "op" });
      i++;
    } else {
      const start = i;
      while (i < n && !keep[i]) i++;
      const count = i - start;
      if (count <= 2 || expandedFolds.has(foldId)) {
        for (let k = start; k < i; k++) {
          out.push({ ...ops[k], rowKind: "op" });
        }
      } else {
        out.push({
          kind: "fold",
          foldId,
          count,
          hiddenSplit: [],
          hiddenUnified: ops.slice(start, i),
        });
      }
      foldId++;
    }
  }
  return out;
}

export interface TokenSpan {
  text: string;
  tone?: "kw" | "decl" | "str" | "meta" | "op";
}

const DECL_WORDS = new Set([
  "crate",
  "entity",
  "events",
  "public_events",
  "publisher",
  "config",
  "effect",
  "trigger",
  "ledger_template",
  "rejection",
  "fn",
  "cmd",
  "factory",
  "guard",
  "query",
  "nested",
  "state:",
  "struct:",
  "type:",
  "host:",
  "caps:",
  "sig:",
  "phases:",
  "queue:",
  "dedup:",
  "calls:",
  "spawns:",
  "collapse_key:",
  "via:",
  "path:",
  "configs:",
  "reached_by:",
  "deps:",
]);

const KW_WORDS = new Set([
  "reject",
  "when",
  "idempotent_if:",
  "emit",
  "creusot",
  "on",
  "if",
  "code",
  "compose",
  "delegate",
  "lift",
  "pub",
  "pub(crate)",
  "priv",
  "reads",
  "writes",
  "calls",
  "spawns",
  "persists",
  "triggers",
  "publishes",
]);

export function tokenizeArchetypeLine(line: string): TokenSpan[] {
  const trimmed = line.trimStart();
  if (trimmed.startsWith("#")) {
    return [{ text: line, tone: "meta" }];
  }

  const tokens: TokenSpan[] = [];
  const regex = /("(?:\\.|[^"])*"|->|=>|\[[^\]]+\]|\S+|\s+)/g;
  let match: RegExpExecArray | null;
  let seenWord = 0;

  while ((match = regex.exec(line)) !== null) {
    const part = match[0];
    if (/^\s+$/.test(part)) {
      tokens.push({ text: part });
      continue;
    }

    if (part.startsWith('"') && part.endsWith('"')) {
      tokens.push({ text: part, tone: "str" });
    } else if (part === "->" || part === "=>") {
      tokens.push({ text: part, tone: "op" });
    } else if (part.startsWith("[") && part.endsWith("]")) {
      tokens.push({ text: part, tone: "meta" });
    } else if (seenWord === 0 && DECL_WORDS.has(part)) {
      tokens.push({ text: part, tone: "decl" });
    } else if (KW_WORDS.has(part)) {
      tokens.push({ text: part, tone: "kw" });
    } else {
      tokens.push({ text: part });
    }
    seenWord++;
  }

  return tokens;
}
