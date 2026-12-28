import type { DiffStatus, ParseMode, RawDiffLine } from "./entity-diff-parser";
import { cleanRustSpacing } from "./rust-format";

export type ServiceDepKind = "repo" | "service" | "ledger" | "dep";

export interface ParsedServiceDep {
  field: string;
  type: string;
  displayType: string;
  kind: ServiceDepKind;
  status: DiffStatus;
  oldType?: string;
}

export type ServiceStepKind =
  | "load"
  | "compute"
  | "call"
  | "branch"
  | "reject"
  | "fault"
  | "return"
  | "other";

export interface ParsedServiceStep {
  indent: number;
  op: "+" | "-" | " ";
  kind: ServiceStepKind;
  /** Cleaned text without the leading keyword (`computes`, `call`, `return`, etc.) when parsed cleanly */
  label?: string;
  text: string;
  /** Target dependency field if this step calls `self.<dep>.*` */
  depField?: string;
  depKind?: ServiceDepKind;
  depMethod?: string;
}

export interface ParsedDepCallEdge {
  depField: string;
  methods: string[];
  status: DiffStatus;
}

export interface ParsedServiceOp {
  kind: "op" | "query";
  name: string;
  params: string;
  oldParams?: string;
  returnType: string;
  oldReturnType?: string;
  accessMode: "write" | "read" | "io";
  status: DiffStatus;
  scope?: string;
  oldScope?: string;
  grant?: string;
  oldGrant?: string;
  rejects?: string;
  oldRejects?: string;
  steps: ParsedServiceStep[];
  depCalls: ParsedDepCallEdge[];
  entityCalls: string[];
}

export interface ParsedServiceSpec {
  mode: ParseMode;
  relPath: string;
  name: string;
  role?: string;
  crateName?: string;
  deps: ParsedServiceDep[];
  ops: ParsedServiceOp[];
  queries: ParsedServiceOp[];
}

function splitTopLevelComma(s: string): string[] {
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
    else if (c === "," && depth === 0) {
      const part = s.slice(start, i).trim();
      if (part) parts.push(part);
      start = i + 1;
    }
  }
  const tail = s.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

/** Extract clean display type name (e.g. `Arc<PaymentsLedger>` -> `PaymentsLedger`, `PayoutRepo<E>` -> `PayoutRepo`) */
function simplifyDepType(rawType: string): string {
  let t = cleanRustSpacing(rawType);
  const arcMatch = t.match(/^(?:Arc|Box|Option)<\s*(.+)\s*>$/);
  if (arcMatch) t = arcMatch[1].trim();
  const genericIdx = t.indexOf("<");
  if (genericIdx > 0) t = t.slice(0, genericIdx).trim();
  const colonIdx = t.lastIndexOf("::");
  if (colonIdx >= 0) t = t.slice(colonIdx + 2).trim();
  return t || rawType;
}

function parseDepsList(raw: string): Omit<ParsedServiceDep, "status">[] {
  const out: Omit<ParsedServiceDep, "status">[] = [];
  for (const part of splitTopLevelComma(raw)) {
    const colon = part.indexOf(":");
    if (colon <= 0) continue;
    const field = part.slice(0, colon).trim();
    let rest = part.slice(colon + 1).trim();
    let kind: ServiceDepKind = "dep";
    const tagMatch = rest.match(/\s*\[(repo|service|ledger|dep)\]\s*$/);
    if (tagMatch) {
      kind = tagMatch[1] as ServiceDepKind;
      rest = rest.slice(0, tagMatch.index).trim();
    }
    const cleanType = cleanRustSpacing(rest);
    out.push({
      field,
      type: cleanType,
      displayType: simplifyDepType(cleanType),
      kind,
    });
  }
  return out;
}

