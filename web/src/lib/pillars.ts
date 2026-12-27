export type PillarKey =
  | "entities"
  | "services"
  | "effects"
  | "jobs"
  | "events"
  | "db"
  | "accounting"
  | "graphql"
  | "crates";

export interface PillarMeta {
  key: PillarKey;
  label: string;
  shortLabel: string;
  color: string;
  bgTint: string;
  description: string;
}

export const PILLAR_ORDER: PillarKey[] = [
  "entities",
  "services",
  "effects",
  "jobs",
  "events",
  "db",
  "accounting",
  "graphql",
  "crates",
];

export const PILLAR_META: Record<PillarKey, PillarMeta> = {
  entities: {
    key: "entities",
    label: "Entities & Values",
    shortLabel: "ENT",
    color: "#4ec9b0",
    bgTint: "rgba(78, 201, 176, 0.14)",
    description: "Event-sourced aggregates, value types, transitions, commands, and queries",
  },
  services: {
    key: "services",
    label: "Services",
    shortLabel: "SVC",
    color: "#569cd6",
    bgTint: "rgba(86, 156, 214, 0.14)",
    description: "Domain orchestrators, write ops, and read queries",
  },
  effects: {
    key: "effects",
    label: "Effects",
    shortLabel: "EFX",
    color: "#c586c0",
    bgTint: "rgba(197, 134, 192, 0.14)",
    description: "Sync/async command effects, I/O permits, authz stages, and rejections",
  },
  jobs: {
    key: "jobs",
    label: "Jobs & Sweeps",
    shortLabel: "JOB",
    color: "#dcdcaa",
    bgTint: "rgba(220, 220, 170, 0.14)",
    description: "Background sweeps, scheduled triggers, outbox consumers, and EOD plans",
  },
  events: {
    key: "events",
    label: "Public Events",
    shortLabel: "EVT",
    color: "#ce9178",
    bgTint: "rgba(206, 145, 120, 0.14)",
    description: "Published domain events and downstream subscriptions",
  },
  db: {
    key: "db",
    label: "Database",
    shortLabel: "DB",
    color: "#9cdcfe",
    bgTint: "rgba(156, 220, 254, 0.14)",
    description: "SQL tables, indexes, constraints, and EsRepo queries",
  },
  accounting: {
    key: "accounting",
    label: "Accounting",
    shortLabel: "ACC",
    color: "#b5cea8",
    bgTint: "rgba(181, 206, 168, 0.14)",
    description: "Cala ledger accounts, templates, and posting rules",
  },
  graphql: {
    key: "graphql",
    label: "GraphQL & HTTP",
    shortLabel: "GQL",
    color: "#f48771",
    bgTint: "rgba(244, 135, 113, 0.14)",
    description: "Public GraphQL types, queries, mutations, and HTTP endpoints",
  },
  crates: {
    key: "crates",
    label: "Crates",
    shortLabel: "CRT",
    color: "#d7ba7d",
    bgTint: "rgba(215, 186, 125, 0.14)",
    description: "Workspace crate layers and dependency graph",
  },
};

export function inferPillarFromPath(relPath: string): PillarKey {
  if (relPath === "crates.spec") return "crates";
  const first = relPath.split("/")[0] as PillarKey;
  if (first in PILLAR_META) return first;
  return "entities";
}

export function getFileBaseName(relPath: string): string {
  const parts = relPath.split("/");
  return parts[parts.length - 1] || relPath;
}

export function getSpecCrateAndName(relPath: string): {
  pillar: PillarKey;
  crateName?: string;
  symbolName: string;
} {
  const pillar = inferPillarFromPath(relPath);
  const parts = relPath.split("/");
  const file = parts[parts.length - 1] ?? relPath;
  const symbolName = file.replace(/\.spec$/, "");
  if (parts.length >= 3) {
    return { pillar, crateName: parts[1], symbolName };
  }
  if (parts.length === 2 && (pillar === "db" || pillar === "accounting")) {
    return { pillar, crateName: symbolName, symbolName };
  }
  return { pillar, symbolName };
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}
