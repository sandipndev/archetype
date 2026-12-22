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
      (item.kind === "removed" && (item.summary.startsWith("guard ") || item.summary.startsWith("rejection "))) ||
      item.details.some((d) => d.startsWith("- reject "))
    ) {
      res.removedGuards.push(item);
    }
  }

  for (const item of diff.boundaries_and_authz) {
    if (
      item.summary.includes("visibility ") &&
      item.summary.endsWith("-> pub")
    ) {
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
  const gitRef = refOverride || payload.head_sha || "main";
  return `${payload.github_url.replace(/\/$/, "")}/blob/${gitRef}/${loc.file}#L${loc.start_line}-L${loc.end_line}`;
}

export function buildVscodeUrl(payload: UiPayload, loc: SourceLoc): string | null {
  if (!payload.repo_root) return null;
  const root = payload.repo_root.replace(/\/$/, "");
  return `vscode://file/${root}/${loc.file}:${loc.start_line}`;
}