function diffDeps(
  oldList: Omit<ParsedServiceDep, "status">[],
  newList: Omit<ParsedServiceDep, "status">[],
): ParsedServiceDep[] {
  const oldByField = new Map(oldList.map((d) => [d.field, d]));
  const newByField = new Map(newList.map((d) => [d.field, d]));
  const out: ParsedServiceDep[] = [];

  for (const od of oldList) {
    if (!newByField.has(od.field)) {
      out.push({ ...od, status: "removed" });
    }
  }
  for (const nd of newList) {
    const od = oldByField.get(nd.field);
    if (!od) {
      out.push({ ...nd, status: "added" });
    } else if (od.type !== nd.type || od.kind !== nd.kind) {
      out.push({ ...nd, status: "modified", oldType: od.type });
    } else {
      out.push({ ...nd, status: "unchanged" });
    }
  }
  return out;
}

function parseOpHeader(trimmed: string): {
  kind: "op" | "query";
  name: string;
  params: string;
  returnType: string;
  accessMode: "write" | "read" | "io";
} | null {
  const m = trimmed.match(/^(op|query)\s+([a-zA-Z0-9_]+)\s*\((.*)\)(?:\s*->\s*(.+?))?:$/);
  if (!m) return null;
  const kind = m[1] as "op" | "query";
  const name = m[2];
  const params = cleanRustSpacing(m[3].trim());
  let ret = (m[4] ?? "").trim();
  let accessMode: "write" | "read" | "io" = kind === "query" ? "read" : "write";

  const mapMode = (raw: string): "write" | "read" | "io" =>
    raw === "io" ? "io" : raw === "write" ? "write" : "read";

  const modeMatch = ret.match(/\s*\[(write|read|query|io|fn)\]\s*$/);
  if (modeMatch) {
    accessMode = mapMode(modeMatch[1]);
    ret = ret.slice(0, modeMatch.index).trim();
  } else {
    const tailMatch = trimmed.match(/\[(write|read|query|io|fn)\]:$/);
    if (tailMatch) {
      accessMode = mapMode(tailMatch[1]);
    }
  }

  return {
    kind,
    name,
    params,
    returnType: cleanRustSpacing(ret),
    accessMode,
  };
}

/**
 * Find all `self.<depField>.<method>` calls inside a step expression.
 * Supports chained sub-services like `self.payments.payout_drafts().discard_draft(...)`.
 */
function extractSelfDepCalls(
  expr: string,
  depMap: Map<string, ParsedServiceDep>,
): { depField: string; method: string }[] {
  const found: { depField: string; method: string }[] = [];
  const seen = new Set<string>();
  const re = /\bself\.([a-z_][a-z0-9_]*)\.([a-z_][a-z0-9_]*)\s*(?:\(\)\s*\.\s*([a-z_][a-z0-9_]*))?/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(expr)) !== null) {
    const field = m[1];
    if (!depMap.has(field)) continue;
    const method = m[3] ? `${m[2]}.${m[3]}` : m[2];
    const key = `${field}:${method}`;
    if (!seen.has(key)) {
      seen.add(key);
      found.push({ depField: field, method });
    }
  }
  // Also catch `&self.<depField>` passed into a helper function (e.g. `deposit_functional_currency(&self.currency_policies)`)
  const refRe = /&\s*(?:mut\s+)?self\.([a-z_][a-z0-9_]*)\b(?!\s*\.)/g;
  while ((m = refRe.exec(expr)) !== null) {
    const field = m[1];
    if (!depMap.has(field)) continue;
    if (!found.some((f) => f.depField === field)) {
      found.push({ depField: field, method: "read" });
    }
  }
  return found;
}

const REPO_LOAD_RE = /\b(find|maybe_find|list|get|count|exists|lookup|fetch|load|by_)/i;
const RUST_STD_METHODS = new Set([
  "clone",
  "into",
  "as_str",
  "to_string",
  "to_owned",
  "is_some",
  "is_none",
  "is_empty",
  "is_ok",
  "is_err",
  "unwrap",
  "ok",
  "ok_or",
  "map",
  "and_then",
  "did_execute",
  "narrow_rejected",
  "into_iter",
  "iter",
  "collect",
  "len",
  "contains",
  "id",
  "status",
  "amount",
  "provider_id",
  "posting_accounts",
]);

