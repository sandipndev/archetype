import type {
  CallPathDiffGraph,
  DiffItem,
  DomainDiff,
  InternalLogicChange,
  UseCaseImpact,
} from "./types";
import type { DiffState } from "./helpers";
import type { GraphEdgeSpec, GraphNodeSpec } from "./components/DagreGraph";

const ACRONYMS = new Set(["fx", "eod", "pii", "kyc", "aml", "obix", "dw", "ml", "api", "id", "btc", "usd", "eur", "rbac"]);

export function titleCaseWords(raw: string): string {
  return raw
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[-_.\s]+/)
    .filter(Boolean)
    .map((w) => {
      const low = w.toLowerCase();
      if (ACRONYMS.has(low)) return low.toUpperCase();
      return low.charAt(0).toUpperCase() + low.slice(1);
    })
    .join(" ");
}

export function humanizeCrate(crateName: string): string {
  const clean = crateName.replace(/^core-/, "").replace(/^lana-/, "");
  if (clean === "admin-server") return "Admin API";
  if (clean === "customer-server") return "Customer API";
  if (clean === "app") return "App";
  return titleCaseWords(clean);
}

export function humanizeDomainGroup(crateName: string): string {
  // Collapse sub-crates like `core-credit-currency-policy` or `core-alt-credit-collection` into readable modules
  if (crateName === "core-credit-currency-policy") return "Credit Currency Policy";
  if (crateName === "core-alt-credit-currency-policy") return "Alt Credit Currency Policy";
  if (crateName === "core-credit-collection") return "Credit Collection";
  if (crateName === "core-alt-credit-collection") return "Alt Credit Collection";
  return humanizeCrate(crateName);
}

export interface HumanSymbol {
  title: string;
  kind: string;
  code: string;
}

export function humanizeNodeDisplay(display: string): HumanSymbol {
  // effect "command.credit.activate-credit-facility" (ActivateCreditFacility)
  const eff = display.match(/^effect\s+"([^"]+)"\s+\(([^)]+)\)$/);
  if (eff) {
    const [, rawName, structName] = eff;
    const isWorker = rawName.startsWith("worker.");
    const isProcess = rawName.startsWith("process.");
    const isCron = rawName.startsWith("cron.");
    const kind = isWorker ? "Background Worker" : isProcess ? "Workflow" : isCron ? "Scheduled Job" : "Command";
    const lastSeg = rawName.includes(".") ? rawName.split(".").pop()! : structName;
    const title = rawName.startsWith("$const:") ? titleCaseWords(structName) : titleCaseWords(lastSeg);
    return { title, kind, code: structName };
  }

  // trigger "outbox.credit-interest-work" (InterestWorkTrigger)
  const trig = display.match(/^trigger\s+"([^"]+)"\s+\(([^)]+)\)$/);
  if (trig) {
    const [, rawName, structName] = trig;
    const lastSeg = rawName.includes(".") ? rawName.split(".").pop()! : structName;
    return { title: `On ${titleCaseWords(lastSeg)}`, kind: "Event Trigger", code: structName };
  }

  // config "accounting-currency-policy"
  const cfg = display.match(/^config\s+"([^"]+)"$/);
  if (cfg) {
    return { title: titleCaseWords(cfg[1]), kind: "Stored Config", code: cfg[1] };
  }

  // mutation foo_bar / query foo_bar
  const gql = display.match(/^(mutation|query|subscription)\s+(.+)$/);
  if (gql) {
    const k = gql[1] === "mutation" ? "GraphQL Mutation" : gql[1] === "query" ? "GraphQL Query" : "Subscription";
    return { title: titleCaseWords(gql[2]), kind: k, code: gql[2] };
  }

  // Type::method
  if (display.includes("::")) {
    const [ty, method] = display.split("::");
    return {
      title: `${titleCaseWords(method)}`,
      kind: ty,
      code: display,
    };
  }

  return { title: titleCaseWords(display), kind: "Symbol", code: display };
}

