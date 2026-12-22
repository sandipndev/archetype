import { For, Show, createMemo, createSignal } from "solid-js";
import type { InspectorTarget, UiPayload } from "../types";
import { buildDiffIndex, lookupLocs, type DiffState } from "../helpers";
import { DagreGraph, type GraphEdgeSpec, type GraphNodeSpec } from "./DagreGraph";

interface Props {
  payload: UiPayload;
  onInspect: (target: InspectorTarget) => void;
}

export function FlowsView(props: Props) {
  const diffIndex = createMemo(() => buildDiffIndex(props.payload.diff));
  const [subTab, setSubTab] = createSignal<"obix" | "eod" | "swimlane">("obix");
  const [diffMode, setDiffMode] = createSignal<"unified" | "before" | "after">("unified");
  const [moduleFilter, setModuleFilter] = createSignal(
    props.payload.mode === "diff" ? "__pr_ego__" : "CoreCreditEvent",
  );

  const eventFamilies = createMemo(() => {
    const fams = new Set<string>();
    for (const e of props.payload.atlas.causal_edges) {
      for (const end of [e.from, e.to]) {
        if (end.startsWith("public_event:")) {
          const rest = end.slice("public_event:".length);
          const fam = rest.split("::")[0];
          if (fam) fams.add(fam);
        }
      }
    }
    return [...fams].sort();
  });

  // 1. OBIX Event Cascade Graph (scoped — never a hairball!)
  const obixGraph = createMemo(() => {
    const activeAtlas =
      diffMode() === "before" && props.payload.base_atlas
        ? props.payload.base_atlas
        : props.payload.atlas;
    const baseEdges = props.payload.base_atlas?.causal_edges ?? [];
    const headEdges = props.payload.atlas.causal_edges;

    const edgeKey = (e: { from: string; relation: string; to: string }) =>
      `${e.from}|${e.relation}|${e.to}`;
    const baseSet = new Set(baseEdges.map(edgeKey));
    const headSet = new Set(headEdges.map(edgeKey));

    const unionEdges =
      props.payload.mode === "diff" && diffMode() === "unified"
        ? [...headEdges, ...baseEdges.filter((e) => !headSet.has(edgeKey(e)))]
        : activeAtlas.causal_edges;

    const fam = moduleFilter();
    const touchedSet = new Set<string>();
    if (props.payload.diff) {
      for (const b of props.payload.diff.blast_radius) {
        touchedSet.add(b.touched_node);
        touchedSet.add(b.impacted_node);
      }
      for (const item of props.payload.diff.events_and_effects) {
        touchedSet.add(item.summary);
      }
    }

    const filteredEdges = unionEdges.filter((e) => {
      if (fam === "__pr_ego__") {
        const k = edgeKey(e);
        if (props.payload.mode === "diff" && (!baseSet.has(k) || !headSet.has(k))) return true;
        return touchedSet.has(e.from) || touchedSet.has(e.to);
      }
      if (fam === "__all__") return true;
      return e.from.includes(fam) || e.to.includes(fam);
    });

    // Cap to avoid hairball if __all__ is huge
    const capped = filteredEdges.slice(0, 80);

    const nodesMap = new Map<string, GraphNodeSpec>();
    const edges: GraphEdgeSpec[] = [];

    for (const e of capped) {
      const k = edgeKey(e);
      let edgeState: DiffState | null = null;
      if (props.payload.mode === "diff" && diffMode() === "unified") {
        if (!baseSet.has(k)) edgeState = "added";
        else if (!headSet.has(k)) edgeState = "removed";
        else if (props.payload.diff?.blast_radius.some((b) => b.touched_node === e.from && b.impacted_node === e.to)) {
          edgeState = "blast";
        }
      }

      for (const id of [e.from, e.to]) {
        if (!nodesMap.has(id)) {
          const [kind, ...rest] = id.split(":");
          const label = rest.join(":");
          let nState: DiffState | null = null;
          if (props.payload.mode === "diff" && diffMode() === "unified") {
            if (edgeState === "added" && id === e.to) nState = "added";
            else if (edgeState === "removed" && id === e.to) nState = "removed";
            else if (props.payload.diff?.blast_radius.some((b) => b.impacted_node === id)) {
              nState = "blast";
            }
          }
          const scope = label.includes("::") ? label.split("::")[0] : "";
          nodesMap.set(id, {
            id,
            label: label.split("::").pop() || label,
            sublabel: scope ? `${kind} · ${scope}` : kind,
            diffState: nState,
          });
        }
      }

      edges.push({
        from: e.from,
        to: e.to,
        label: e.condition ? `${e.relation} [if]` : e.relation,
        diffState: edgeState,
      });
    }

    return { nodes: [...nodesMap.values()], edges, total: filteredEdges.length };
  });

  // 2. EOD + PII Plans DAG
  const plansGraph = createMemo(() => {
    const phases = props.payload.atlas.plans.eod_phases;
    const basePhases = new Map(
      (props.payload.base_atlas?.plans.eod_phases ?? []).map((p) => [p.name, p]),
    );
    const nodes: GraphNodeSpec[] = [];
    const edges: GraphEdgeSpec[] = [];

    for (const p of phases) {
      const nodeId = `plan:eod::${p.name}`;
      let st: DiffState | null = diffIndex().nodeStates.get(nodeId) ?? null;
      if (
        !st &&
        props.payload.diff?.blast_radius.some((b) => b.impacted_node === nodeId)
      ) {
        st = "blast";
      }
      nodes.push({
        id: p.name,
        label: p.name,
        sublabel: p.after.length === 0 ? "root phase" : `after ${p.after.length}`,
        kind: "plan",
        diffState: st,
      });
      const baseAfter = new Set(basePhases.get(p.name)?.after ?? []);
      for (const dep of p.after) {
        const edgeState: DiffState | null =
          props.payload.mode === "diff" && !baseAfter.has(dep)
            ? "added"
            : st === "blast"
              ? "blast"
              : null;
        edges.push({ from: dep, to: p.name, diffState: edgeState });
      }
    }
    return { nodes, edges };
  });

  // 3. 3-Layer Swimlane Summary
  const swimlaneRoutes = createMemo(() => {
    return props.payload.atlas.routes.slice(0, 120).map((r) => {
      const id = `route:${r.server_crate}::${r.op_kind}::${r.op_name}`;
      const viaApp = r.target_calls.some((t) => {
        const seg = t.split(".")[1] ?? "";
        return [
          "deactivate_partner",
          "create_deposit_account_product",
          "create_credit_facility_product",
          "close_customer",
          "configure_credit_currency_policy",
          "configure_credit_accounting_integration",
        ].includes(seg);
      });
      const multiTarget = r.target_calls.length > 1;
      return { route: r, id, viaApp, multiTarget, state: diffIndex().nodeStates.get(id) };
    });
  });

  return (
    <div class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-[var(--card)] p-3">
        <div class="flex items-center gap-1 rounded-md bg-[var(--sidebar)] p-1 border">
          {(
            [
              ["obix", "OBIX Event Cascade"],
              ["eod", "EOD Plans DAG"],
              ["swimlane", "3-Layer Swimlane"],
            ] as const
          ).map(([key, label]) => (
            <button
              type="button"
              class={`rounded px-3 py-1 text-xs font-medium transition ${
                subTab() === key
                  ? "bg-[var(--primary)] text-[var(--primary-foreground)]"
                  : "hover:bg-[var(--muted)]"
              }`}
              onClick={() => setSubTab(key)}
            >
              {label}
            </button>
          ))}
        </div>

        <Show when={subTab() === "obix"}>
          <div class="flex flex-wrap items-center gap-2">
            <select
              value={moduleFilter()}
              onChange={(e) => setModuleFilter(e.currentTarget.value)}
              class="rounded-md border bg-[var(--sidebar)] px-2.5 py-1.5 text-xs font-mono outline-none"
            >
              <Show when={props.payload.mode === "diff"}>
                <option value="__pr_ego__">PR Ego-Graph (changed + blast radius)</option>
              </Show>
              <For each={eventFamilies()}>{(f) => <option value={f}>{f}</option>}</For>
              <option value="__all__">All (first 80 edges)</option>
            </select>

            <Show when={props.payload.mode === "diff"}>
              <div class="flex items-center gap-1 rounded-md border bg-[var(--sidebar)] p-0.5 text-[11px]">
                {(["unified", "before", "after"] as const).map((m) => (
                  <button
                    type="button"
                    class={`rounded px-2 py-1 capitalize ${
                      diffMode() === m ? "bg-[var(--card)] font-semibold shadow-xs" : ""
                    }`}
                    onClick={() => setDiffMode(m)}
                  >
                    {m}
                  </button>
                ))}
              </div>
            </Show>
          </div>
        </Show>
      </div>

      {/* Legend */}
      <div class="flex flex-wrap items-center gap-3 text-[11px] font-mono text-[var(--muted-foreground)]">
        <span class="inline-flex items-center gap-1">
          <span class="h-2.5 w-2.5 rounded-full bg-[var(--success)]" /> + Added
        </span>
        <span class="inline-flex items-center gap-1">
          <span class="h-2.5 w-2.5 rounded-full bg-[var(--destructive)]" /> - Removed
        </span>
        <span class="inline-flex items-center gap-1">
          <span class="h-2.5 w-2.5 rounded-full bg-[var(--info)]" /> ~ Modified
        </span>
        <span class="inline-flex items-center gap-1">
          <span class="h-2.5 w-2.5 rounded-full border border-dashed border-[var(--warning)] bg-[var(--warning-soft)]" />{" "}
          ! Blast Radius (unchanged downstream)
        </span>
      </div>

      <Show when={subTab() === "obix"}>
        <DagreGraph
          nodes={obixGraph().nodes}
          edges={obixGraph().edges}
          rankdir="LR"
          height={580}
          onSelectNode={(n) =>
            props.onInspect({
              nodeId: n.id,
              title: n.label,
              subtitle: n.sublabel,
              badge: "causal_node",
              diffState: n.diffState ?? null,
              ...lookupLocs(props.payload, n.id),
            })
          }
        />
        <Show when={obixGraph().total > 80}>
          <p class="text-xs text-[var(--muted-foreground)]">
            Showing first 80 of {obixGraph().total} edges — filter by event family above for a
            focused cascade.
          </p>
        </Show>
      </Show>

      <Show when={subTab() === "eod"}>
        <DagreGraph
          nodes={plansGraph().nodes}
          edges={plansGraph().edges}
          rankdir="LR"
          height={580}
          onSelectNode={(n) => {
            const id = `plan:eod::${n.id}`;
            props.onInspect({
              nodeId: id,
              title: n.label,
              subtitle: "EOD Orchestration Phase",
              badge: "eod_phase",
              diffState: n.diffState ?? null,
              ...lookupLocs(props.payload, id),
            });
          }}
        />
      </Show>

      <Show when={subTab() === "swimlane"}>
        <div class="rounded-lg border bg-[var(--card)] overflow-hidden">
          <div class="grid grid-cols-3 border-b bg-[var(--sidebar)] px-4 py-2 text-[10px] font-bold uppercase tracking-wider text-[var(--muted-foreground)]">
            <div>1. Ingress (GraphQL Server)</div>
            <div>2. Layer Path (App vs. Direct Domain)</div>
            <div>3. Target Surface / Rejection Family</div>
          </div>
          <div class="max-h-[540px] overflow-y-auto divide-y font-mono text-xs">
            <For each={swimlaneRoutes()}>
              {(row) => (
                <div
                  class="grid grid-cols-3 items-center gap-3 px-4 py-2 cursor-pointer hover:bg-[var(--muted)]/50"
                  onClick={() =>
                    props.onInspect({
                      nodeId: row.id,
                      title: `${row.route.op_kind} ${row.route.op_name}`,
                      subtitle: row.route.server_crate,
                      badge: "route",
                      diffState: row.state ?? null,
                      details: row.route.target_calls,
                      ...lookupLocs(props.payload, row.id),
                    })
                  }
                >
                  <div class="truncate">
                    <span class="text-[var(--muted-foreground)]">[{row.route.server_crate}] </span>
                    <span class="font-semibold">{row.route.op_name}</span>
                  </div>
                  <div class="flex flex-wrap gap-1.5">
                    <span class="rounded border bg-[var(--sidebar)] px-1.5 py-0.5 text-[10px]">
                      {row.viaApp ? "Ingress → App → Domain" : "Ingress → Domain"}
                    </span>
                    <Show when={row.multiTarget}>
                      <span class="rounded border bg-[var(--warning-soft)] text-[var(--warning)] px-1.5 py-0.5 text-[10px]">
                        multi-call ({row.route.target_calls.length})
                      </span>
                    </Show>
                  </div>
                  <div class="truncate text-[11px] text-[var(--muted-foreground)]">
                    {row.route.target_calls.join(", ") || "—"}
                  </div>
                </div>
              )}
            </For>
          </div>
        </div>
      </Show>
    </div>
  );
}
