export type DiffStatus = "added" | "removed" | "modified" | "unchanged";
export type ParseMode = "diff" | "snapshot";

export interface RawDiffLine {
  op: "+" | "-" | " ";
  text: string;
}

export interface TokenDiffChunk {
  op: "+" | "-" | " ";
  text: string;
}

export interface ParsedDataField {
  name: string;
  type: string;
  tags: string[];
  isNested: boolean;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedEventField {
  name: string;
  type: string;
  tags: string[];
  status?: DiffStatus;
  oldType?: string;
  oldTags?: string[];
}

export interface ParsedApplyAssignment {
  text: string;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedEventItem {
  name: string;
  rawPayload: string;
  fields: ParsedEventField[];
  applyEffect?: string;
  applyAssignments?: ParsedApplyAssignment[];
  status: DiffStatus;
}

export interface ParsedTransitionEdge {
  from: string[];
  commands: string[];
  to: string[];
  status: "added" | "removed" | "unchanged";
}

export interface ParsedTerminalState {
  name: string;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedGuardItem {
  kind: "reject" | "fault";
  errorName: string;
  condition: string;
  status: DiffStatus;
  oldKind?: "reject" | "fault";
  oldCondition?: string;
}

export interface ParsedEmitItem {
  eventName: string;
  payload: string;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedCreateSpec {
  name: string;
  needs: string;
  needsFields: ParsedEventField[];
  guards: ParsedGuardItem[];
  emits: ParsedEmitItem[];
  rawLines: RawDiffLine[];
}

export interface ParsedCommandDiff {
  name: string;
  oldName?: string;
  signature: string;
  oldSignature?: string;
  status: DiffStatus;
  idempotentOld?: string;
  idempotentNew?: string;
  guards: ParsedGuardItem[];
  emits: ParsedEmitItem[];
  mutations: RawDiffLine[];
  flowLines: RawDiffLine[];
}

export type FunctionMemberKind = "fn" | "factory" | "ctor" | "cmd" | "assert" | "ord";

export interface ParsedFunctionDiff {
  name: string;
  signature: string;
  body: string;
  bodyLines?: RawDiffLine[];
  guards?: ParsedGuardItem[];
  mutations?: RawDiffLine[];
  kind?: FunctionMemberKind;
  isFactory?: boolean;
  oldSignature?: string;
  oldBody?: string;
  status: DiffStatus;
}

export interface ParsedValueVariant {
  name: string;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedValueDiff {
  name: string;
  meta?: string;
  status: DiffStatus;
  unit?: string;
  consts: string[];
  wrappedType?: string;
  ord?: string;
  variants: ParsedValueVariant[];
  fields: ParsedDataField[];
  methods: ParsedFunctionDiff[];
  rawLines: RawDiffLine[];
}

export interface ParsedDtoItem {
  name: string;
  rawPayload: string;
  fields: ParsedEventField[];
  status: DiffStatus;
}

export interface ParsedRejectionItem {
  name: string;
  meta: string;
  variants: string[];
  status: "added" | "removed" | "unchanged";
}

export interface ParsedEntitySpec {
  mode: ParseMode;
  kind: "entity" | "values";
  relPath: string;
  name: string;
  idType?: string;
  crateName?: string;
  fields: ParsedDataField[];
  snapshotName?: string;
  snapshotFields: ParsedDataField[];
  changedRawFields: RawDiffLine[];
  events: ParsedEventItem[];
  apply: RawDiffLine[];
  transitions: ParsedTransitionEdge[];
  transitionsPartial: boolean;
  terminals: ParsedTerminalState[];
  createSpec: ParsedCreateSpec | null;
  changedCreateLines: RawDiffLine[];
  commands: ParsedCommandDiff[];
  assertions: ParsedCommandDiff[];
  functions: ParsedFunctionDiff[];
  values: ParsedValueDiff[];
  dtos: ParsedDtoItem[];
  rejections: ParsedRejectionItem[];
}

export function diffTokens(oldStr: string, newStr: string): TokenDiffChunk[] {
  const tokenize = (s: string) =>
    s.match(/[A-Za-z0-9_]+|::|->|=>|\s+|./g) ?? [];

  const a = tokenize(oldStr);
  const b = tokenize(newStr);
  const n = a.length;
  const m = b.length;

  if (n * m > 40000) {
    return [
      { op: "-", text: oldStr },
      { op: "+", text: newStr },
    ];
  }

  const dp: Uint16Array[] = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      if (a[i] === b[j]) dp[i][j] = dp[i + 1][j + 1] + 1;
      else dp[i][j] = dp[i + 1][j] >= dp[i][j + 1] ? dp[i + 1][j] : dp[i][j + 1];
    }
  }

  const raw: TokenDiffChunk[] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      raw.push({ op: " ", text: a[i] });
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      raw.push({ op: "-", text: a[i] });
      i++;
    } else {
      raw.push({ op: "+", text: b[j] });
      j++;
    }
  }
  while (i < n) raw.push({ op: "-", text: a[i++] });
  while (j < m) raw.push({ op: "+", text: b[j++] });