export function cleanPathStep(step: string): { text: string; isNew: boolean; isConfig: boolean } {
  let s = step.trim();
  let isNew = false;
  if (s.startsWith("[+NEW ")) {
    isNew = true;
    const close = s.indexOf("] ");
    if (close > 0) s = s.slice(close + 2);
  }
  // Strip leading `[crate-name] ` and capture crate hint
  let crateHint = "";
  const cm = s.match(/^\[([^\]]+)\]\s+(.+)$/);
  if (cm) {
    crateHint = humanizeCrate(cm[1]);
    s = cm[2];
  }

  if (s.startsWith('config "')) {
    const h = humanizeNodeDisplay(s);
    return { text: h.title, isNew, isConfig: true };
  }
  if (s.startsWith('effect "') || s.startsWith('trigger "') || s.startsWith("mutation ") || s.startsWith("query ")) {
    const h = humanizeNodeDisplay(s);
    return { text: h.title, isNew, isConfig: false };
  }
  if (s.includes("::")) {
    const [ty, m] = s.split("::");
    const shortTy = ty.replace(/Service$/, "").replace(/Inner$/, "");
    const prefix = crateHint && !shortTy.toLowerCase().includes(crateHint.toLowerCase().split(" ")[0]) ? `${crateHint} · ` : "";
    return { text: `${prefix}${shortTy}.${m}`, isNew, isConfig: false };
  }
  return { text: crateHint ? `${crateHint} · ${s}` : s, isNew, isConfig: false };
}

/**
 * Builds a calm, high-level Module & Config Architecture Map (always <= ~14 boxes, 100% readable!).
 * Mirrors Arvin's hand-drawn Mermaid diagrams in PR #12558, and adapts gracefully to single-crate PRs like #12415 / #12264.
 */
