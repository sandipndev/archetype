import type { DiffStatus, ParseMode, RawDiffLine } from "./entity-diff-parser";
import { cleanRustSpacing } from "./rust-format";

export type EffectKind = "sync" | "effect" | "sub_effect";

export type EffectArrowTag =
  | "service"
  | "repo"
  | "create"
  | "cmd"
  | "query"
  | "guard"
  | "ledger"
  | "spawn"
  | "io"
  | "effect"
  | "other";

export interface ParsedEffectTarget {
  tag: EffectArrowTag;
  rawTarget: string;
  /** Optional explicit crate prefix e.g. `core-party` in `core-party::CreateIndividualParty::run` */
  targetCrate?: string;
  /** Type/symbol name e.g. `WithdrawalService`, `Role`, `CreateIndividualParty` */
  targetType: string;
  /** Method/command name e.g. `initiate_withdrawal`, `merge_permission_sets`, `run` */
  targetMethod?: string;
  status: "added" | "removed" | "unchanged";
}

export interface ParsedEffectAuthz {
  kind: string; // mint_write | mint_io | system_io | ...
  object?: string;
  action?: string;
  raw: string;
}

export interface ParsedEffectStage {
  index: number;
  kind: "io" | "tx" | string;
  authz?: ParsedEffectAuthz;
  targets: ParsedEffectTarget[];
  status: DiffStatus;
}

export interface ParsedEffectRunStep {
  indent: number;
  op: "+" | "-" | " ";
  kind: "compute" | "call" | "return" | "reject" | "fault" | "branch" | "other";
  text: string;
}

export interface ParsedEffectSpec {
  mode: ParseMode;
  relPath: string;
  kind: EffectKind;
  name: string;
  actorName?: string;
  tags: string[];
  crateName?: string;
  inputType?: string;
  oldInputType?: string;
  outputType?: string;
  oldOutputType?: string;
  rejects?: string;
  oldRejects?: string;
  scope?: string;
  oldScope?: string;
  consts: string[];
  stages: ParsedEffectStage[];
  runSteps: ParsedEffectRunStep[];
}

function parseAuthz(raw: string): ParsedEffectAuthz {
  const m = raw.match(/^([a-zA-Z0-9_]+)\s*\((.*)\)$/);
  if (!m) return { kind: raw, raw };
  const kind = m[1];
  const args = m[2]
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
  if (args.length >= 2) {
    return { kind, object: args[0], action: args[1], raw };
  }
  return { kind, object: args[0], raw };
}

function parseTargetLine(
  rawTag: string,
  rawTarget: string,
  op: "+" | "-" | " ",
): ParsedEffectTarget {
  const knownTags: Set<string> = new Set([
    "service",
    "repo",
    "create",
    "cmd",
    "query",
    "guard",
    "ledger",
    "spawn",
    "io",
    "effect",
  ]);
  const tag: EffectArrowTag = knownTags.has(rawTag)
    ? (rawTag as EffectArrowTag)
    : "other";

  const trimmed = rawTarget.trim();
  const segments = trimmed.split("::").filter(Boolean);
  let targetCrate: string | undefined;
  let targetType = trimmed;
  let targetMethod: string | undefined;

  if (segments.length >= 3 && /^[a-z0-9_-]+$/.test(segments[0])) {
    targetCrate = segments[0];
    targetType = segments[1];
    targetMethod = segments.slice(2).join("::");
  } else if (segments.length >= 2) {
    targetType = segments[0];
    targetMethod = segments.slice(1).join("::");
  } else if (segments.length === 1) {
    targetType = segments[0];
  }

  return {
    tag,
    rawTarget: trimmed,
    targetCrate,
    targetType,
    targetMethod,
    status: op === "+" ? "added" : op === "-" ? "removed" : "unchanged",
  };
}

function parseSig(val: string): { input: string; output: string } {
  const arrowIdx = val.indexOf("->");
  if (arrowIdx === -1) {
    return { input: cleanRustSpacing(val), output: "" };
  }
  return {
    input: cleanRustSpacing(val.slice(0, arrowIdx).trim()),
    output: cleanRustSpacing(val.slice(arrowIdx + 2).trim()),
  };
}