  const merged: TokenDiffChunk[] = [];
  for (const ch of raw) {
    const prev = merged[merged.length - 1];
    if (prev && prev.op === ch.op) prev.text += ch.text;
    else merged.push({ ...ch });
  }
  return merged;
}

export function shortVariantName(expr: string): string {
  const idx = expr.lastIndexOf("::");
  return idx !== -1 ? expr.slice(idx + 2).trim() : expr.trim();
}

function parseDataFieldLine(ln: RawDiffLine): ParsedDataField | null {
  const trimmed = ln.text.trim();
  if (!trimmed) return null;
  const isNested = trimmed.startsWith("nested ");
  const body = isNested ? trimmed.slice("nested ".length) : trimmed;
  const colon = body.indexOf(":");
  if (colon <= 0) return null;
  const name = body.slice(0, colon).trim();
  let rest = body.slice(colon + 1).trim();
  const tags: string[] = [];
  const tagMatch = rest.match(/\[([^\]]+)\]\s*$/);
  if (tagMatch) {
    rest = rest.slice(0, tagMatch.index).trim();
    for (const t of tagMatch[1].split(",")) {
      const s = t.trim();
      if (s) tags.push(s);
    }
  }
  return {
    name,
    type: rest,
    tags,
    isNested,
    status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
  };
}

function splitTopLevel(s: string, sep: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  let inQuotes = false;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c === '"' && s[i - 1] !== "\\") {
      inQuotes = !inQuotes;
      continue;
    }
    if (inQuotes) continue;
    if (c === "<" || c === "(" || c === "[" || c === "{") depth++;
    else if (c === ">" || c === ")" || c === "]" || c === "}") depth = Math.max(0, depth - 1);
    else if (c === sep && depth === 0) {
      parts.push(s.slice(start, i).trim());
      start = i + 1;
    }
  }
  const tail = s.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function parseEventLine(trimmed: string): { name: string; rawPayload: string; fields: ParsedEventField[] } | null {
  const m = trimmed.match(/^([A-Z][A-Za-z0-9_]*)(?:\s*\{(.*)\}|\s*\((.*)\))?$/);
  if (!m) return null;
  const name = m[1];
  const rawPayload = (m[2] ?? m[3] ?? "").trim();
  const fields: ParsedEventField[] = [];
  if (m[2]) {
    const parts = splitTopLevel(m[2], ",");
    for (const p of parts) {
      const colon = p.indexOf(":");
      if (colon > 0) {
        const fieldName = p.slice(0, colon).trim();
        let rest = p.slice(colon + 1).trim();
        const tags: string[] = [];
        const tagMatch = rest.match(/\s*\[([^\]]+)\]\s*$/);
        if (tagMatch) {
          rest = rest.slice(0, tagMatch.index).trim();
          for (const t of tagMatch[1].split(",")) {
            const s = t.trim();
            if (s) tags.push(s);
          }
        }
        fields.push({
          name: fieldName,
          type: rest,
          tags,
        });
      }
    }
  }
  return { name, rawPayload, fields };
}

function diffEventFields(
  oldFields: ParsedEventField[],
  newFields: ParsedEventField[],
): ParsedEventField[] {
  const oldByName = new Map<string, ParsedEventField>();
  for (const f of oldFields) oldByName.set(f.name, f);
  const newByName = new Map<string, ParsedEventField>();
  for (const f of newFields) newByName.set(f.name, f);

  const out: ParsedEventField[] = [];
  const emitted = new Set<string>();

  for (const nf of newFields) {
    const of = oldByName.get(nf.name);
    if (!of) {
      out.push({ ...nf, status: "added" });
    } else if (of.type !== nf.type || of.tags.join(",") !== nf.tags.join(",")) {
      out.push({
        ...nf,
        status: "modified",
        oldType: of.type !== nf.type ? of.type : undefined,
        oldTags: of.tags.join(",") !== nf.tags.join(",") ? of.tags : undefined,
      });
    } else {
      out.push({ ...nf, status: "unchanged" });
    }
    emitted.add(nf.name);
  }

  for (const of of oldFields) {
    if (!emitted.has(of.name) && !newByName.has(of.name)) {
      out.push({ ...of, status: "removed" });
    }
  }

  return out;
}

function diffApplyAssignments(
  oldApply: string | undefined,
  newApply: string | undefined,
): ParsedApplyAssignment[] {
  const oldParts = oldApply ? splitTopLevel(oldApply, ",") : [];
  const newParts = newApply ? splitTopLevel(newApply, ",") : [];
  if (oldApply === newApply) {
    return newParts.map((text) => ({ text, status: "unchanged" }));
  }

  const oldSet = new Set(oldParts);
  const newSet = new Set(newParts);
  const out: ParsedApplyAssignment[] = [];

  for (const text of oldParts) {
    if (!newSet.has(text)) {
      out.push({ text, status: "removed" });
    }
  }
  for (const text of newParts) {
    out.push({ text, status: oldSet.has(text) ? "unchanged" : "added" });
  }
  return out;
}

function parseTransitionLine(trimmed: string): Omit<ParsedTransitionEdge, "status"> | null {
  const m = trimmed.match(/^(.+?)\s*--\(([^)]*)\)-->\s*(.+)$/);
  if (!m) return null;
  const from = m[1]
    .split("|")
    .map((s) => s.trim())
    .filter(Boolean);
  const commands = m[2]
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  const toRaw = m[3].trim();
  const to =
    toRaw.startsWith("[") && toRaw.endsWith("]")
      ? toRaw
          .slice(1, -1)
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean)
      : [toRaw];
  return { from, commands, to };
}

function parseGuard(trimmed: string): { kind: "reject" | "fault"; errorName: string; condition: string } | null {
  const m = trimmed.match(/^(reject|fault)\s+([A-Za-z0-9_:]+)(?:\s+when\s+(.+))?$/);
  if (!m) return null;
  return {
    kind: m[1] as "reject" | "fault",
    errorName: m[2],
    condition: (m[3] ?? "").trim(),
  };
}