function buildOp(
  header: {
    kind: "op" | "query";
    name: string;
    params: string;
    oldParams?: string;
    returnType: string;
    oldReturnType?: string;
    accessMode: "write" | "read" | "io";
  },
  status: DiffStatus,
  bodyLines: RawDiffLine[],
  depMap: Map<string, ParsedServiceDep>,
): ParsedServiceOp {
  let scope: string | undefined;
  let oldScope: string | undefined;
  let grant: string | undefined;
  let oldGrant: string | undefined;
  let rejects: string | undefined;
  let oldRejects: string | undefined;

  const steps: ParsedServiceStep[] = [];
  const loadedVars = new Set<string>();
  const entityCallsSet = new Set<string>();

  // Track old vs new dep calls per depField for accurate edge diffing
  const depCallAcc = new Map<
    string,
    { oldMethods: Set<string>; newMethods: Set<string>; methodOrder: string[] }
  >();

  const recordDepCall = (depField: string, method: string, op: "+" | "-" | " ") => {
    let acc = depCallAcc.get(depField);
    if (!acc) {
      acc = { oldMethods: new Set(), newMethods: new Set(), methodOrder: [] };
      depCallAcc.set(depField, acc);
    }
    if (!acc.methodOrder.includes(method)) acc.methodOrder.push(method);
    if (op === "-" || op === " ") acc.oldMethods.add(method);
    if (op === "+" || op === " ") acc.newMethods.add(method);
  };

  for (const ln of bodyLines) {
    const rawIndent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed) continue;

    // Metadata headers at indent 2
    if (rawIndent === 2) {
      if (trimmed.startsWith("scope:")) {
        const val = cleanRustSpacing(trimmed.slice("scope:".length).trim());
        if (ln.op === "-") oldScope = val;
        else if (ln.op === "+") scope = val;
        else {
          scope = val;
          oldScope = val;
        }
        continue;
      }
      if (trimmed.startsWith("grant:")) {
        const val = cleanRustSpacing(trimmed.slice("grant:".length).trim());
        if (ln.op === "-") oldGrant = val;
        else if (ln.op === "+") grant = val;
        else {
          grant = val;
          oldGrant = val;
        }
        continue;
      }
      if (trimmed.startsWith("rejects:")) {
        const val = cleanRustSpacing(trimmed.slice("rejects:".length).trim());
        if (ln.op === "-") oldRejects = val;
        else if (ln.op === "+") rejects = val;
        else {
          rejects = val;
          oldRejects = val;
        }
        continue;
      }
    }

    const level = Math.max(0, Math.floor((rawIndent - 2) / 2));
    const depCallsInLine = extractSelfDepCalls(trimmed, depMap);
    for (const dc of depCallsInLine) {
      recordDepCall(dc.depField, dc.method, ln.op);
    }
    const primaryDep = depCallsInLine[0];
    const primaryDepInfo = primaryDep ? depMap.get(primaryDep.depField) : undefined;

    let stepKind: ServiceStepKind = "other";
    let label: string | undefined;
    let bodyText = trimmed;

    if (trimmed.startsWith("computes ")) {
      bodyText = cleanRustSpacing(trimmed.slice("computes ".length).trim());
      const lhsMatch = bodyText.match(/^([a-z_][a-z0-9_]*)\b/);
      if (
        lhsMatch &&
        primaryDepInfo?.kind === "repo" &&
        REPO_LOAD_RE.test(primaryDep?.method ?? "")
      ) {
        stepKind = "load";
        label = "load";
        loadedVars.add(lhsMatch[1]);
      } else {
        stepKind = "compute";
        label = "let";
        if (lhsMatch && primaryDepInfo?.kind === "repo") {
          loadedVars.add(lhsMatch[1]);
        }
      }
    } else if (trimmed.startsWith("call ")) {
      stepKind = "call";
      bodyText = cleanRustSpacing(trimmed.slice("call ".length).trim());
      label = primaryDepInfo?.kind === "ledger" ? "ledger" : "call";
    } else if (trimmed.startsWith("return ")) {
      stepKind = "return";
      label = "return";
      bodyText = cleanRustSpacing(trimmed.slice("return ".length).trim());
    } else if (trimmed === "return") {
      stepKind = "return";
      label = "return";
      bodyText = "()";
    } else if (trimmed.startsWith("reject ")) {
      stepKind = "reject";
      label = "reject";
      bodyText = cleanRustSpacing(trimmed.slice("reject ".length).trim());
    } else if (trimmed.startsWith("fault ")) {
      stepKind = "fault";
      label = "fault";
      bodyText = cleanRustSpacing(trimmed.slice("fault ".length).trim());
    } else if (
      trimmed.startsWith("if ") ||
      trimmed.startsWith("else") ||
      trimmed.startsWith("match ") ||
      trimmed.startsWith("for ") ||
      trimmed.startsWith("while ") ||
      trimmed.startsWith("loop:") ||
      trimmed.includes("=>")
    ) {
      stepKind = "branch";
      bodyText = cleanRustSpacing(trimmed);
    } else {
      bodyText = cleanRustSpacing(trimmed);
    }

    // Track entity command invocations on loaded aggregate variables (e.g. `payout.cancel(...)`)
    for (const v of loadedVars) {
      const entityCallRe = new RegExp(`\\b${v}\\.([a-z_][a-z0-9_]*)\\s*\\(`, "g");
      let em: RegExpExecArray | null;
      while ((em = entityCallRe.exec(bodyText)) !== null) {
        if (!RUST_STD_METHODS.has(em[1])) {
          entityCallsSet.add(`${v}.${em[1]}`);
        }
      }
    }

    steps.push({
      indent: level,
      op: ln.op,
      kind: stepKind,
      label,
      text: bodyText,
      depField: primaryDep?.depField,
      depKind: primaryDepInfo?.kind,
      depMethod: primaryDep?.method,
    });
  }

  const depCalls: ParsedDepCallEdge[] = [];
  for (const [depField, acc] of depCallAcc.entries()) {
    const inOld = acc.oldMethods.size > 0;
    const inNew = acc.newMethods.size > 0;
    const st: DiffStatus =
      inNew && !inOld
        ? "added"
        : inOld && !inNew
          ? "removed"
          : acc.methodOrder.some(
                (m) => acc.oldMethods.has(m) !== acc.newMethods.has(m),
              )
            ? "modified"
            : "unchanged";
    depCalls.push({
      depField,
      methods: acc.methodOrder,
      status: st,
    });
  }

  return {
    kind: header.kind,
    name: header.name,
    params: header.params,
    oldParams: header.oldParams,
    returnType: header.returnType,
    oldReturnType: header.oldReturnType,
    accessMode: header.accessMode,
    status,
    scope: scope ?? oldScope,
    oldScope: scope && oldScope && scope !== oldScope ? oldScope : undefined,
    grant: grant ?? oldGrant,
    oldGrant: grant && oldGrant && grant !== oldGrant ? oldGrant : undefined,
    rejects: rejects ?? oldRejects,
    oldRejects: rejects && oldRejects && rejects !== oldRejects ? oldRejects : undefined,
    steps,
    depCalls,
    entityCalls: Array.from(entityCallsSet),
  };
}