/**
 * Unified parser for BOTH:
 * - `mode: "snapshot"` (Repo / PR Base `effects/<crate>/<Effect>.spec`)
 * - `mode: "diff"` (PR Review unified diff body)
 */
export function parseEffectSpec(
  relPath: string,
  text: string,
  mode: ParseMode,
): ParsedEffectSpec {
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

  let kind: EffectKind = "sync";
  let name = fallbackName;
  let actorName: string | undefined;
  let tags: string[] = [];
  let crateName = fallbackCrate;

  let oldSig: { input: string; output: string } | null = null;
  let newSig: { input: string; output: string } | null = null;
  let oldRejects: string | undefined;
  let newRejects: string | undefined;
  let oldScope: string | undefined;
  let newScope: string | undefined;
  const consts: string[] = [];

  const stages: ParsedEffectStage[] = [];
  const runSteps: ParsedEffectRunStep[] = [];

  let activeSection: "" | "stages" | "run" = "";
  let currentStage: ParsedEffectStage | null = null;

  for (const ln of rawLines) {
    const indent = ln.text.length - ln.text.trimStart().length;
    const trimmed = ln.text.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;

    if (indent === 0) {
      const hdrMatch = trimmed.match(
        /^(sync|effect|sub_effect)\s+([A-Za-z0-9_]+)(?:\s+"([^"]*)")?(.*)$/,
      );
      if (hdrMatch) {
        activeSection = "";
        currentStage = null;
        if (ln.op !== "-" || !actorName) {
          kind = hdrMatch[1] as EffectKind;
          name = hdrMatch[2];
          if (hdrMatch[3]) actorName = hdrMatch[3];
          const tail = hdrMatch[4] ?? "";
          const extractedTags: string[] = [];
          const bracketRe = /\[([^\]]+)\]/g;
          let bm: RegExpExecArray | null;
          while ((bm = bracketRe.exec(tail)) !== null) {
            const inner = bm[1].trim();
            if (inner.startsWith("crate:")) {
              crateName = inner.slice(6).trim();
            } else {
              for (const t of inner.split(",")) {
                const s = t.trim();
                if (s) extractedTags.push(s);
              }
            }
          }
          if (extractedTags.length > 0) tags = extractedTags;
        }
        continue;
      }

      if (trimmed.startsWith("sig:")) {
        activeSection = "";
        const s = parseSig(trimmed.slice("sig:".length).trim());
        if (ln.op === "-") oldSig = s;
        else if (ln.op === "+") newSig = s;
        else {
          oldSig = s;
          newSig = s;
        }
        continue;
      }

      if (trimmed.startsWith("rejects:")) {
        activeSection = "";
        const val = cleanRustSpacing(trimmed.slice("rejects:".length).trim());
        if (ln.op === "-") oldRejects = val;
        else if (ln.op === "+") newRejects = val;
        else {
          oldRejects = val;
          newRejects = val;
        }
        continue;
      }

      if (trimmed.startsWith("scope:")) {
        activeSection = "";
        const val = cleanRustSpacing(trimmed.slice("scope:".length).trim());
        if (ln.op === "-") oldScope = val;
        else if (ln.op === "+") newScope = val;
        else {
          oldScope = val;
          newScope = val;
        }
        continue;
      }

      if (trimmed.startsWith("consts:")) {
        activeSection = "";
        if (ln.op !== "-") {
          for (const c of trimmed.slice("consts:".length).split(",")) {
            const s = c.trim();
            if (s && !consts.includes(s)) consts.push(s);
          }
        }
        continue;
      }

      if (trimmed === "stages:") {
        activeSection = "stages";
        currentStage = null;
        continue;
      }

      if (trimmed === "run:") {
        activeSection = "run";
        currentStage = null;
        continue;
      }
    }

    if (activeSection === "stages") {
      const stageMatch = trimmed.match(/^stage\s+\[([^\]]+)\](?:\s+authz:\s*(.+))?$/);
      if (stageMatch) {
        const stKind = stageMatch[1].trim();
        const authz = stageMatch[2] ? parseAuthz(stageMatch[2].trim()) : undefined;
        // Pair `- stage [tx]` immediately followed by `+ stage [tx]`
        const prev = stages[stages.length - 1];
        if (
          ln.op === "+" &&
          prev &&
          prev.status === "removed" &&
          prev.kind === stKind
        ) {
          prev.status = "modified";
          if (authz) prev.authz = authz;
          currentStage = prev;
        } else {
          currentStage = {
            index: stages.length + 1,
            kind: stKind,
            authz,
            targets: [],
            status: ln.op === "+" ? "added" : ln.op === "-" ? "removed" : "unchanged",
          };
          stages.push(currentStage);
        }
        continue;
      }

      const arrowMatch = trimmed.match(/^->\s+\[([^\]]+)\]\s*(.+)$/);
      if (arrowMatch) {
        if (!currentStage) {
          currentStage = {
            index: stages.length + 1,
            kind: "tx",
            targets: [],
            status: "unchanged",
          };
          stages.push(currentStage);
        }
        currentStage.targets.push(parseTargetLine(arrowMatch[1], arrowMatch[2], ln.op));
        if (ln.op !== " " && currentStage.status === "unchanged") {
          currentStage.status = "modified";
        }
        continue;
      }
    }

    if (activeSection === "run") {
      const level = Math.max(0, Math.floor((indent - 2) / 2));
      let stepKind: ParsedEffectRunStep["kind"] = "other";
      let bodyText = trimmed;

      if (trimmed.startsWith("computes ")) {
        stepKind = "compute";
        bodyText = cleanRustSpacing(trimmed.slice("computes ".length).trim());
      } else if (trimmed.startsWith("call ")) {
        stepKind = "call";
        bodyText = cleanRustSpacing(trimmed.slice("call ".length).trim());
      } else if (trimmed.startsWith("return ")) {
        stepKind = "return";
        bodyText = cleanRustSpacing(trimmed.slice("return ".length).trim());
      } else if (trimmed === "return") {
        stepKind = "return";
        bodyText = "()";
      } else if (trimmed.startsWith("reject ")) {
        stepKind = "reject";
        bodyText = cleanRustSpacing(trimmed.slice("reject ".length).trim());
      } else if (trimmed.startsWith("fault ")) {
        stepKind = "fault";
        bodyText = cleanRustSpacing(trimmed.slice("fault ".length).trim());
      } else if (
        trimmed.startsWith("if ") ||
        trimmed.startsWith("else") ||
        trimmed.startsWith("match ") ||
        trimmed.startsWith("for ") ||
        trimmed.includes("=>")
      ) {
        stepKind = "branch";
        bodyText = cleanRustSpacing(trimmed);
      } else {
        bodyText = cleanRustSpacing(trimmed);
      }

      runSteps.push({
        indent: level,
        op: ln.op,
        kind: stepKind,
        text: bodyText,
      });
    }
  }

  const finalSig = newSig ?? oldSig;
  const sigChanged =
    oldSig && newSig && (oldSig.input !== newSig.input || oldSig.output !== newSig.output);

  return {
    mode,
    relPath,
    kind,
    name,
    actorName,
    tags,
    crateName,
    inputType: finalSig?.input,
    oldInputType: sigChanged && oldSig!.input !== newSig!.input ? oldSig!.input : undefined,
    outputType: finalSig?.output,
    oldOutputType: sigChanged && oldSig!.output !== newSig!.output ? oldSig!.output : undefined,
    rejects: newRejects ?? oldRejects,
    oldRejects: newRejects && oldRejects && newRejects !== oldRejects ? oldRejects : undefined,
    scope: newScope ?? oldScope,
    oldScope: newScope && oldScope && newScope !== oldScope ? oldScope : undefined,
    consts,
    stages,
    runSteps,
  };
}