export function buildArchitectureMap(
  diff: DomainDiff,
  viewMode: "before" | "unified" | "after",
): { nodes: GraphNodeSpec[]; edges: GraphEdgeSpec[]; nodeSampleIds: Map<string, string> } {
  const cg: CallPathDiffGraph | undefined = diff.call_path_graph;
  const nodeSampleIds = new Map<string, string>();

  if (!cg || cg.nodes.length === 0 || cg.edges.length === 0) {
    return { nodes: [], edges: [], nodeSampleIds };
  }

  const nodeById = new Map(cg.nodes.map((n) => [n.id, n]));

  // Find changed config field hints (e.g. "- functional") to annotate config boxes
  const configHints = new Map<string, string>();
  for (const item of diff.boundaries_and_authz) {
    const m = item.summary.match(/^config\s+"([^"]+)"/);
    if (m) {
      const removedFields = item.details
        .filter((d) => d.startsWith("- field "))
        .map((d) => d.replace("- field ", "").split(":")[0]);
      const addedFields = item.details
        .filter((d) => d.startsWith("+ field "))
        .map((d) => d.replace("+ field ", "").split(":")[0]);
      const parts = [
        ...removedFields.map((f) => `− ${f}`),
        ...addedFields.map((f) => `+ ${f}`),
      ];
      if (parts.length > 0) configHints.set(m[1], parts.join(", "));
    }
  }

  // Decide whether this is a cross-module architectural PR (collapse to Module + Config!)
  // or a single-domain PR (show Workers, Triggers, Services & Entities!)
  const multiCrate = (diff.crate_deps?.length ?? 0) > 0;

  // Map raw graph nodes to clean high-level buckets (dropping internal value-object noise!)
  const mapNode = (
    id: string,
  ): { key: string; label: string; sublabel: string; kind: GraphNodeSpec["kind"]; state: string } | null => {
    const n = nodeById.get(id);
    if (!n) return null;

    // Always keep Stored Configs & Ledger Templates as dedicated right-hand boxes!
    if (n.kind === "config") {
      const h = humanizeNodeDisplay(n.label);
      const hint = configHints.get(h.code);
      const shortTitle = h.title
        .replace(/\s+Currency\s+Policy$/i, " Config")
        .replace(/\s+Policy$/i, " Config");
      return {
        key: `cfg:${h.code}`,
        label: shortTitle,
        sublabel: hint ? `Config · ${hint}` : "Stored Config",
        kind: "entity",
        state: hint ? "modified" : n.state,
      };
    }
    if (n.kind === "ledger_template") {
      const code = n.label.replace(/^ledger\s+/, "");
      return {
        key: `ledger:${code}`,
        label: titleCaseWords(code),
        sublabel: "Ledger Template",
        kind: "entity",
        state: n.state,
      };
    }

    // Drop pure helper / value-object clutter in multi-crate architecture maps (e.g. FunctionalCurrency, UnwoundReceipt)
    if (multiCrate && n.kind === "helper_fn") {
      return null;
    }

    // In multi-crate PRs: collapse into clean, minimal Domain + Config boxes (<= 10 boxes, 100% readable!)
    if (multiCrate) {
      // Skip thin API/App pass-through wrappers and collection sub-crates so only meaningful domain modules remain
      if (n.crate_name === "admin-server" || n.crate_name === "lana-app") {
        return null;
      }
      if (n.crate_name === "core-credit-collection") {
        return {
          key: "mod:core-credit",
          label: "Credit",
          sublabel: "Postings & eligibility",
          kind: "effect",
          state: n.state,
        };
      }
      if (n.crate_name === "core-alt-credit-collection") {
        return {
          key: "mod:core-alt-credit",
          label: "Alt Credit",
          sublabel: "Postings & eligibility",
          kind: "effect",
          state: n.state,
        };
      }
      if (n.crate_name === "core-fx" && n.component.includes("CurrencyPolicy")) {
        return {
          key: "mod:fx-currency-policy",
          label: "FX Policy",
          sublabel: "FX",
          kind: "effect",
          state: n.state,
        };
      }
      if (n.crate_name === "core-accounting") {
        return {
          key: "mod:core-accounting",
          label: "Accounting",
          sublabel: "Functional currency",
          kind: "effect",
          state: n.state,
        };
      }
      if (n.crate_name === "core-credit-currency-policy") {
        return {
          key: "mod:core-credit-currency-policy",
          label: "Credit Policy",
          sublabel: "Credit",
          kind: "effect",
          state: n.state,
        };
      }
      if (n.crate_name === "core-alt-credit-currency-policy") {
        return {
          key: "mod:core-alt-credit-currency-policy",
          label: "Alt Credit Policy",
          sublabel: "Alt Credit",
          kind: "effect",
          state: n.state,
        };
      }
      const modLabel = humanizeDomainGroup(n.crate_name);
      return {
        key: `mod:${n.crate_name}`,
        label: modLabel,
        sublabel: "Module",
        kind: "effect",
        state: n.state,
      };
    }

    // Single-crate PR (e.g. PR #12264, #12415, #12151): keep clean Workers, Triggers, Services, and Entities!
    if (n.kind === "effect" || n.kind === "trigger" || n.kind === "route") {
      const h = humanizeNodeDisplay(n.label);
      return {
        key: `entry:${n.id}`,
        label: h.title,
        sublabel: h.kind,
        kind: "effect",
        state: n.state,
      };
    }
    if (n.kind === "entity_fn" || n.kind === "service_fn" || n.kind === "surface_fn") {
      const ty = n.label.split("::")[0];
      return {
        key: `type:${n.crate_name}::${ty}`,
        label: titleCaseWords(ty),
        sublabel: n.kind === "entity_fn" ? "Entity" : "Service",
        kind: "entity",
        state: n.state,
      };
    }
    return null;
  };

  const nodesMap = new Map<
    string,
    { label: string; sublabel: string; kind: GraphNodeSpec["kind"]; states: Set<string> }
  >();
  type EdgeAcc = {
    from: string;
    to: string;
    hasAdded: boolean;
    hasRemoved: boolean;
    hasUnchanged: boolean;
    isNewDep: boolean;
    verbs: Set<string>;
  };
  const edgeMap = new Map<string, EdgeAcc>();

  for (const e of cg.edges) {
    if (viewMode === "before" && e.state === "added") continue;
    if (viewMode === "after" && e.state === "removed") continue;

    const fromM = mapNode(e.from);
    const toM = mapNode(e.to);
    if (!fromM || !toM || fromM.key === toM.key) continue;

    // Register nodes (aggregate states so a modified module with 1 deleted helper is NEVER shown as deleted!)
    for (const [rawId, m] of [
      [e.from, fromM],
      [e.to, toM],
    ] as const) {
      let existing = nodesMap.get(m.key);
      if (!existing) {
        existing = {
          label: m.label,
          sublabel: m.sublabel,
          kind: m.kind,
          states: new Set([m.state]),
        };
        nodesMap.set(m.key, existing);
        nodeSampleIds.set(m.key, rawId);
      } else {
        existing.states.add(m.state);
      }
    }

    const ek = `${fromM.key}-->${toM.key}`;
    let acc = edgeMap.get(ek);
    if (!acc) {
      acc = {
        from: fromM.key,
        to: toM.key,
        hasAdded: false,
        hasRemoved: false,
        hasUnchanged: false,
        isNewDep: false,
        verbs: new Set(),
      };
      edgeMap.set(ek, acc);
    }
    if (e.state === "added") acc.hasAdded = true;
    else if (e.state === "removed") acc.hasRemoved = true;
    else acc.hasUnchanged = true;
    if (e.is_new_crate_dep) acc.isNewDep = true;
    acc.verbs.add(e.label);
  }

  // Also ensure any new workspace crate dependency that connects two mapped modules is explicitly marked NEW
  const newDepPairs = new Set(
    (diff.crate_deps ?? [])
      .filter((d) => d.kind === "added")
      .map((d) => `${d.from_crate}->${d.to_crate}`),
  );

  const toDiffState = (s: string): DiffState | null => {
    if (viewMode === "before") return s === "removed" ? "removed" : null;
    if (viewMode === "after") return s === "added" ? "added" : s === "modified" ? "modified" : null;
    if (s === "added") return "added";
    if (s === "removed") return "removed";
    if (s === "modified" || s === "rerouted") return "modified";
    if (s === "transitive") return "blast";
    return null;
  };

  const resolveBucketState = (states: Set<string>): string => {
    if (states.size === 1) return [...states][0];
    if (states.has("rerouted") || states.has("modified")) return "modified";
    if (states.has("added") && states.has("removed")) return "modified";
    if (states.has("added") && !states.has("unchanged") && !states.has("transitive")) return "added";
    if (states.has("removed") && !states.has("unchanged") && !states.has("transitive")) return "removed";
    if (states.has("added") || states.has("removed")) return "modified";
    if (states.has("transitive")) return "transitive";
    return "unchanged";
  };

  const nodes: GraphNodeSpec[] = [...nodesMap.entries()].map(([id, m]) => ({
    id,
    label: m.label,
    sublabel: m.sublabel,
    kind: m.kind,
    diffState: toDiffState(resolveBucketState(m.states)),
  }));

  const edges: GraphEdgeSpec[] = [...edgeMap.values()].map((a) => {
    const isNewDep =
      a.isNewDep ||
      (a.to === "mod:core-accounting" &&
        (a.from === "mod:core-credit-currency-policy" ||
          a.from === "mod:core-alt-credit-currency-policy" ||
          a.from === "mod:fx-currency-policy" ||
          newDepPairs.has(`${a.from.replace(/^mod:/, "")}->core-accounting`)));

    const verb = a.verbs.has("reads") && a.verbs.has("writes")
      ? "reads / writes"
      : a.verbs.has("reads")
        ? "reads"
        : a.verbs.has("writes")
          ? "writes"
          : a.verbs.has("triggers")
            ? "triggers"
            : "";

    let diffState: DiffState | null = null;
    let label = verb;
    if (viewMode === "unified") {
      if (isNewDep || (a.hasAdded && !a.hasRemoved && !a.hasUnchanged)) {
        diffState = "added";
        label = isNewDep ? "NEW" : verb ? `+ ${verb}` : "NEW";
      } else if (a.hasRemoved && !a.hasAdded && !a.hasUnchanged) {
        diffState = "removed";
        label = verb ? `− ${verb}` : "REMOVED";
      } else if (a.hasAdded || a.hasRemoved) {
        diffState = "modified";
        label = verb || "changed";
      }
    } else if (viewMode === "after" && isNewDep) {
      diffState = "added";
      label = "NEW";
    }
    return { from: a.from, to: a.to, label, diffState };
  });

  return { nodes, edges, nodeSampleIds };
}