function parseEmit(trimmed: string): { eventName: string; payload: string } | null {
  const m = trimmed.match(/^emit\s+([A-Za-z0-9_:]+)(?:\s*(.*))?$/);
  if (!m) return null;
  return {
    eventName: shortVariantName(m[1]),
    payload: (m[2] ?? "").trim(),
  };
}

function parseFunctionLine(trimmed: string): {
  name: string;
  signature: string;
  body: string;
  kind: FunctionMemberKind;
  isFactory: boolean;
  isBlockHeader: boolean;
} | null {
  if (trimmed.startsWith("ord:")) {
    return {
      name: "ord",
      signature: "ord",
      body: trimmed.slice("ord:".length).trim(),
      kind: "ord",
      isFactory: false,
      isBlockHeader: false,
    };
  }

  let rest = trimmed;
  let kind: FunctionMemberKind = "fn";
  let isFactory = false;
  if (rest.startsWith("factory ")) {
    kind = "factory";
    isFactory = true;
    rest = rest.slice("factory ".length).trim();
  } else if (rest.startsWith("ctor ")) {
    kind = "ctor";
    rest = rest.slice("ctor ".length).trim();
  } else if (rest.startsWith("cmd ")) {
    kind = "cmd";
    rest = rest.slice("cmd ".length).trim();
  } else if (rest.startsWith("assert ")) {
    kind = "assert";
    rest = rest.slice("assert ".length).trim();
  } else if (rest.startsWith("fn ")) {
    kind = "fn";
    rest = rest.slice("fn ".length).trim();
  }

  // Multi-line block function header ending with `:` (e.g. `factory new_disbursal(...) -> NewDisbursal:` or `ctor try_from<u32>(...):`)
  if (rest.endsWith(":")) {
    const sig = rest.slice(0, -1).trim();
    const m = sig.match(/^([a-z_][a-zA-Z0-9_]*)(?:<[^>]*>)?\s*\(/);
    if (!m) return null;
    return { name: m[1], signature: sig, body: "", kind, isFactory, isBlockHeader: true };
  }

  // Single-line function: `name<T>(args) -> Ret = expr` (never match `=>` as `=`)
  const m = rest.match(
    /^([a-z_][a-zA-Z0-9_]*)((?:<[^>]*>)?\s*\([^)]*\)(?:\s*->\s*[^=]+)?)(?:\s*=\s*(?!>)(.+))?$/,
  );
  if (!m) return null;
  return {
    name: m[1],
    signature: `${m[1]}${m[2].trim()}`,
    body: (m[3] ?? "").trim(),
    kind,
    isFactory,
    isBlockHeader: false,
  };
}

interface RawCmdBlock {
  op: "+" | "-" | " ";
  name: string;
  signature: string;
  lines: RawDiffLine[];
}

function parseCommandBlocks(sectionLines: RawDiffLine[]): ParsedCommandDiff[] {
  const blocks: RawCmdBlock[] = [];
  let current: RawCmdBlock | null = null;

  for (const ln of sectionLines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed) continue;

    if (indent === 2 && /^[a-z_][a-zA-Z0-9_]*\s*\(/.test(trimmed) && trimmed.endsWith(":")) {
      const sig = trimmed.slice(0, -1).trim();
      const name = sig.slice(0, sig.indexOf("(")).trim();
      current = { op: ln.op, name, signature: sig, lines: [] };
      blocks.push(current);
      continue;
    }

    if (current) {
      current.lines.push(ln);
    }
  }

  const results: ParsedCommandDiff[] = [];
  for (let i = 0; i < blocks.length; i++) {
    const cur = blocks[i];
    const next = blocks[i + 1];

    if (cur.op === "-" && next && next.op === "+") {
      const combinedLines: RawDiffLine[] = [
        ...cur.lines.map((l) => ({ op: "-" as const, text: l.text })),
        ...next.lines,
      ];
      results.push(
        buildCommandDiff(
          next.name,
          next.signature,
          cur.name !== next.name ? cur.name : undefined,
          cur.signature !== next.signature ? cur.signature : undefined,
          "modified",
          combinedLines,
        ),
      );
      i++;
    } else {
      const hasChanges = cur.op !== " " || cur.lines.some((l) => l.op !== " ");
      const status: DiffStatus =
        cur.op === "+"
          ? "added"
          : cur.op === "-"
            ? "removed"
            : hasChanges
              ? "modified"
              : "unchanged";
      results.push(
        buildCommandDiff(cur.name, cur.signature, undefined, undefined, status, cur.lines),
      );
    }
  }

  return results;
}