/**
 * Unified parser for BOTH:
 * - `mode: "snapshot"` (Repo / PR Base `services/<crate>/<Service>.spec`)
 * - `mode: "diff"` (PR Review unified diff body)
 */
export function parseServiceSpec(
  relPath: string,
  text: string,
  mode: ParseMode,
): ParsedServiceSpec {
  const parts = relPath.split("/");
  const fallbackCrate = parts.length >= 3 ? parts[1] : undefined;
  const fallbackName = (parts[parts.length - 1] ?? relPath).replace(/\.spec$/, "");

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

  let name = fallbackName;
  let role: string | undefined;
  let crateName = fallbackCrate;

  let oldDepsRaw: string | null = null;
  let newDepsRaw: string | null = null;

  interface RawOpBlock {
    kind: "op" | "query";
    name: string;
    params: string;
    returnType: string;
    accessMode: "write" | "read" | "io";
    op: "+" | "-" | " ";
    lines: RawDiffLine[];
  }
  const rawBlocks: RawOpBlock[] = [];
  let currentBlock: RawOpBlock | null = null;

  for (const ln of rawLines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    if (indent === 0) {
      if (trimmed.startsWith("service ")) {
        currentBlock = null;
        const sm = trimmed.match(
          /^service\s+([A-Za-z0-9_]+)(?:\s+\[([^\]]+)\])?(?:\s+\[crate:\s*([^\]]+)\])?/,
        );
        if (sm) {
          name = sm[1];
          if (sm[2] && !sm[2].startsWith("crate:")) role = sm[2].trim();
          if (sm[3]) crateName = sm[3].trim();
          else if (sm[2]?.startsWith("crate:")) crateName = sm[2].slice(6).trim();
        }
        continue;
      }

      if (trimmed.startsWith("deps:")) {
        currentBlock = null;
        const val = trimmed.slice("deps:".length).trim();
        if (ln.op === "-") oldDepsRaw = val;
        else if (ln.op === "+") newDepsRaw = val;
        else {
          oldDepsRaw = val;
          newDepsRaw = val;
        }
        continue;
      }

      const opHdr = parseOpHeader(trimmed);
      if (opHdr) {
        currentBlock = { ...opHdr, op: ln.op, lines: [] };
        rawBlocks.push(currentBlock);
        continue;
      }
    }

    if (currentBlock) {
      currentBlock.lines.push(ln);
    }
  }

  // Parse deps
  let deps: ParsedServiceDep[] = [];
  if (oldDepsRaw !== null && newDepsRaw !== null) {
    deps =
      oldDepsRaw === newDepsRaw
        ? parseDepsList(newDepsRaw).map((d) => ({ ...d, status: "unchanged" as const }))
        : diffDeps(parseDepsList(oldDepsRaw), parseDepsList(newDepsRaw));
  } else if (newDepsRaw !== null) {
    deps = parseDepsList(newDepsRaw).map((d) => ({ ...d, status: "added" as const }));
  } else if (oldDepsRaw !== null) {
    deps = parseDepsList(oldDepsRaw).map((d) => ({ ...d, status: "removed" as const }));
  }

  const depMap = new Map(deps.map((d) => [d.field, d]));

  // Pair `- op name(...)` + `+ op name(...)` blocks into single modified ops
  const allOps: ParsedServiceOp[] = [];
  const consumed = new Set<number>();

  for (let i = 0; i < rawBlocks.length; i++) {
    if (consumed.has(i)) continue;
    const b = rawBlocks[i];

    if (b.op === "-") {
      const pairIdx = rawBlocks.findIndex(
        (other, j) =>
          j > i &&
          !consumed.has(j) &&
          other.op === "+" &&
          other.kind === b.kind &&
          other.name === b.name,
      );
      if (pairIdx !== -1) {
        consumed.add(pairIdx);
        const nb = rawBlocks[pairIdx];
        const combinedLines = [...b.lines, ...nb.lines];
        allOps.push(
          buildOp(
            {
              kind: nb.kind,
              name: nb.name,
              params: nb.params,
              oldParams: b.params !== nb.params ? b.params : undefined,
              returnType: nb.returnType,
              oldReturnType: b.returnType !== nb.returnType ? b.returnType : undefined,
              accessMode: nb.accessMode,
            },
            "modified",
            combinedLines,
            depMap,
          ),
        );
        continue;
      }
      allOps.push(buildOp(b, "removed", b.lines, depMap));
    } else if (b.op === "+") {
      allOps.push(buildOp(b, "added", b.lines, depMap));
    } else {
      const hasBodyDiff = b.lines.some((l) => l.op !== " ");
      allOps.push(buildOp(b, hasBodyDiff ? "modified" : "unchanged", b.lines, depMap));
    }
  }

  return {
    mode,
    relPath,
    name,
    role,
    crateName,
    deps,
    ops: allOps.filter((o) => o.kind === "op"),
    queries: allOps.filter((o) => o.kind === "query"),
  };
}
