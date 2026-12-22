import type {
  ChangeKind,
  DiffItem,
  DomainDiff,
  SourceLoc,
  UiPayload,
  Visibility,
} from "./types";

export type DiffState = ChangeKind | "blast";

export function formatVis(v: Visibility): string {
  switch (v) {
    case "pub":
      return "pub";
    case "pub_crate":
      return "pub(crate)";
    case "pub_super":
      return "pub(super)";
    case "private":
      return "priv";
  }
}

export function formatGitRef(raw: string): string {
  const s = raw.trim();
  const shaWithShort = s.match(/^([0-9a-f]{40})\s+\(([0-9a-f]{7,12})\)$/i);
  if (shaWithShort) return shaWithShort[2];
  if (/^[0-9a-f]{40}$/i.test(s)) return s.slice(0, 10);
  if (s.length > 34) return `${s.slice(0, 31)}…`;
  return s;
}

export function tidyRustExpr(expr: string): string {
  return expr
    .replace(/\|\s+([a-zA-Z_][a-zA-Z0-9_,\s\(\)]*?)\s+\|/g, "|$1|")
    .replace(/!\s+([a-zA-Z_(])/g, "!$1")
    .replace(/\s+\?/g, "?")
    .replace(/\s+,\s*/g, ", ");
}

export interface ParsedDiffRow {
  kindBadge: string;
  visibility?: string | null;
  subject: string;
  symbol: string;
  entityTarget?: string | null;
  returnType?: string | null;
  transition?: { from: string; to: string } | null;
  extraMeta?: string | null;
}

export function parseDiffItem(item: DiffItem, knownEntities?: Set<string>): ParsedDiffRow {
  const s = item.summary.trim();

  // visibility cmd Foo::bar: pub(crate) -> priv
  const visMatch = s.match(/^visibility\s+(\w+)\s+([^:]+(?:::\S+)?):\s+(\S+)\s+->\s+(\S+)$/);
  if (visMatch) {
    const [, kind, target, from, to] = visMatch;
    const [subject, method] = target.includes("::") ? target.split("::") : [target, target];
    return {
      kindBadge: `vis:${kind}`,
      subject,
      symbol: target.includes("::") ? `${subject}::${method}` : target,
      entityTarget: knownEntities?.has(subject) ? subject : null,
      transition: { from, to },
    };
  }

  // cmd|query|factory|guard [vis] Entity::method [-> ReturnType]
  const methodMatch = s.match(
    /^(cmd|query|factory|guard)\s+(?:(pub\(crate\)|pub\(super\)|pub|priv)\s+)?([A-Za-z0-9_]+)::([A-Za-z0-9_]+)(?:\s+->\s+(.+))?$/,
  );
  if (methodMatch) {
    const [, kind, vis, entity, method, ret] = methodMatch;
    return {
      kindBadge: kind,
      visibility: vis ?? null,
      subject: entity,
      symbol: method,
      entityTarget: entity,
      returnType: ret ?? null,
    };
  }

  // service [vis] Service::method
  const svcMatch = s.match(
    /^service\s+(?:(pub\(crate\)|pub\(super\)|pub|priv)\s+)?([A-Za-z0-9_]+)::([A-Za-z0-9_]+)$/,
  );
  if (svcMatch) {
    const [, vis, svc, method] = svcMatch;
    return {
      kindBadge: "service",
      visibility: vis ?? null,
      subject: svc,
      symbol: `${svc}::${method}`,
    };
  }

  // event_enum FooEvent [(N variants)]
  const evMatch = s.match(/^event_enum\s+([A-Za-z0-9_]+)(?:\s+\((.+)\))?$/);
  if (evMatch) {
    const [, evName, extra] = evMatch;
    const baseEntity = evName.endsWith("Event") ? evName.slice(0, -"Event".length) : evName;
    const matchedEntity = knownEntities?.has(baseEntity) ? baseEntity : null;
    return {
      kindBadge: "events",
      subject: matchedEntity ?? evName,
      symbol: evName,
      entityTarget: matchedEntity,
      extraMeta: extra ?? null,
    };
  }

  // entity Foo ...
  const entMatch = s.match(/^entity\s+([A-Za-z0-9_]+)(?:\s+(.+))?$/);
  if (entMatch) {
    const [, ent, extra] = entMatch;
    return {
      kindBadge: "entity",
      subject: ent,
      symbol: ent,
      entityTarget: ent,
      extraMeta: extra ?? null,
    };
  }

  // effect "name" (Struct) [caps]
  const effMatch = s.match(/^effect\s+"([^"]+)"\s+\(([^)]+)\)(?:\s+\[([^\]]+)\])?$/);
  if (effMatch) {
    const [, effName, structName, caps] = effMatch;
    return {
      kindBadge: "effect",
      subject: "Effects & Workers",
      symbol: effName,
      extraMeta: caps ? `${structName} · ${caps}` : structName,
    };
  }

  // trigger "sub" (Struct) -> target
  const trigMatch = s.match(/^trigger\s+"([^"]+)"\s+\(([^)]+)\)(?:\s+->\s+(.+))?$/);
  if (trigMatch) {
    const [, sub, structName, target] = trigMatch;
    return {
      kindBadge: "trigger",
      subject: "OBIX Triggers",
      symbol: sub,
      returnType: target ? target.replace(/^Some\("(.+)"\)$/, "$1") : null,
      extraMeta: structName,
    };
  }

  // template CODE ...
  const tplMatch = s.match(/^template\s+([A-Za-z0-9_]+)(?:\s+\((.+)\))?$/);
  if (tplMatch) {
    const [, code, extra] = tplMatch;
    return {
      kindBadge: "template",
      subject: "Ledger Templates",
      symbol: code,
      extraMeta: extra ?? null,
    };
  }

  // purpose Name ...
  const purpMatch = s.match(/^purpose\s+([A-Za-z0-9_]+)(?::\s*(.+))?$/);
  if (purpMatch) {
    const [, name, extra] = purpMatch;
    return {
      kindBadge: "purpose",
      subject: "Ledger Purposes",
      symbol: name,
      extraMeta: extra ?? null,
    };
  }

  // rejection Name
  const rejMatch = s.match(/^rejection\s+([A-Za-z0-9_]+)$/);
  if (rejMatch) {
    return {
      kindBadge: "rejection",
      subject: "Rejections",
      symbol: rejMatch[1],
    };
  }

  // route kind name -> [targets]
  const routeMatch = s.match(/^route\s+(\w+)\s+([^\s]+)(?:\s+->\s+(.+))?$/);
  if (routeMatch) {
    const [, opKind, opName, targets] = routeMatch;
    return {
      kindBadge: opKind,
      subject: "Ingress Routes",
      symbol: opName,
      returnType: targets ?? null,
    };
  }

  const firstSpace = s.indexOf(" ");
  const kind = firstSpace > 0 ? s.slice(0, firstSpace) : "change";
  const rest = firstSpace > 0 ? s.slice(firstSpace + 1) : s;
  return {
    kindBadge: kind,
    subject: item.crate_name,
    symbol: rest,
  };
}