function buildCommandDiff(
  name: string,
  signature: string,
  oldName: string | undefined,
  oldSignature: string | undefined,
  status: DiffStatus,
  lines: RawDiffLine[],
): ParsedCommandDiff {
  let idempotentOld: string | undefined;
  let idempotentNew: string | undefined;

  const removedGuards: { kind: "reject" | "fault"; errorName: string; condition: string }[] = [];
  const addedGuards: { kind: "reject" | "fault"; errorName: string; condition: string }[] = [];
  const unchangedGuards: { kind: "reject" | "fault"; errorName: string; condition: string }[] = [];

  const emits: ParsedEmitItem[] = [];
  const mutations: RawDiffLine[] = [];
  const flowLines: RawDiffLine[] = [];

  for (const ln of lines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed) continue;

    if (indent === 4) {
      if (trimmed.startsWith("idempotent_on:")) {
        const val = trimmed.slice("idempotent_on:".length).trim();
        if (ln.op === "-") idempotentOld = val;
        else if (ln.op === "+") idempotentNew = val;
        else {
          idempotentOld = val;
          idempotentNew = val;
        }
        continue;
      }

      if (trimmed.startsWith("mut:")) {
        mutations.push({ op: ln.op, text: trimmed.slice("mut:".length).trim() });
        continue;
      }

      if (trimmed.startsWith("mutates_child:")) {
        mutations.push({
          op: ln.op,
          text: `child ${trimmed.slice("mutates_child:".length).trim()}`,
        });
        continue;
      }

      const g = parseGuard(trimmed);
      if (g) {
        if (ln.op === "-") removedGuards.push(g);
        else if (ln.op === "+") addedGuards.push(g);
        else unchangedGuards.push(g);
        continue;
      }

      const em = parseEmit(trimmed);
      if (em) {
        emits.push({
          ...em,
          status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
        });
        continue;
      }

      if (trimmed === "flow:") continue;
    }

    if (indent === 6 && trimmed.startsWith("emit ")) {
      const em = parseEmit(trimmed);
      if (em) {
        emits.push({
          ...em,
          status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
        });
      }
      flowLines.push(ln);
      continue;
    }

    flowLines.push(ln);
  }

  const guards: ParsedGuardItem[] = [];
  const matchedAdded = new Set<number>();

  for (const ug of unchangedGuards) {
    guards.push({ ...ug, status: "unchanged" });
  }

  for (const rg of removedGuards) {
    const addIdx = addedGuards.findIndex(
      (ag, idx) => !matchedAdded.has(idx) && ag.errorName === rg.errorName,
    );
    if (addIdx !== -1) {
      matchedAdded.add(addIdx);
      const ag = addedGuards[addIdx];
      guards.push({
        kind: ag.kind,
        errorName: ag.errorName,
        condition: ag.condition,
        oldKind: rg.kind !== ag.kind ? rg.kind : undefined,
        oldCondition: rg.condition !== ag.condition ? rg.condition : undefined,
        status: "modified",
      });
    } else {
      guards.push({ ...rg, status: "removed" });
    }
  }

  addedGuards.forEach((ag, idx) => {
    if (!matchedAdded.has(idx)) {
      guards.push({ ...ag, status: "added" });
    }
  });

  const removedEmitNames = new Set(
    emits.filter((e) => e.status === "removed").map((e) => e.eventName),
  );
  const addedEmitNames = new Set(
    emits.filter((e) => e.status === "added").map((e) => e.eventName),
  );

  const dedupEmits: ParsedEmitItem[] = [];
  const seenEmitKey = new Set<string>();
  for (const e of emits) {
    if (
      (e.status === "removed" || e.status === "added") &&
      removedEmitNames.has(e.eventName) &&
      addedEmitNames.has(e.eventName)
    ) {
      if (e.status === "removed") continue;
      const key = `unchanged:${e.eventName}`;
      if (!seenEmitKey.has(key)) {
        seenEmitKey.add(key);
        dedupEmits.push({ ...e, status: "unchanged" });
      }
      continue;
    }
    const key = `${e.status}:${e.eventName}`;
    if (!seenEmitKey.has(key)) {
      seenEmitKey.add(key);
      dedupEmits.push(e);
    }
  }

  return {
    name,
    oldName,
    signature,
    oldSignature,
    status,
    idempotentOld,
    idempotentNew,
    guards,
    emits: dedupEmits,
    mutations,
    flowLines,
  };
}

function parseFieldList(raw: string): ParsedEventField[] {
  const fields: ParsedEventField[] = [];
  for (const p of splitTopLevel(raw, ",")) {
    const colon = p.indexOf(":");
    if (colon > 0) {
      const fieldName = p.slice(0, colon).trim();
      let rest = p.slice(colon + 1).trim();
      const tags: string[] = [];
      const tagMatch = rest.match(/\s*\[([^\]]+)\]\s*$/);
      if (tagMatch) {
        rest = rest.slice(0, tagMatch.index).trim();
        for (const t of tagMatch[1].split(",")) {
          const s = t.trim();
          if (s) tags.push(s);
        }
      }
      fields.push({ name: fieldName, type: rest, tags });
    }
  }
  return fields;
}

function parseCreateBlock(lines: RawDiffLine[]): ParsedCreateSpec | null {
  if (lines.length === 0) return null;
  const header = lines[0].text.trim();
  const m = header.match(/^create\s+([^:]+):?/);
  const name = m ? m[1].trim() : "Create";
  let oldNeeds = "";
  let newNeeds = "";
  let hasNeedsDiff = false;
  const guards: ParsedGuardItem[] = [];
  const emits: ParsedEmitItem[] = [];

  for (const ln of lines.slice(1)) {
    const trimmed = ln.text.trim();
    if (!trimmed) continue;
    if (trimmed.startsWith("needs:")) {
      const val = trimmed.slice("needs:".length).trim();
      if (ln.op === "-") {
        oldNeeds = val;
        hasNeedsDiff = true;
      } else if (ln.op === "+") {
        newNeeds = val;
        hasNeedsDiff = true;
      } else {
        oldNeeds = val;
        newNeeds = val;
      }
    } else {
      const g = parseGuard(trimmed);
      if (g) {
        guards.push({
          ...g,
          status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
        });
        continue;
      }
      const em = parseEmit(trimmed);
      if (em) {
        emits.push({
          ...em,
          status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
        });
      }
    }
  }

  const needs = newNeeds || oldNeeds;
  const needsFields = hasNeedsDiff
    ? diffEventFields(
        oldNeeds ? parseFieldList(oldNeeds) : [],
        newNeeds ? parseFieldList(newNeeds) : [],
      )
    : needs
      ? parseFieldList(needs).map((f) => ({ ...f, status: "unchanged" as const }))
      : [];

  return { name, needs, needsFields, guards, emits, rawLines: lines };
}

