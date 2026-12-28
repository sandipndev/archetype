import type { AtlasSourceMap, SpecFileDiff } from "./api";

export type SymbolKind =
  | "entity"
  | "value"
  | "rejection"
  | "service"
  | "effect"
  | "create"
  | "graphql"
  | "ledger"
  | "table"
  | "event";

export interface SymbolDef {
  name: string;
  crateName?: string;
  kind: SymbolKind;
  relPath: string;
  line: number;
  priority: number;
}

export interface SymbolIndex {
  byName: Map<string, SymbolDef[]>;
  byQualified: Map<string, SymbolDef>;
  entityByName: Map<string, SymbolDef[]>;
}

const PRIMITIVE_TYPES = new Set([
  "Option",
  "Result",
  "Vec",
  "Arc",
  "Box",
  "Rc",
  "HashMap",
  "HashSet",
  "BTreeMap",
  "BTreeSet",
  "NonZero",
  "DateTime",
  "NaiveDate",
  "NaiveDateTime",
  "Utc",
  "String",
  "Idempotent",
  "Some",
  "None",
  "Ok",
  "Err",
  "Self",
  "UUID",
  "TEXT",
  "INT",
  "BIGINT",
  "BOOL",
  "TIMESTAMPTZ",
  "DATE",
  "JSONB",
  "NUMERIC",
  "PRIMARY",
  "KEY",
  "NOT",
  "NULL",
  "REFERENCES",
  "DESC",
  "ASC",
  "TRUE",
  "FALSE",
]);

function parseSpecLoc(spec: string): { relPath: string; line: number } | null {
  const idx = spec.lastIndexOf(":");
  if (idx <= 0) return null;
  const relPath = spec.slice(0, idx);
  const line = Number(spec.slice(idx + 1));
  if (!relPath || Number.isNaN(line) || line < 1) return null;
  return { relPath, line };
}

export function inferCrateFromRelPath(relPath: string): string | undefined {
  const parts = relPath.split("/");
  if (parts.length >= 3) {
    // e.g. entities/core-credit/CreditFacility.spec -> core-credit
    return parts[1];
  }
  if (parts.length === 2) {
    // e.g. db/core-credit.spec or accounting/core-credit.spec -> core-credit
    return parts[1].replace(/\.spec$/, "");
  }
  return undefined;
}

function normalizeCrate(raw: string): string {
  return raw.replace(/_/g, "-").toLowerCase();
}

export function buildSymbolIndex(sm: AtlasSourceMap): SymbolIndex {
  const byName = new Map<string, SymbolDef[]>();
  const byQualified = new Map<string, SymbolDef>();
  const entityByName = new Map<string, SymbolDef[]>();

  const add = (def: SymbolDef) => {
    if (!def.name || PRIMITIVE_TYPES.has(def.name)) return;
    const list = byName.get(def.name);
    if (list) {
      if (!list.some((d) => d.relPath === def.relPath && d.line === def.line && d.kind === def.kind)) {
        list.push(def);
      }
    } else {
      byName.set(def.name, [def]);
    }
    if (def.crateName) {
      const qk = `${normalizeCrate(def.crateName)}::${def.name}`;
      const existing = byQualified.get(qk);
      if (!existing || def.priority < existing.priority) {
        byQualified.set(qk, def);
      }
    }
    if (def.kind === "entity") {
      const el = entityByName.get(def.name);
      if (el) el.push(def);
      else entityByName.set(def.name, [def]);
    }
  };

  for (const [key, entry] of Object.entries(sm.nodes ?? {})) {
    if (!entry?.spec) continue;
    const loc = parseSpecLoc(entry.spec);
    if (!loc) continue;

    const colonIdx = key.indexOf(":");
    if (colonIdx <= 0) continue;
    const prefix = key.slice(0, colonIdx);
    const rest = key.slice(colonIdx + 1);

    let kind: SymbolKind | null = null;
    let priority = 50;
    let crateName: string | undefined;
    let name = "";

    if (prefix === "entity") {
      kind = "entity";
      priority = 1;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "value") {
      kind = "value";
      priority = 2;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "rejection") {
      kind = "rejection";
      priority = 3;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "service") {
      kind = "service";
      priority = 4;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "effect") {
      kind = "effect";
      priority = 5;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "create") {
      kind = "create";
      priority = 6;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "ledger_acc" || prefix === "ledger_tpl") {
      kind = "ledger";
      priority = 7;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "gql_schema") {
      kind = "graphql";
      priority = 8;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "table") {
      kind = "table";
      priority = 9;
      name = rest.replace(/^:+/, "");
      crateName = inferCrateFromRelPath(loc.relPath);
    } else if (prefix === "entrypoint") {
      kind = "graphql";
      priority = 10;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    } else if (prefix === "job" || prefix === "sweep" || prefix === "subscription") {
      kind = "effect";
      priority = 11;
      const parts = rest.split("::");
      crateName = parts[0];
      name = parts[parts.length - 1];
    }

    if (kind && name) {
      add({ name, crateName, kind, relPath: loc.relPath, line: loc.line, priority });
    }
  }

  for (const list of byName.values()) {
    list.sort((a, b) => a.priority - b.priority);
  }

  return { byName, byQualified, entityByName };
}