export interface ParsedDetail {
  sign: "add" | "remove" | "change" | "neutral";
  tag?: string;
  highlight?: string;
  body: string;
  transition?: { before: string; after: string };
}

export function parseDetailLine(raw: string): ParsedDetail {
  let sign: "add" | "remove" | "change" | "neutral" = "neutral";
  let text = raw.trim();
  if (text.startsWith("+ ")) {
    sign = "add";
    text = text.slice(2).trim();
  } else if (text.startsWith("- ")) {
    sign = "remove";
    text = text.slice(2).trim();
  } else if (text.startsWith("~ ")) {
    sign = "change";
    text = text.slice(2).trim();
  }

  // reject Error when Condition
  const rej = text.match(/^reject\s+(\S+)\s+when\s+(.+)$/);
  if (rej) {
    return {
      sign,
      tag: "reject",
      highlight: rej[1],
      body: `when ${tidyRustExpr(rej[2])}`,
    };
  }

  // idempotent_if: expr
  const idem = text.match(/^idempotent_if:\s+(.+)$/);
  if (idem) {
    return {
      sign,
      tag: "idempotent_if",
      body: tidyRustExpr(idem[1]),
    };
  }

  // variant Foo
  const variant = text.match(/^variant\s+(.+)$/);
  if (variant) {
    return {
      sign,
      tag: "variant",
      highlight: variant[1],
      body: "",
    };
  }

  // emit Foo / on Foo / calls Foo / spawn Foo / host Foo / leg ... / field ... / code ...
  const tagged = text.match(
    /^(emit|on|calls|inline|spawn|host|leg|field|hydrate|code|delegate|compose|scope|ledger_post)\s+(.+)$/,
  );
  if (tagged) {
    return {
      sign,
      tag: tagged[1],
      body: tidyRustExpr(tagged[2]),
    };
  }

  // key: [before] -> [after] (bracketed list transition, where inner items may contain ->)
  const bracketTrans = text.match(/^([a-zA-Z0-9_]+):\s+\[(.+)\]\s+->\s+\[(.+)\]$/);
  if (bracketTrans) {
    return {
      sign: sign === "neutral" ? "change" : sign,
      tag: bracketTrans[1],
      body: "",
      transition: {
        before: tidyRustExpr(bracketTrans[2]),
        after: tidyRustExpr(bracketTrans[3]),
      },
    };
  }

  // key: before -> after
  const trans = text.match(/^([a-zA-Z0-9_]+):\s+(.+?)\s+->\s+(.+)$/);
  if (trans) {
    return {
      sign: sign === "neutral" ? "change" : sign,
      tag: trans[1],
      body: "",
      transition: { before: tidyRustExpr(trans[2]), after: tidyRustExpr(trans[3]) },
    };
  }

  return { sign, body: tidyRustExpr(text) };
}