function parseFunctionsSection(sectionLines: RawDiffLine[]): ParsedFunctionDiff[] {
  interface RawFnEntry {
    op: "+" | "-" | " ";
    name: string;
    signature: string;
    body: string;
    bodyLines: RawDiffLine[];
    guards: ParsedGuardItem[];
    mutations: RawDiffLine[];
    kind: FunctionMemberKind;
    isFactory: boolean;
  }

  const entries: RawFnEntry[] = [];
  let currentBlock: RawFnEntry | null = null;

  for (const ln of sectionLines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed) continue;

    // Indented lines (> 2 spaces) belong to the active multi-line function/ctor/cmd/assert block
    if (indent > 2) {
      if (currentBlock) {
        if (indent === 4) {
          const g = parseGuard(trimmed);
          if (g) {
            currentBlock.guards.push({
              ...g,
              status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
            });
            continue;
          }
          if (trimmed.startsWith("mut:")) {
            currentBlock.mutations.push({
              op: ln.op,
              text: trimmed.slice("mut:".length).trim(),
            });
            continue;
          }
        }
        currentBlock.bodyLines.push(ln);
      }
      continue;
    }

    currentBlock = null;
    const f = parseFunctionLine(trimmed);
    if (!f) continue;

    const entry: RawFnEntry = {
      op: ln.op,
      name: f.name,
      signature: f.signature,
      body: f.body,
      bodyLines: [],
      guards: [],
      mutations: [],
      kind: f.kind,
      isFactory: f.isFactory,
    };
    entries.push(entry);
    if (f.isBlockHeader) {
      currentBlock = entry;
    }
  }

  const removed = entries.filter((e) => e.op === "-");
  const added = entries.filter((e) => e.op === "+");
  const unchanged = entries.filter((e) => e.op === " ");

  const toOut = (
    e: RawFnEntry,
    status: DiffStatus,
    oldSignature?: string,
    oldBody?: string,
  ): ParsedFunctionDiff => ({
    name: e.name,
    signature: e.signature,
    body: e.body,
    bodyLines: e.bodyLines.length > 0 ? e.bodyLines : undefined,
    guards: e.guards.length > 0 ? e.guards : undefined,
    mutations: e.mutations.length > 0 ? e.mutations : undefined,
    kind: e.kind,
    isFactory: e.isFactory || undefined,
    oldSignature,
    oldBody,
    status,
  });

  const out: ParsedFunctionDiff[] = [];
  const matchedAdded = new Set<number>();

  for (const uf of unchanged) {
    const hasDiffInBody =
      uf.bodyLines.some((l) => l.op !== " ") ||
      uf.guards.some((g) => g.status !== "unchanged") ||
      uf.mutations.some((m) => m.op !== " ");
    out.push(toOut(uf, hasDiffInBody ? "modified" : "unchanged"));
  }
  for (const rf of removed) {
    const idx = added.findIndex((af, i) => !matchedAdded.has(i) && af.name === rf.name);
    if (idx !== -1) {
      matchedAdded.add(idx);
      const af = added[idx];
      out.push(
        toOut(
          af,
          "modified",
          rf.signature !== af.signature ? rf.signature : undefined,
          rf.body !== af.body ? rf.body : undefined,
        ),
      );
    } else {
      out.push(toOut(rf, "removed"));
    }
  }
  added.forEach((af, i) => {
    if (!matchedAdded.has(i)) {
      out.push(toOut(af, "added"));
    }
  });

  return out;
}

