import { For, Show, createMemo, createSignal } from "solid-js";
import { GitFork } from "lucide-solid";
import type { CallPathDiffGraph, InspectorTarget, UiPayload } from "../types";
import { lookupLocs, type DiffState } from "../helpers";
import { DagreGraph, type GraphEdgeSpec, type GraphNodeSpec } from "./DagreGraph";

interface Props {
  payload: UiPayload;
  graph: CallPathDiffGraph;
  onInspect: (target: InspectorTarget) => void;
}

function toDiffState(s: string): DiffState | null {
  if (s === "added") return "added";
  if (s === "removed") return "removed";
  if (s === "modified" || s === "rerouted") return "modified";
  if (s === "transitive") return "blast";
  return null;
}

function stateRank(s: string): number {
  switch (s) {
    case "added":
      return 0;
    case "removed":
      return 1;
    case "rerouted":
      return 2;
    case "modified":
      return 3;
    case "transitive":
      return 4;
    default:
      return 5;
  }
}

export function CallPathGraphCard(props: Props) {
  const [granularity, setGranularity] = createSignal<"component" | "method">("component");
  const [viewMode, setViewMode] = createSignal<"unified" | "before" | "after">("unified");
  const [includeEntries, setIncludeEntries] = createSignal(false);
  const [crateFilter, setCrateFilter] = createSignal<string>("all");

  const crates = createMemo(() => {
    const s = new Set<string>();
    for (const n of props.graph.nodes) s.add(n.crate_name);
    return [...s].sort();
  });

  // In component mode, default hiding Entry Points only when the graph has many nodes (>18) so architecture stays crystal clear
  const hasManyEntries = createMemo(
    () =>
      props.graph.nodes.filter((n) => n.kind === "effect" || n.kind === "trigger" || n.kind === "route")
        .length > 8,
  );

  const computed = createMemo(() => {
    const mode = viewMode();
    const gran = granularity();
    const cf = crateFilter();
    const showEntries = includeEntries() || !hasManyEntries();

    const nodeById = new Map(props.graph.nodes.map((n) => [n.id, n]));

    // Filter edges by before/after/unified
    const activeEdges = props.graph.edges.filter((e) => {
      if (mode === "before" && e.state === "added") return false;
      if (mode === "after" && e.state === "removed") return false;
      const fn = nodeById.get(e.from);
      const tn = nodeById.get(e.to);
      if (!fn || !tn) return false;
      if (!showEntries && (fn.kind === "effect" || fn.kind === "trigger" || fn.kind === "route") && fn.state === "transitive") {
        return false;
      }
      if (cf !== "all" && fn.crate_name !== cf && tn.crate_name !== cf) return false;
      return true;
    });

    if (gran === "method") {
      const usedIds = new Set<string>();
      for (const e of activeEdges) {
        usedIds.add(e.from);
        usedIds.add(e.to);
      }
      const nodes: GraphNodeSpec[] = [];
      for (const id of usedIds) {
        const n = nodeById.get(id);
        if (!n) continue;
        nodes.push({
          id: n.id,
          label: n.label,
          sublabel: `${n.kind} · ${n.crate_name}`,
          diffState: mode === "unified" ? toDiffState(n.state) : n.state === "added" && mode === "after" ? "added" : null,
        });
      }
      const edges: GraphEdgeSpec[] = activeEdges.map((e) => ({
        from: e.from,
        to: e.to,
        label: e.is_new_crate_dep ? `NEW DEP · ${e.label}` : e.label,
        diffState:
          mode === "unified"
            ? e.state === "added"
              ? "added"
              : e.state === "removed"
                ? "removed"
                : null
            : e.is_new_crate_dep && mode === "after"
              ? "added"
              : null,
      }));
      return { nodes, edges };
    }

    // Component / Service-level collapsed graph (Arvin's PR #12558 diagram level!)
    const compMap = new Map<
      string,
      { id: string; label: string; sublabel: string; bestState: string; sampleNodeId: string }
    >();

    const getCompId = (id: string) => {
      const n = nodeById.get(id);
      if (!n) return id;
      return n.component;
    };

    const ensureComp = (nodeId: string) => {
      const n = nodeById.get(nodeId);
      if (!n) return;
      const cid = n.component;
      const existing = compMap.get(cid);
      if (!existing) {
        const cleanLabel = cid.replace(/^\[[^\]]+\]\s*/, "");
        compMap.set(cid, {
          id: cid,
          label: cleanLabel,
          sublabel: n.kind === "config" ? `domain config · ${n.crate_name}` : `${n.kind} · ${n.crate_name}`,
          bestState: n.state,
          sampleNodeId: n.id,
        });
      } else if (stateRank(n.state) < stateRank(existing.bestState)) {
        existing.bestState = n.state;
        existing.sampleNodeId = n.id;
      }
    };

    type AggEdge = {
      from: string;
      to: string;
      labels: Set<string>;
      hasAdded: boolean;
      hasRemoved: boolean;
      hasUnchanged: boolean;
      isNewDep: boolean;
    };
    const edgeAgg = new Map<string, AggEdge>();

    for (const e of activeEdges) {
      const fromC = getCompId(e.from);
      const toC = getCompId(e.to);
      if (fromC === toC) continue;
      ensureComp(e.from);
      ensureComp(e.to);
      const k = `${fromC}-->${toC}`;
      let agg = edgeAgg.get(k);
      if (!agg) {
        agg = {
          from: fromC,
          to: toC,
          labels: new Set(),
          hasAdded: false,
          hasRemoved: false,
          hasUnchanged: false,
          isNewDep: false,
        };
        edgeAgg.set(k, agg);
      }
      agg.labels.add(e.label);
      if (e.state === "added") agg.hasAdded = true;
      else if (e.state === "removed") agg.hasRemoved = true;
      else agg.hasUnchanged = true;
      if (e.is_new_crate_dep) agg.isNewDep = true;
    }

    const nodes: GraphNodeSpec[] = [...compMap.values()].map((c) => ({
      id: c.id,
      label: c.label,
      sublabel: c.sublabel,
      diffState:
        mode === "unified"
          ? toDiffState(c.bestState)
          : c.bestState === "added" && mode === "after"
            ? "added"
            : null,
    }));

    const edges: GraphEdgeSpec[] = [...edgeAgg.values()].map((a) => {
      const baseLabel = [...a.labels].slice(0, 2).join("/");
      const label = a.isNewDep ? `NEW · ${baseLabel}` : baseLabel;
      let diffState: DiffState | null = null;
      if (mode === "unified") {
        if (a.hasAdded && !a.hasRemoved && !a.hasUnchanged) diffState = "added";
        else if (a.hasRemoved && !a.hasAdded && !a.hasUnchanged) diffState = "removed";
        else if (a.hasAdded || a.hasRemoved) diffState = "modified";
      } else if (mode === "after" && a.isNewDep) {
        diffState = "added";
      }
      return { from: a.from, to: a.to, label, diffState };
    });

    return { nodes, edges, compMap };
  });

  return (
    <Show when={props.graph.nodes.length > 0 && props.graph.edges.length > 0}>
      <section class="rounded-xl border bg-[var(--card)] overflow-hidden shadow-2xs">
        <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-[var(--sidebar)] px-4 py-2.5">
          <div class="flex items-center gap-2">
            <GitFork class="h-4 w-4 text-[var(--primary)]" />
            <h3 class="text-xs font-semibold uppercase tracking-wider text-[var(--foreground)]">
              Call-Path &amp; Dependency Diff Graph
            </h3>
            <span class="rounded-full bg-[var(--muted)] px-2 py-0.5 font-mono text-[10px] text-[var(--muted-foreground)]">
              {computed().nodes.length} nodes · {computed().edges.length} edges
            </span>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <div class="flex items-center gap-0.5 rounded-md border bg-[var(--card)] p-0.5 text-[11px]">
              <button
                type="button"
                class={`rounded px-2 py-0.5 font-medium ${
                  granularity() === "component"
                    ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                    : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                }`}
                onClick={() => setGranularity("component")}
              >
                Services &amp; Configs
              </button>
              <button
                type="button"
                class={`rounded px-2 py-0.5 font-medium ${
                  granularity() === "method"
                    ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                    : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                }`}
                onClick={() => setGranularity("method")}
              >
                Methods
              </button>
            </div>

            <div class="flex items-center gap-0.5 rounded-md border bg-[var(--card)] p-0.5 text-[11px]">
              {(["before", "unified", "after"] as const).map((m) => (
                <button
                  type="button"
                  class={`rounded px-2 py-0.5 capitalize font-medium ${
                    viewMode() === m
                      ? "bg-[var(--muted)] text-[var(--foreground)] font-semibold"
                      : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                  }`}
                  onClick={() => setViewMode(m)}
                >
                  {m}
                </button>
              ))}
            </div>

            <Show when={hasManyEntries()}>
              <label class="inline-flex items-center gap-1.5 text-[11px] text-[var(--muted-foreground)] cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={includeEntries()}
                  onChange={(e) => setIncludeEntries(e.currentTarget.checked)}
                />
                Show all callers
              </label>
            </Show>

            <Show when={crates().length > 1}>
              <select
                value={crateFilter()}
                onChange={(e) => setCrateFilter(e.currentTarget.value)}
                class="rounded-md border bg-[var(--card)] px-2 py-1 font-mono text-[11px] outline-none"
              >
                <option value="all">All crates ({crates().length})</option>
                <For each={crates()}>{(c) => <option value={c}>{c}</option>}</For>
              </select>
            </Show>
          </div>
        </div>

        <div class="p-3 space-y-2">
          <div class="flex flex-wrap items-center gap-4 text-[11px] font-mono text-[var(--muted-foreground)] px-1">
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-full bg-[var(--success)]" /> + New call / crate dep
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-full bg-[var(--destructive)]" /> − Removed call
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-full bg-[var(--info)]" /> ~ Rerouted / Modified
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-2.5 w-2.5 rounded-full border border-dashed border-[var(--warning)] bg-[var(--warning-soft)]" />{" "}
              ! Transitive caller
            </span>
          </div>

          <DagreGraph
            nodes={computed().nodes}
            edges={computed().edges}
            rankdir="LR"
            height={440}
            onSelectNode={(n) => {
              const sampleId =
                granularity() === "component"
                  ? computed().compMap?.get(n.id)?.sampleNodeId ?? n.id
                  : n.id;
              props.onInspect({
                nodeId: sampleId,
                title: n.label,
                subtitle: n.sublabel,
                badge: granularity() === "component" ? "component" : "call_node",
                diffState: n.diffState ?? null,
                ...lookupLocs(props.payload, sampleId),
              });
            }}
          />
        </div>
      </section>
    </Show>
  );
}