export function buildDiffIndex(diff?: DomainDiff | null): {
  nodeStates: Map<string, DiffState>;
  crateChanged: Set<string>;
  itemsByNode: Map<string, DiffItem[]>;
} {
  const nodeStates = new Map<string, DiffState>();
  const crateChanged = new Set<string>();
  const itemsByNode = new Map<string, DiffItem[]>();

  if (!diff) {
    return { nodeStates, crateChanged, itemsByNode };
  }

  const all = [
    ...diff.invariants,
    ...diff.ledger,
    ...diff.events_and_effects,
    ...diff.boundaries_and_authz,
    ...diff.plans,
    ...diff.escape_hatches,
  ];

  for (const item of all) {
    crateChanged.add(item.crate_name);
    if (!nodeStates.has(item.node_id)) {
      nodeStates.set(item.node_id, item.kind);
    }
    const list = itemsByNode.get(item.node_id) ?? [];
    list.push(item);
    itemsByNode.set(item.node_id, list);
  }

  for (const b of diff.blast_radius) {
    if (!nodeStates.has(b.impacted_node)) {
      nodeStates.set(b.impacted_node, "blast");
    }
  }

  return { nodeStates, crateChanged, itemsByNode };
}

export interface RiskSummary {
  removedGuards: DiffItem[];
  visibilityWidenings: DiffItem[];
  capabilityUpgrades: DiffItem[];
  newEscapeHatches: DiffItem[];
  blastRadiusCount: number;
}