function parseValuesFile(
  mode: ParseMode,
  relPath: string,
  crateName: string | undefined,
  rawLines: RawDiffLine[],
): ParsedEntitySpec {
  const values: ParsedValueDiff[] = [];
  const dtos: ParsedDtoItem[] = [];
  const rejections: ParsedRejectionItem[] = [];

  let activeTop: "" | "rejections" | "dtos" | "value" = "";
  let currentRej: ParsedRejectionItem | null = null;
  let currentVal: {
    name: string;
    meta?: string;
    op: "+" | "-" | " ";
    lines: RawDiffLine[];
  } | null = null;

  const flushVal = () => {
    if (currentVal) {
      values.push(finalizeValueBlock(currentVal));
      currentVal = null;
    }
  };

  for (const ln of rawLines) {
    const trimmed = ln.text.trim();
    const indent = ln.text.length - ln.text.trimStart().length;
    if (!trimmed || trimmed.startsWith("#")) continue;

    if (indent === 0) {
      if (trimmed === "rejections:") {
        flushVal();
        activeTop = "rejections";
        currentRej = null;
        continue;
      }
      if (trimmed === "dtos:") {
        flushVal();
        activeTop = "dtos";
        currentRej = null;
        continue;
      }
      if (trimmed.startsWith("value ")) {
        flushVal();
        activeTop = "value";
        currentRej = null;
        const rest = trimmed.slice("value ".length).trim();
        const bracketIdx = rest.indexOf("[");
        const name = (bracketIdx > 0 ? rest.slice(0, bracketIdx) : rest)
          .replace(/:$/, "")
          .trim();
        const meta = bracketIdx > 0 ? rest.slice(bracketIdx).trim() : undefined;
        currentVal = { name, meta, op: ln.op, lines: [] };
        continue;
      }
    }

    if (activeTop === "rejections") {
      if (indent === 2 && trimmed.startsWith("rejection ")) {
        const rest = trimmed.slice("rejection ".length).trim();
        const bracketIdx = rest.indexOf("[");
        const name = (bracketIdx > 0 ? rest.slice(0, bracketIdx) : rest).trim();
        const meta = bracketIdx > 0 ? rest.slice(bracketIdx).trim() : "";
        currentRej = {
          name,
          meta,
          variants: [],
          status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
        };
        rejections.push(currentRej);
      } else if (indent >= 4 && currentRej) {
        currentRej.variants.push(trimmed);
      }
      continue;
    }

    if (activeTop === "dtos") {
      if (indent === 2) {
        const parsedDto = parseEventLine(trimmed);
        if (parsedDto) {
          const st: DiffStatus =
            ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged";
          // Pair `- DtoName` immediately followed by `+ DtoName` into a single modified DTO
          if (st === "added") {
            const prevIdx = dtos.findIndex(
              (d) => d.name === parsedDto.name && d.status === "removed",
            );
            if (prevIdx !== -1) {
              const oldDto = dtos[prevIdx];
              dtos[prevIdx] = {
                name: parsedDto.name,
                rawPayload: parsedDto.rawPayload,
                fields: diffEventFields(oldDto.fields, parsedDto.fields),
                status: "modified",
              };
              continue;
            }
          }
          dtos.push({
            ...parsedDto,
            status: st,
          });
        }
      }
      continue;
    }

    if (activeTop === "value" && currentVal) {
      currentVal.lines.push(ln);
    }
  }
  flushVal();

  const finalValues =
    mode === "diff"
      ? values.filter((v) => v.status !== "unchanged")
      : values;

  return {
    mode,
    kind: "values",
    relPath,
    name: crateName ? `${crateName} values` : "_values",
    crateName,
    fields: [],
    snapshotFields: [],
    changedRawFields: [],
    events: [],
    apply: [],
    transitions: [],
    transitionsPartial: false,
    terminals: [],
    createSpec: null,
    changedCreateLines: [],
    commands: [],
    assertions: [],
    functions: [],
    values: finalValues.length > 0 ? finalValues : values,
    dtos:
      mode === "diff"
        ? dtos.filter((d) => d.status !== "unchanged")
        : dtos,
    rejections:
      mode === "diff"
        ? rejections.filter((r) => r.status !== "unchanged")
        : rejections,
  };
}

function finalizeValueBlock(block: {
  name: string;
  meta?: string;
  op: "+" | "-" | " ";
  lines: RawDiffLine[];
}): ParsedValueDiff {
  let oldVariants: string[] | null = null;
  let newVariants: string[] | null = null;
  let unit: string | undefined;
  let wrappedType: string | undefined;
  let ord: string | undefined;
  const consts: string[] = [];
  const fields: ParsedDataField[] = [];
  const memberLines: RawDiffLine[] = [];

  let inMemberBlock = false;

  for (const ln of block.lines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed) continue;

    // Indented lines (> 2 spaces) belong to the active ctor/cmd/assert/fn block
    if (indent > 2) {
      if (inMemberBlock) {
        memberLines.push(ln);
      }
      continue;
    }

    inMemberBlock = false;

    if (trimmed.startsWith("variants:")) {
      const list = splitTopLevel(trimmed.slice("variants:".length), "|")
        .map((s) => s.trim())
        .filter(Boolean);
      if (ln.op === "-") oldVariants = list;
      else if (ln.op === "+") newVariants = list;
      else {
        oldVariants = list;
        newVariants = list;
      }
      continue;
    }

    if (trimmed.startsWith("unit:")) {
      if (ln.op !== "-") unit = trimmed.slice("unit:".length).trim();
      continue;
    }

    if (trimmed.startsWith("consts:")) {
      if (ln.op !== "-") {
        const items = splitTopLevel(trimmed.slice("consts:".length), ",")
          .map((s) => s.trim())
          .filter(Boolean);
        for (const item of items) {
          if (!consts.includes(item)) consts.push(item);
        }
      }
      continue;
    }

    if (trimmed.startsWith("ord:")) {
      if (ln.op !== "-") ord = trimmed.slice("ord:".length).trim();
      continue;
    }

    if (trimmed.startsWith("fields:")) {
      const rest = trimmed.slice("fields:".length).trim();
      const status: "added" | "removed" | "unchanged" =
        ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged";
      const parts = splitTopLevel(rest, ",");
      let parsedNamed = 0;
      for (const part of parts) {
        // Match `field_name: Type` (single colon, not `::`)
        const m = part.match(/^([a-z_][a-zA-Z0-9_]*)\s*:\s*(?!:)(.+)$/);
        if (m) {
          parsedNamed++;
          fields.push({
            name: m[1].trim(),
            type: m[2].trim(),
            tags: [],
            isNested: false,
            status,
          });
        }
      }
      if (parsedNamed === 0 && rest && ln.op !== "-") {
        wrappedType = rest;
      }
      continue;
    }

    if (
      trimmed.startsWith("fn ") ||
      trimmed.startsWith("ctor ") ||
      trimmed.startsWith("cmd ") ||
      trimmed.startsWith("assert ")
    ) {
      memberLines.push(ln);
      if (trimmed.endsWith(":")) {
        inMemberBlock = true;
      }
      continue;
    }
  }

  const variants: ParsedValueVariant[] = [];
  if (oldVariants || newVariants) {
    const oldSet = new Set(oldVariants ?? []);
    const newSet = new Set(newVariants ?? []);
    const ordered = newVariants ?? oldVariants ?? [];
    for (const v of ordered) {
      if (oldSet.has(v) && newSet.has(v)) variants.push({ name: v, status: "unchanged" });
      else if (newSet.has(v)) variants.push({ name: v, status: "added" });
      else variants.push({ name: v, status: "removed" });
    }
    if (oldVariants && newVariants) {
      for (const v of oldVariants) {
        if (!newSet.has(v)) variants.push({ name: v, status: "removed" });
      }
    }
  }

  const methods = parseFunctionsSection(memberLines);
  const hasChange = block.op !== " " || block.lines.some((l) => l.op !== " ");
  const status: DiffStatus =
    block.op === "+"
      ? "added"
      : block.op === "-"
        ? "removed"
        : hasChange
          ? "modified"
          : "unchanged";

  return {
    name: block.name,
    meta: block.meta,
    status,
    unit,
    consts,
    wrappedType,
    ord,
    variants,
    fields,
    methods,
    rawLines: block.lines,
  };
}