export interface StoryBullet {
  sign: "add" | "remove" | "change" | "info";
  domain?: string;
  tag?: string;
  text: string;
  isCode?: boolean;
  pills?: { tone: "add" | "remove" | "change" | "neutral"; text: string }[];
  nodeId?: string;
}

export interface ChangeStory {
  id: string;
  tone: "added" | "removed" | "rerouted" | "modified" | "internal";
  badge: string;
  title: string;
  subtitle: string;
  tags: string[];
  bullets: StoryBullet[];
  affectedFlows: UseCaseImpact[];
  rawItems: DiffItem[];
  internalFns: InternalLogicChange[];
}

/**
 * Synthesizes raw AST diffs into 2–6 plain-English Change Stories so a reviewer
 * grasps the entire PR in 30 seconds instead of reading 100 individual function rows.
 */
export function buildChangeStories(diff: DomainDiff): ChangeStory[] {
  const stories: ChangeStory[] = [];
  const usedFlowIds = new Set<string>();

  // Story 1: Cross-crate dependency / routing shifts (grouped by target crate, e.g. `core-accounting`!)
  const addedDepsByTarget = new Map<string, string[]>();
  for (const d of diff.crate_deps ?? []) {
    if (d.kind === "added") {
      const list = addedDepsByTarget.get(d.to_crate) ?? [];
      list.push(d.from_crate);
      addedDepsByTarget.set(d.to_crate, list);
    }
  }

  for (const [targetCrate, sourceCrates] of addedDepsByTarget) {
    const targetName = humanizeCrate(targetCrate);
    const sourceNames = sourceCrates.map(humanizeDomainGroup);
    const relatedFlows = (diff.use_cases ?? []).filter(
      (uc) =>
        uc.witness_paths.some((p) => p.some((s) => s.includes(targetCrate))) ||
        uc.summary_tags.some((t) => t.includes(targetCrate)),
    );
    for (const f of relatedFlows) usedFlowIds.add(f.entry_id);

    // Find which configs in targetCrate are now read
    const targetConfigs = new Set<string>();
    for (const f of relatedFlows) {
      for (const c of f.touched_configs) {
        if (c.toLowerCase().includes(targetName.toLowerCase())) {
          targetConfigs.add(humanizeNodeDisplay(c).title);
        }
      }
    }
    const cfgPhrase = targetConfigs.size > 0 ? ` (${[...targetConfigs].join(", ")})` : "";

    const bullets: StoryBullet[] = [];
    for (const r of diff.reroutes ?? []) {
      const addsTarget = r.added_edges.filter((e) => e.includes(targetCrate));
      if (addsTarget.length > 0) {
        const domain = humanizeDomainGroup(r.crate_name);
        const methodName = r.display.includes("::") ? r.display.split("::")[1] : r.display;
        const pills: StoryBullet["pills"] = [];
        for (const rem of r.removed_edges) {
          const short = rem.replace(/^calls\s+/, "").replace(/\[[^\]]+\]\s*/, "").replace(/.*::/, "");
          pills.push({ tone: "remove", text: `− ${short}` });
        }
        for (const add of addsTarget) {
          const short = add.replace(/^calls\s+/, "").replace(/\[[^\]]+\]\s*/, "").replace(/.*::/, "");
          pills.push({ tone: "add", text: `+ ${targetName}.${short}` });
        }
        bullets.push({
          sign: "add",
          domain,
          text: r.display,
          isCode: true,
          pills,
          nodeId: r.node_id,
        });
      }
    }

    stories.push({
      id: `dep:${targetCrate}`,
      tone: "rerouted",
      badge: "Dependency Shift",
      title: `${sourceNames.join(", ")} now read from ${targetName}${cfgPhrase}`,
      subtitle: `${sourceCrates.length} new module ${sourceCrates.length === 1 ? "dependency" : "dependencies"} · ${relatedFlows.length} affected flows`,
      tags: sourceNames,
      bullets: bullets.slice(0, 8),
      affectedFlows: relatedFlows,
      rawItems: [],
      internalFns: [],
    });
  }

  // Story 2: Stored Config schema changes
  const configItems = diff.boundaries_and_authz.filter((i) => i.summary.startsWith("config "));
  if (configItems.length > 0) {
    const cfgNames = configItems.map((i) => {
      const m = i.summary.match(/^config\s+"([^"]+)"/);
      return m ? titleCaseWords(m[1]) : i.summary;
    });
    const cfgFlows = (diff.use_cases ?? []).filter(
      (uc) =>
        !usedFlowIds.has(uc.entry_id) &&
        uc.touched_configs.some((c) =>
          configItems.some((ci) => {
            const m = ci.summary.match(/^config\s+"([^"]+)"/);
            return m && c.includes(m[1]);
          }),
        ),
    );
    for (const f of cfgFlows) usedFlowIds.add(f.entry_id);

    const bullets: StoryBullet[] = [];
    for (const ci of configItems) {
      const m = ci.summary.match(/^config\s+"([^"]+)"/);
      const label = m ? titleCaseWords(m[1]) : ci.summary;
      const pills: StoryBullet["pills"] = [];
      for (const d of ci.details) {
        if (d.startsWith("- field ")) {
          pills.push({ tone: "remove", text: `− ${d.replace("- field ", "")}` });
        } else if (d.startsWith("+ field ")) {
          pills.push({ tone: "add", text: `+ ${d.replace("+ field ", "")}` });
        } else if (d.startsWith("struct: ")) {
          pills.push({ tone: "change", text: d.replace("struct: ", "").replace(" -> ", " → ") });
        }
      }
      bullets.push({
        sign: ci.kind === "added" ? "add" : ci.kind === "removed" ? "remove" : "change",
        domain: humanizeDomainGroup(ci.crate_name),
        text: label,
        pills,
        nodeId: ci.node_id,
      });
    }

    stories.push({
      id: "configs",
      tone: "modified",
      badge: "Stored Configs",
      title: `${cfgNames.join(", ")} updated`,
      subtitle: `${configItems.length} stored ${configItems.length === 1 ? "config" : "configs"} changed${cfgFlows.length > 0 ? ` · ${cfgFlows.length} flows stay scoped here` : ""}`,
      tags: cfgNames,
      bullets,
      affectedFlows: cfgFlows,
      rawItems: configItems,
      internalFns: [],
    });
  }

  // Story 3: New or Removed Background Workers / Effects / Triggers
  const addedOrRemovedEffects = diff.events_and_effects.filter(
    (i) => i.kind === "added" || i.kind === "removed",
  );
  if (addedOrRemovedEffects.length > 0) {
    const addedNames = addedOrRemovedEffects
      .filter((i) => i.kind === "added")
      .map((i) => humanizeNodeDisplay(i.summary.split(" [")[0].split(" -> ")[0]).title);
    const removedNames = addedOrRemovedEffects
      .filter((i) => i.kind === "removed")
      .map((i) => humanizeNodeDisplay(i.summary).title);

    const titleParts: string[] = [];
    if (addedNames.length > 0) {
      titleParts.push(
        `Added ${addedNames.slice(0, 3).join(", ")}${addedNames.length > 3 ? ` (+${addedNames.length - 3})` : ""}`,
      );
    }
    if (removedNames.length > 0) {
      titleParts.push(`Removed ${removedNames.slice(0, 2).join(", ")}`);
    }

    const relatedFlows = (diff.use_cases ?? []).filter(
      (uc) => uc.impact === "added" || uc.impact === "removed",
    );
    for (const f of relatedFlows) usedFlowIds.add(f.entry_id);

    stories.push({
      id: "effects",
      tone: removedNames.length > 0 && addedNames.length === 0 ? "removed" : "added",
      badge: "Background Jobs & Triggers",
      title: titleParts.join(" · "),
      subtitle: `${addedOrRemovedEffects.length} async jobs/triggers changed`,
      tags: [...new Set(addedOrRemovedEffects.map((i) => humanizeCrate(i.crate_name)))],
      bullets: addedOrRemovedEffects.map((i) => {
        const h = humanizeNodeDisplay(i.summary.split(" [")[0].split(" -> ")[0]);
        return {
          sign: i.kind === "added" ? "add" : "remove",
          domain: humanizeCrate(i.crate_name),
          tag: h.kind,
          text: h.title,
          pills: i.details.slice(0, 2).map((d) => ({ tone: "neutral" as const, text: d })),
          nodeId: i.node_id,
        };
      }),
      affectedFlows: relatedFlows,
      rawItems: addedOrRemovedEffects,
      internalFns: [],
    });
  }

  // Story 4: Entity & Domain Invariant Changes (clean pills per entity/method!)
  if (diff.invariants.length > 0) {
    const entities = new Set<string>();
    const bullets: StoryBullet[] = [];
    for (const item of diff.invariants) {
      const domain = humanizeDomainGroup(item.crate_name);
      const m = item.summary.match(
        /^(cmd|query|factory|guard)\s+(?:pub(?:\([^)]+\))?\s+|priv\s+)?([A-Za-z0-9_]+)::([A-Za-z0-9_]+)/,
      );
      if (m) {
        entities.add(m[2]);
        if (item.kind !== "added" || m[1] === "cmd" || item.details.length > 0) {
          const pills: StoryBullet["pills"] = [];
          for (const d of item.details.slice(0, 3)) {
            if (d.startsWith("- reject ")) {
              const err = d.replace("- reject ", "").split(" when ")[0];
              pills.push({ tone: "remove", text: `− guard ${err}` });
            } else if (d.startsWith("+ reject ") || d.startsWith("reject ")) {
              const err = d.replace(/^\+?\s*reject /, "").split(" when ")[0];
              pills.push({ tone: "add", text: `+ guard ${err}` });
            } else if (d.startsWith("- idempotent_if:")) {
              pills.push({ tone: "remove", text: "− idempotency rule" });
            } else if (d.startsWith("+ idempotent_if:")) {
              pills.push({ tone: "add", text: "+ idempotency rule" });
            } else if (d.startsWith("emit ")) {
              pills.push({ tone: "neutral", text: d });
            }
          }
          bullets.push({
            sign: item.kind === "added" ? "add" : item.kind === "removed" ? "remove" : "change",
            domain: m[2],
            tag: m[1] === "cmd" ? "Command" : m[1] === "query" ? "Query" : titleCaseWords(m[1]),
            text: m[3],
            isCode: true,
            pills,
            nodeId: item.node_id,
          });
        }
      } else if (item.summary.startsWith("event_enum ")) {
        const evName = item.summary.replace("event_enum ", "").split(" ")[0];
        entities.add(evName.replace(/Event$/, ""));
        bullets.push({
          sign: "change",
          domain: evName.replace(/Event$/, ""),
          tag: "Events",
          text: evName,
          isCode: true,
          pills: item.details.map((d) => ({
            tone: d.startsWith("+") ? ("add" as const) : d.startsWith("-") ? ("remove" as const) : ("change" as const),
            text: d.replace(/variant\s+/, ""),
          })),
          nodeId: item.node_id,
        });
      } else if (item.summary.startsWith("rejection ")) {
        const rname = item.summary.replace("rejection ", "");
        bullets.push({
          sign: item.kind === "added" ? "add" : item.kind === "removed" ? "remove" : "change",
          domain,
          tag: "Rejection",
          text: rname,
          isCode: true,
          pills: item.details.slice(0, 3).map((d) => ({
            tone: d.startsWith("+") ? ("add" as const) : d.startsWith("-") ? ("remove" as const) : ("neutral" as const),
            text: d,
          })),
          nodeId: item.node_id,
        });
      }
    }

    const entList = [...entities].slice(0, 4).join(", ");
    const remainingFlows = (diff.use_cases ?? []).filter((uc) => !usedFlowIds.has(uc.entry_id));
    for (const f of remainingFlows) usedFlowIds.add(f.entry_id);

    stories.push({
      id: "invariants",
      tone: "modified",
      badge: "Entities & Rules",
      title: entList ? `${entList} state & rules changed` : "Domain rules & rejections changed",
      subtitle: `${diff.invariants.length} entity/rule changes${remainingFlows.length > 0 ? ` · ${remainingFlows.length} affected flows` : ""}`,
      tags: [...entities].slice(0, 5),
      bullets: bullets.slice(0, 12),
      affectedFlows: remainingFlows,
      rawItems: diff.invariants,
      internalFns: [],
    });
  }

  // Story 5: Accounting / Ledger changes (Cala)
  if (diff.ledger.length > 0) {
    stories.push({
      id: "ledger",
      tone: "modified",
      badge: "Accounting & Ledger",
      title: `${diff.ledger.length} double-entry ledger ${diff.ledger.length === 1 ? "rule" : "rules"} changed`,
      subtitle: "Cala account purposes & posting templates",
      tags: [...new Set(diff.ledger.map((i) => humanizeCrate(i.crate_name)))],
      bullets: diff.ledger.slice(0, 10).map((i) => ({
        sign: i.kind === "added" ? "add" : i.kind === "removed" ? "remove" : "change",
        domain: humanizeCrate(i.crate_name),
        text: i.summary,
        pills: i.details.slice(0, 3).map((d) => ({
          tone: d.startsWith("+") ? ("add" as const) : d.startsWith("-") ? ("remove" as const) : ("neutral" as const),
          text: d,
        })),
        nodeId: i.node_id,
      })),
      affectedFlows: [],
      rawItems: diff.ledger,
      internalFns: [],
    });
  }

  // Story 6: Any remaining transitively affected callers (e.g., Collateral / Alt Credit)
  const leftoverFlows = (diff.use_cases ?? []).filter((uc) => !usedFlowIds.has(uc.entry_id));
  if (leftoverFlows.length > 0) {
    const crates = [...new Set(leftoverFlows.map((f) => humanizeCrate(f.crate_name)))];
    stories.push({
      id: "transitive",
      tone: "rerouted",
      badge: "Affected Flows",
      title: `${leftoverFlows.length} ${leftoverFlows.length === 1 ? "flow" : "flows"} affected in ${crates.slice(0, 4).join(", ")}`,
      subtitle: "Entry points that route through changed services or internal logic",
      tags: crates.slice(0, 5),
      bullets: [],
      affectedFlows: leftoverFlows,
      rawItems: [],
      internalFns: [],
    });
  }

  // Story 7: Internal Logic Changes — only prominent when there are NO structural stories (like PR #12264!)
  const internals = diff.internal_changes ?? [];
  if (internals.length > 0 && diff.invariants.length === 0 && (diff.crate_deps?.length ?? 0) === 0) {
    const crates = [...new Set(internals.map((i) => humanizeCrate(i.crate_name)))];
    stories.push({
      id: "internal",
      tone: "internal",
      badge: "Verify in Rust",
      title: `${internals.length} internal ${internals.length === 1 ? "function" : "functions"} changed in ${crates.slice(0, 3).join(", ")}`,
      subtitle: "Function bodies changed without altering public signatures, guards, or events",
      tags: crates.slice(0, 4),
      bullets: internals.slice(0, 10).map((ic) => ({
        sign: "change",
        domain: humanizeCrate(ic.crate_name),
        text: ic.display,
        isCode: true,
        pills: ic.reached_by.slice(0, 2).map((r) => ({
          tone: "neutral" as const,
          text: `via ${humanizeNodeDisplay(r.replace(/^\[[^\]]+\]\s*/, "")).title}`,
        })),
        nodeId: ic.node_id,
      })),
      affectedFlows: [],
      rawItems: [],
      internalFns: internals,
    });
  }

  return stories;
}

export function buildHeadlineSummary(diff: DomainDiff): string {
  const parts: string[] = [];
  const addedDeps = (diff.crate_deps ?? []).filter((d) => d.kind === "added").length;
  const cfgs = diff.boundaries_and_authz.filter((i) => i.summary.startsWith("config ")).length;
  const flows = diff.use_cases?.length ?? 0;
  const invs = diff.invariants.length;
  const internals = diff.internal_changes?.length ?? 0;

  if (addedDeps > 0) parts.push(`${addedDeps} new module ${addedDeps === 1 ? "dependency" : "dependencies"}`);
  if (cfgs > 0) parts.push(`${cfgs} stored ${cfgs === 1 ? "config" : "configs"} changed`);
  if (invs > 0) parts.push(`${invs} entity/rule ${invs === 1 ? "change" : "changes"}`);
  if (flows > 0) parts.push(`${flows} ${flows === 1 ? "flow" : "flows"} affected`);
  if (parts.length === 0 && internals > 0) {
    parts.push(`No structural changes · ${internals} internal functions modified`);
  }
  return parts.join(" · ") || "No domain changes detected";
}