export function analyzeRisks(diff?: DomainDiff | null): RiskSummary {
  const res: RiskSummary = {
    removedGuards: [],
    visibilityWidenings: [],
    capabilityUpgrades: [],
    newEscapeHatches: [],
    blastRadiusCount: diff?.blast_radius.length ?? 0,
  };
  if (!diff) return res;

  for (const item of diff.invariants) {
    if (
      (item.kind === "removed" &&
        (item.summary.startsWith("guard ") || item.summary.startsWith("rejection "))) ||
      item.details.some((d) => d.startsWith("- reject "))
    ) {
      res.removedGuards.push(item);
    }
  }

  for (const item of diff.boundaries_and_authz) {
    if (item.summary.includes("visibility ") && item.summary.endsWith("-> pub")) {
      res.visibilityWidenings.push(item);
    } else if (item.details.some((d) => d.includes("vis:") && d.endsWith("-> pub"))) {
      res.visibilityWidenings.push(item);
    }
  }

  for (const item of diff.events_and_effects) {
    if (
      item.details.some(
        (d) =>
          (d.includes("DbOnly") && d.includes("WithIo")) ||
          d.includes("io_permit: false -> true"),
      )
    ) {
      res.capabilityUpgrades.push(item);
    }
  }

  for (const item of diff.escape_hatches) {
    if (item.kind === "added") {
      res.newEscapeHatches.push(item);
    }
  }

  return res;
}

export function diffBadgeClass(state?: DiffState | null): string {
  switch (state) {
    case "added":
      return "bg-[var(--success-soft)] text-[var(--success)] border-[var(--success)]/30";
    case "removed":
      return "bg-[var(--destructive-soft)] text-[var(--destructive)] border-[var(--destructive)]/30";
    case "modified":
      return "bg-[var(--info-soft)] text-[var(--info)] border-[var(--info)]/30";
    case "blast":
      return "bg-[var(--warning-soft)] text-[var(--warning)] border-[var(--warning)]/40 border-dashed";
    default:
      return "bg-[var(--muted)] text-[var(--muted-foreground)] border-[var(--border)]";
  }
}

export function diffAccentBarClass(state?: DiffState | null): string {
  switch (state) {
    case "added":
      return "border-l-[3px] border-l-[var(--success)]";
    case "removed":
      return "border-l-[3px] border-l-[var(--destructive)]";
    case "modified":
      return "border-l-[3px] border-l-[var(--info)]";
    case "blast":
      return "border-l-[3px] border-l-[var(--warning)]";
    default:
      return "border-l-[3px] border-l-transparent";
  }
}

export function diffPrefix(state?: DiffState | null): string {
  switch (state) {
    case "added":
      return "+";
    case "removed":
      return "-";
    case "modified":
      return "~";
    case "blast":
      return "!";
    default:
      return "";
  }
}

export function lookupLocs(
  payload: UiPayload,
  nodeId: string,
): { baseLoc: SourceLoc | null; headLoc: SourceLoc | null } {
  const diffEntry = payload.diff_sourcemap?.entries[nodeId];
  if (diffEntry) {
    return {
      baseLoc: diffEntry.base ?? null,
      headLoc: diffEntry.head ?? null,
    };
  }
  const smEntry = payload.sourcemap.entries[nodeId];
  if (smEntry) {
    return {
      baseLoc: null,
      headLoc: {
        file: smEntry.file,
        start_line: smEntry.start_line,
        end_line: smEntry.end_line,
      },
    };
  }
  return { baseLoc: null, headLoc: null };
}

export function buildGithubUrl(
  payload: UiPayload,
  loc: SourceLoc,
  refOverride?: string | null,
): string | null {
  if (!payload.github_url) return null;
  const rawRef = refOverride || payload.head_sha || "main";
  const gitRef = rawRef.split(/\s+/)[0] || "main";
  return `${payload.github_url.replace(/\/$/, "")}/blob/${gitRef}/${loc.file}#L${loc.start_line}-L${loc.end_line}`;
}

export function buildVscodeUrl(payload: UiPayload, loc: SourceLoc): string | null {
  if (!payload.repo_root) return null;
  const root = payload.repo_root.replace(/\/$/, "");
  return `vscode://file/${root}/${loc.file}:${loc.start_line}`;
}