/**
 * Unified parser for BOTH:
 * - `mode: "snapshot"` (Atlas `.spec` file)
 * - `mode: "diff"` (Review unified diff body)
 */
export function parseEntitySpec(
  relPath: string,
  text: string,
  mode: ParseMode,
): ParsedEntitySpec {
  const parts = relPath.split("/");
  const crateName = parts.length >= 3 ? parts[1] : undefined;
  const baseName = (parts[parts.length - 1] ?? relPath).replace(/\.spec$/, "");

  const rawLines: RawDiffLine[] = [];
  for (const line of text.split("\n")) {
    if (mode === "diff") {
      if (line.startsWith("@@") || line.startsWith("---") || line.startsWith("+++")) {
        continue;
      }
      if (line.startsWith("+")) rawLines.push({ op: "+", text: line.slice(1) });
      else if (line.startsWith("-")) rawLines.push({ op: "-", text: line.slice(1) });
      else if (line.startsWith(" ")) rawLines.push({ op: " ", text: line.slice(1) });
      else if (line.length > 0) rawLines.push({ op: " ", text: line });
    } else {
      rawLines.push({ op: " ", text: line });
    }
  }

  if (baseName === "_values") {
    return parseValuesFile(mode, relPath, crateName, rawLines);
  }

  let idType: string | undefined;
  let parsedName = baseName;
  let parsedCrate = crateName;
  let snapshotName: string | undefined;

  const sections: Record<string, RawDiffLine[]> = {
    data: [],
    snapshot: [],
    events: [],
    apply: [],
    transitions: [],
    create: [],
    commands: [],
    assertions: [],
    functions: [],
  };

  let activeSection = "";
  let transitionsPartial = false;
  for (const ln of rawLines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    if (indent === 0) {
      const entityHeader = trimmed.match(
        /^entity\s+([A-Za-z0-9_]+)(?:\s*\(id:\s*([^)]+)\))?(?:\s*\[crate:\s*([^\]]+)\])?/,
      );
      if (entityHeader) {
        parsedName = entityHeader[1];
        if (entityHeader[2]) idType = entityHeader[2].trim();
        if (entityHeader[3]) parsedCrate = entityHeader[3].trim();
        continue;
      }
      if (trimmed.startsWith("data:")) {
        activeSection = "data";
        continue;
      }
      if (trimmed.startsWith("snapshot ")) {
        activeSection = "snapshot";
        snapshotName = trimmed.slice("snapshot ".length).replace(/:$/, "").trim();
        continue;
      }
      if (trimmed.startsWith("snapshot:")) {
        activeSection = "snapshot";
        continue;
      }
      if (trimmed.startsWith("events:")) {
        activeSection = "events";
        continue;
      }
      if (trimmed.startsWith("apply:")) {
        activeSection = "apply";
        continue;
      }
      if (trimmed.startsWith("transitions")) {
        activeSection = "transitions";
        if (trimmed.includes("(partial)") && ln.op !== "-") {
          transitionsPartial = true;
        }
        continue;
      }
      if (trimmed.startsWith("create ")) {
        activeSection = "create";
        sections.create.push(ln);
        continue;
      }
      if (trimmed.startsWith("commands:")) {
        activeSection = "commands";
        continue;
      }
      if (trimmed.startsWith("assertions:")) {
        activeSection = "assertions";
        continue;
      }
      if (trimmed.startsWith("functions:") || trimmed.startsWith("queries:")) {
        activeSection = "functions";
        continue;
      }
    }

    if (activeSection && sections[activeSection]) {
      sections[activeSection].push(ln);
    }
  }

  // Parse data fields & optional snapshot fields
  const fields: ParsedDataField[] = [];
  for (const ln of sections.data) {
    const f = parseDataFieldLine(ln);
    if (f) fields.push(f);
  }
  const snapshotFields: ParsedDataField[] = [];
  for (const ln of sections.snapshot) {
    const f = parseDataFieldLine(ln);
    if (f) snapshotFields.push(f);
  }

  // Map apply effects separately for base (-) and head (+) so diffs compare old vs new cleanly
  const oldApplyByEvent = new Map<string, string>();
  const newApplyByEvent = new Map<string, string>();
  for (const ln of sections.apply) {
    const trimmed = ln.text.trim();
    const colon = trimmed.indexOf(":");
    if (colon > 0) {
      const evName = trimmed.slice(0, colon).trim();
      const rhs = trimmed.slice(colon + 1).trim();
      if (ln.op === "-") {
        oldApplyByEvent.set(evName, rhs);
      } else if (ln.op === "+") {
        newApplyByEvent.set(evName, rhs);
      } else {
        oldApplyByEvent.set(evName, rhs);
        newApplyByEvent.set(evName, rhs);
      }
    }
  }

  // Parse events and pair `- EventName` + `+ EventName` into a single `modified` event with field-level diff
  const rawEvents: {
    name: string;
    rawPayload: string;
    fields: ParsedEventField[];
    op: "+" | "-" | " ";
  }[] = [];
  for (const ln of sections.events) {
    const parsed = parseEventLine(ln.text.trim());
    if (!parsed) continue;
    rawEvents.push({ ...parsed, op: ln.op });
  }

  const events: ParsedEventItem[] = [];
  const consumedAdded = new Set<number>();

  for (let i = 0; i < rawEvents.length; i++) {
    if (consumedAdded.has(i)) continue;
    const item = rawEvents[i];

    if (item.op === "-") {
      // Look for matching `+` with the same event name
      const addIdx = rawEvents.findIndex(
        (other, j) => j > i && !consumedAdded.has(j) && other.op === "+" && other.name === item.name,
      );
      if (addIdx !== -1) {
        consumedAdded.add(addIdx);
        const added = rawEvents[addIdx];
        const oldApply = oldApplyByEvent.get(item.name);
        const newApply = newApplyByEvent.get(item.name);
        const applyAssignments = diffApplyAssignments(oldApply, newApply);
        events.push({
          name: added.name,
          rawPayload: added.rawPayload,
          fields: diffEventFields(item.fields, added.fields),
          applyEffect: newApply ?? oldApply,
          applyAssignments: applyAssignments.length > 0 ? applyAssignments : undefined,
          status: "modified",
        });
      } else {
        const oldApply = oldApplyByEvent.get(item.name);
        events.push({
          name: item.name,
          rawPayload: item.rawPayload,
          fields: item.fields.map((f) => ({ ...f, status: "removed" })),
          applyEffect: oldApply,
          applyAssignments: oldApply
            ? splitTopLevel(oldApply, ",").map((text) => ({ text, status: "removed" }))
            : undefined,
          status: "removed",
        });
      }
    } else if (item.op === "+") {
      const newApply = newApplyByEvent.get(item.name);
      events.push({
        name: item.name,
        rawPayload: item.rawPayload,
        fields: item.fields.map((f) => ({ ...f, status: "added" })),
        applyEffect: newApply,
        applyAssignments: newApply
          ? splitTopLevel(newApply, ",").map((text) => ({ text, status: "added" }))
          : undefined,
        status: "added",
      });
    } else {
      const oldApply = oldApplyByEvent.get(item.name);
      const newApply = newApplyByEvent.get(item.name);
      const applyChanged = oldApply !== newApply;
      const applyAssignments = diffApplyAssignments(oldApply, newApply);
      events.push({
        name: item.name,
        rawPayload: item.rawPayload,
        fields: item.fields.map((f) => ({ ...f, status: "unchanged" })),
        applyEffect: newApply ?? oldApply,
        applyAssignments: applyAssignments.length > 0 ? applyAssignments : undefined,
        status: applyChanged ? "modified" : "unchanged",
      });
    }
  }

  // Parse transitions + terminal states
  const transitions: ParsedTransitionEdge[] = [];
  let oldTerminals: string[] | null = null;
  let newTerminals: string[] | null = null;

  for (const ln of sections.transitions) {
    const trimmed = ln.text.trim();
    if (trimmed.startsWith("terminal:")) {
      const list = trimmed
        .slice("terminal:".length)
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      if (ln.op === "-") oldTerminals = list;
      else if (ln.op === "+") newTerminals = list;
      else {
        oldTerminals = list;
        newTerminals = list;
      }
      continue;
    }
    const edge = parseTransitionLine(trimmed);
    if (edge) {
      transitions.push({
        ...edge,
        status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
      });
    }
  }

  const terminals: ParsedTerminalState[] = [];
  if (oldTerminals || newTerminals) {
    const oldSet = new Set(oldTerminals ?? []);
    const newSet = new Set(newTerminals ?? []);
    const allNames = Array.from(new Set([...(newTerminals ?? []), ...(oldTerminals ?? [])]));
    for (const name of allNames) {
      if (oldSet.has(name) && newSet.has(name)) {
        terminals.push({ name, status: "unchanged" });
      } else if (newSet.has(name)) {
        terminals.push({ name, status: "added" });
      } else {
        terminals.push({ name, status: "removed" });
      }
    }
  }

  return {
    mode,
    kind: "entity",
    relPath,
    name: parsedName,
    idType,
    crateName: parsedCrate,
    fields,
    snapshotName,
    snapshotFields,
    changedRawFields: sections.data.filter((l) => l.op !== " "),
    events,
    apply: sections.apply.filter((l) => l.op !== " "),
    transitions,
    transitionsPartial,
    terminals,
    createSpec: parseCreateBlock(sections.create),
    changedCreateLines: sections.create.filter((l) => l.op !== " "),
    commands: parseCommandBlocks(sections.commands),
    assertions: parseCommandBlocks(sections.assertions),
    functions: parseFunctionsSection(sections.functions),
    values: [],
    dtos: [],
    rejections: [],
  };
}