function pickBestCandidate(
  candidates: SymbolDef[] | undefined,
  contextCrate?: string,
  preferPillar?: string,
): SymbolDef | null {
  if (!candidates || candidates.length === 0) return null;
  if (candidates.length === 1) return candidates[0];

  const normCtx = contextCrate ? normalizeCrate(contextCrate) : undefined;
  let best = candidates[0];
  let bestScore = Infinity;

  for (const c of candidates) {
    let score = c.priority * 10;
    if (normCtx && c.crateName && normalizeCrate(c.crateName) === normCtx) {
      score -= 100;
    }
    if (preferPillar === "graphql" && c.kind === "graphql") {
      score -= 35;
    }
    if (score < bestScore) {
      bestScore = score;
      best = c;
    }
  }
  return best;
}

export function resolveSymbolInAtlas(
  index: SymbolIndex | null,
  rawToken: string,
  contextRelPath?: string,
): SymbolDef | null {
  if (!index || !rawToken) return null;
  const cleaned = rawToken.trim();
  if (!cleaned) return null;

  const contextCrate = contextRelPath ? inferCrateFromRelPath(contextRelPath) : undefined;
  const preferPillar = contextRelPath?.split("/")[0];

  // Handle qualified paths:
  // 1) `core_payments::PaymentEndpointId` (crate::Type)
  // 2) `AltCreditFacilityProposalStatus::Accepted` (Type::Variant)
  if (cleaned.includes("::")) {
    const parts = cleaned.split("::").filter(Boolean);
    if (parts.length >= 2) {
      const first = parts[0];
      const second = parts[1];
      // Lowercase first segment = crate/module qualifier (e.g. core_payments::PaymentEndpointId)
      if (/^[a-z]/.test(first)) {
        const targetCrate = normalizeCrate(first);
        const typeName = parts[parts.length - 1];
        const exact = index.byQualified.get(`${targetCrate}::${typeName}`);
        if (exact) return exact;
        // Fallback: FooId -> entity Foo in that crate
        if (typeName.endsWith("Id") && typeName.length > 2) {
          const base = typeName.slice(0, -2);
          const entExact = index.byQualified.get(`${targetCrate}::${base}`);
          if (entExact) return entExact;
        }
        return resolveSymbolInAtlas(index, typeName, `entities/${targetCrate}/_`);
      }
      // PascalCase first segment = Enum::Variant or EntityEvent::Variant
      const firstHit = resolveSymbolInAtlas(index, first, contextRelPath);
      if (firstHit) return firstHit;
      return resolveSymbolInAtlas(index, second, contextRelPath);
    }
  }

  if (PRIMITIVE_TYPES.has(cleaned)) return null;

  // 1. Direct match (entity, value, rejection, service, effect, create, ledger, gql_schema, table)
  const direct = pickBestCandidate(index.byName.get(cleaned), contextCrate, preferPillar);
  if (direct) return direct;

  // 2. Smart Entity ID fallback: `CreditFacilityProductId` -> entity `CreditFacilityProduct`
  if (cleaned.endsWith("Id") && cleaned.length > 3) {
    const base = cleaned.slice(0, -2);
    const ent = pickBestCandidate(index.entityByName.get(base), contextCrate, preferPillar);
    if (ent) return ent;
    const val = pickBestCandidate(index.byName.get(base), contextCrate, preferPillar);
    if (val) return val;
  }

  // 3. Smart Entity Event enum fallback: `CreditFacilityEvent` -> entity `CreditFacility`
  if (cleaned.endsWith("Event") && cleaned.length > 6) {
    const base = cleaned.slice(0, -5);
    const ent = pickBestCandidate(index.entityByName.get(base), contextCrate, preferPillar);
    if (ent) return ent;
  }

  // 4. Smart `New<Entity>` builder fallback: `NewCreditFacilityBuilder` -> `NewCreditFacility` or `CreditFacility`
  if (cleaned.startsWith("New") && cleaned.endsWith("Builder") && cleaned.length > 10) {
    const ctor = cleaned.slice(0, -7);
    const ctorHit = pickBestCandidate(index.byName.get(ctor), contextCrate, preferPillar);
    if (ctorHit) return ctorHit;
  }

  return null;
}

export interface DiffSymbolMatch {
  relPath: string;
  line: number;
  kind: SymbolKind;
}

/**
 * Check if a symbol has a touched definition inside the current PR review's spec_diffs.
 * Returns the 1-based line number inside `diff_body` if found.
 */
export function findSymbolInReviewDiffs(
  diffs: SpecFileDiff[],
  symbolName: string,
  preferredRelPath?: string,
): DiffSymbolMatch | null {
  if (!symbolName || PRIMITIVE_TYPES.has(symbolName)) return null;

  const esc = symbolName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const declRe = new RegExp(
    `^[+\\- ]\\s*(?:entity|value|rejection|service|sync|async|sweep|job|create|type|enum|input|table)\\s+${esc}\\b`,
  );
  const wordRe = new RegExp(`\\b${esc}\\b`);

  // Order preferredRelPath first (if we already know from Atlas where this symbol lives)
  const ordered = preferredRelPath
    ? [
        ...diffs.filter((d) => d.rel_path === preferredRelPath),
        ...diffs.filter((d) => d.rel_path !== preferredRelPath),
      ]
    : diffs;

  // Pass 1: exact declaration header in diff
  for (const d of ordered) {
    const lines = d.diff_body.split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (declRe.test(lines[i])) {
        const kind: SymbolKind = d.rel_path.endsWith("_values.spec")
          ? "value"
          : d.pillar === "entities"
            ? "entity"
            : d.pillar === "services"
              ? "service"
              : d.pillar === "graphql"
                ? "graphql"
                : "value";
        return { relPath: d.rel_path, line: i + 1, kind };
      }
    }
  }

  // Pass 2: if preferredRelPath is modified in this PR and mentions symbolName in a changed (+/-) line
  if (preferredRelPath) {
    const d = diffs.find((x) => x.rel_path === preferredRelPath);
    if (d) {
      const lines = d.diff_body.split("\n");
      for (let i = 0; i < lines.length; i++) {
        if ((lines[i].startsWith("+") || lines[i].startsWith("-")) && wordRe.test(lines[i])) {
          return { relPath: d.rel_path, line: i + 1, kind: "value" };
        }
      }
      // Or any context mention inside preferredRelPath's hunk
      for (let i = 0; i < lines.length; i++) {
        if (wordRe.test(lines[i])) {
          return { relPath: d.rel_path, line: i + 1, kind: "value" };
        }
      }
    }
  }

  return null;
}
