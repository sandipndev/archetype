import {
  createEffect,
  createMemo,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import { ArrowRight, ChevronDown, Workflow } from "@/components/icons";
import { DomainSymbol } from "@/components/DomainSymbol";
import type { FlowNode, FlowNodeKind } from "@/lib/api";
import type { FlowIndex } from "@/lib/flow-slicer";
import { useWorkbench } from "@/lib/workbench";

export interface FlowJumpButtonProps {
  relPath: string;
  entityCommand?: string;
  serviceOp?: string;
  /** Compact inline pill for command / service-op rows vs slightly larger header pill */
  compact?: boolean;
}

interface ResolvedFlowTarget {
  entryNode: FlowNode;
  selectNodeId?: string;
  /** Short hint showing how this flow reaches the target (e.g. direct caller service) */
  via?: string;
}

const ENTRY_PRIORITY: Record<FlowNodeKind, number> = {
  gql_mutation: 0,
  http_route: 1,
  job: 2,
  plan: 3,
  gql_query: 4,
  gql_subscription: 5,
  effect: 6,
  public_event: 7,
  service_op: 8,
  entity: 9,
  ledger: 10,
  io: 11,
};

function kindAccent(kind: FlowNodeKind, isLight: boolean): string {
  if (isLight) {
    switch (kind) {
      case "gql_mutation":
        return "#8250df";
      case "gql_query":
      case "service_op":
        return "#0969da";
      case "gql_subscription":
      case "entity":
        return "#0e7a6d";
      case "http_route":
      case "effect":
      case "plan":
        return "#9a6700";
      case "public_event":
        return "#bc4c00";
      case "job":
        return "#7c3aed";
      case "ledger":
        return "#1a7f37";
      case "io":
        return "#0550ae";
    }
  }
  switch (kind) {
    case "gql_mutation":
      return "#c586c0";
    case "gql_query":
    case "service_op":
      return "#569cd6";
    case "gql_subscription":
    case "entity":
      return "#4ec9b0";
    case "http_route":
    case "effect":
    case "plan":
      return "#d7ba7d";
    case "public_event":
      return "#ce9178";
    case "job":
      return "#b180d7";
    case "ledger":
      return "#6a9955";
    case "io":
      return "#9cdcfe";
  }
}

function normalizeCmdLabel(raw?: string): string {
  if (!raw) return "";
  let s = raw.trim();
  const paren = s.indexOf("(");
  if (paren !== -1) s = s.slice(0, paren);
  const sep = s.lastIndexOf("::");
  if (sep !== -1) s = s.slice(sep + 2);
  return s.trim();
}

function isRootEntryKind(kind: FlowNodeKind): boolean {
  return (
    kind === "gql_mutation" ||
    kind === "gql_query" ||
    kind === "http_route" ||
    kind === "job" ||
    kind === "plan"
  );
}

/** Walk upstream from seed node IDs to find all end-to-end entry flows that reach them. */
function collectUpstreamEntries(
  index: FlowIndex,
  seedIds: string[],
  selectNodeId?: string,
): ResolvedFlowTarget[] {
  const entries = new Map<string, ResolvedFlowTarget>();
  const visited = new Set<string>();
  const queue: Array<{ id: string; via?: string; depth: number }> = [];

  for (const sid of seedIds) {
    if (!index.nodeById.has(sid) || visited.has(sid)) continue;
    visited.add(sid);
    const n = index.nodeById.get(sid)!;
    queue.push({ id: sid, via: n.label, depth: 0 });
  }

  while (queue.length > 0) {
    const cur = queue.shift()!;
    const node = index.nodeById.get(cur.id);
    if (!node) continue;

    const incoming = index.inEdges.get(cur.id) ?? [];
    if (isRootEntryKind(node.kind)) {
      if (!entries.has(node.id)) {
        entries.set(node.id, {
          entryNode: node,
          selectNodeId: selectNodeId ?? cur.id,
          via: cur.depth > 0 ? cur.via : undefined,
        });
      }
      // Continue upstream from jobs (e.g. a mutation/entity/event that triggers a job)
      if (node.kind !== "job" || cur.depth >= 5) continue;
    }

    if (cur.depth >= 8) continue;

    let pushedUpstream = false;
    for (const e of incoming) {
      if (visited.has(e.from)) continue;
      const fromNode = index.nodeById.get(e.from);
      if (!fromNode) continue;
      visited.add(e.from);
      pushedUpstream = true;
      queue.push({
        id: e.from,
        via: cur.via,
        depth: cur.depth + 1,
      });
    }

    // If a seed/effect/service has no further upstream callers, include it as an entry itself
    if (
      !pushedUpstream &&
      incoming.length === 0 &&
      (node.kind === "effect" || node.kind === "service_op")
    ) {
      if (!entries.has(node.id)) {
        entries.set(node.id, {
          entryNode: node,
          selectNodeId: selectNodeId ?? node.id,
        });
      }
    }
  }

  return Array.from(entries.values()).sort((a, b) => {
    // PR-changed entries first!
    const da = a.entryNode.diff ? 0 : 1;
    const db = b.entryNode.diff ? 0 : 1;
    if (da !== db) return da - db;
    const pa = ENTRY_PRIORITY[a.entryNode.kind] ?? 99;
    const pb = ENTRY_PRIORITY[b.entryNode.kind] ?? 99;
    if (pa !== pb) return pa - pb;
    return a.entryNode.label.localeCompare(b.entryNode.label);
  });
}

function resolveTargets(
  index: FlowIndex,
  relPath: string,
  entityCommand?: string,
  serviceOp?: string,
): { directNode: FlowNode | null; flows: ResolvedFlowTarget[] } {
  const parts = relPath.split("/");
  const pillar = parts[0];
  const crateName = parts.length >= 3 ? parts[1] : "";
  const stem = (parts[parts.length - 1] ?? "").replace(/\.spec$/, "");

  // 1. Entity or Entity Command
  if (pillar === "entities") {
    const exactId = `entity:${crateName}::${stem}`;
    const entityNode =
      index.nodeById.get(exactId) ??
      index.graph.nodes.find(
        (n) => n.kind === "entity" && n.spec_path === relPath,
      ) ??
      null;
    if (!entityNode) return { directNode: null, flows: [] };

    if (entityCommand) {
      const targetCmd = entityCommand.trim();
      const inEdges = index.inEdges.get(entityNode.id) ?? [];
      const matchingCallers = inEdges
        .filter(
          (e) =>
            e.kind === "mutates" &&
            normalizeCmdLabel(e.label) === targetCmd,
        )
        .map((e) => e.from);

      if (matchingCallers.length === 0) {
        return { directNode: entityNode, flows: [] };
      }
      const flows = collectUpstreamEntries(
        index,
        matchingCallers,
        entityNode.id,
      );
      return { directNode: entityNode, flows };
    }

    // Whole entity
    const inCallers = (index.inEdges.get(entityNode.id) ?? []).map((e) => e.from);
    const flows = collectUpstreamEntries(index, inCallers, entityNode.id);
    return { directNode: entityNode, flows };
  }

  // 2. Service or Service Operation
  if (pillar === "services") {
    if (serviceOp) {
      const exactId = `service_op:${crateName}::${stem}::${serviceOp}`;
      const opNode =
        index.nodeById.get(exactId) ??
        index.graph.nodes.find(
          (n) =>
            n.kind === "service_op" &&
            n.spec_path === relPath &&
            n.label.endsWith(`::${serviceOp}`),
        ) ??
        null;
      if (!opNode) return { directNode: null, flows: [] };
      const inCallers = (index.inEdges.get(opNode.id) ?? []).map((e) => e.from);
      const flows = collectUpstreamEntries(index, inCallers, opNode.id);
      return { directNode: opNode, flows };
    }

    // Whole service: gather all ops belonging to this service spec
    const svcOps = index.graph.nodes.filter(
      (n) => n.kind === "service_op" && n.spec_path === relPath,
    );
    if (svcOps.length === 0) return { directNode: null, flows: [] };
    const flows = collectUpstreamEntries(
      index,
      svcOps.map((o) => o.id),
      svcOps[0].id,
    );
    return { directNode: svcOps[0], flows };
  }

  // 3. Effect
  if (pillar === "effects") {
    const exactId = `effect:${crateName}::${stem}`;
    const effNode =
      index.nodeById.get(exactId) ??
      index.graph.nodes.find(
        (n) => n.kind === "effect" && n.spec_path === relPath,
      ) ??
      null;
    if (!effNode) return { directNode: null, flows: [] };
    const inCallers = (index.inEdges.get(effNode.id) ?? []).map((e) => e.from);
    const flows = collectUpstreamEntries(index, inCallers, effNode.id);
    return { directNode: effNode, flows };
  }

  return { directNode: null, flows: [] };
}

export function FlowJumpButton(props: FlowJumpButtonProps) {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const [open, setOpen] = createSignal(false);
  let containerRef: HTMLDivElement | undefined;

  const isLight = () => wb.theme() === "light";

  // Lazily warm the FlowIndex once for the active workspace (cached in workbench)
  createEffect(() => {
    if (wb.workspaceMode() === "review") {
      const rev = wb.activeReview();
      if (rev?.meta.has_base) {
        void wb.ensureReviewFlowsLoaded(rev.meta.id);
      }
    } else {
      const aid = wb.activeAtlasId();
      if (aid) {
        void wb.ensureAtlasFlowsLoaded(aid);
      }
    }
  });

  onMount(() => {
    const onDown = (e: MouseEvent) => {
      if (open() && containerRef && !containerRef.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && open()) setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    });
  });

  const resolved = createMemo(() => {
    const idx = wb.activeFlowIndex();
    if (!idx) return { directNode: null, flows: [] as ResolvedFlowTarget[] };
    return resolveTargets(idx, props.relPath, props.entityCommand, props.serviceOp);
  });

  const jumpToFlow = (nodeId: string, selectId?: string) => {
    setOpen(false);
    wb.setActiveView("flows");
    wb.setSidebarOpen(true);

    if (wb.workspaceMode() === "review" && wb.activeReviewId()) {
      void navigate({
        to: "/reviews/$reviewId/flows",
        params: { reviewId: wb.activeReviewId()! },
        search: {
          node: nodeId,
          select: selectId && selectId !== nodeId ? selectId : undefined,
        },
      });
    } else if (wb.activeAtlasId()) {
      void navigate({
        to: "/atlases/$atlasId/flows",
        params: { atlasId: wb.activeAtlasId()! },
        search: {
          node: nodeId,
          select: selectId && selectId !== nodeId ? selectId : undefined,
        },
      });
    }
  };

  const flowCount = () => resolved().flows.length;
  const canShow = () => {
    const r = resolved();
    // For specific entity commands, only show if at least 1 flow actually calls that command
    if (props.entityCommand) return r.flows.length > 0;
    // For service ops, entities, and effects, show if there are upstream flows OR a direct flow node
    return r.flows.length > 0 || !!r.directNode;
  };

  const handleTriggerClick = (e: MouseEvent) => {
    e.stopPropagation();
    const r = resolved();
    if (r.flows.length === 1) {
      jumpToFlow(r.flows[0].entryNode.id, r.flows[0].selectNodeId);
      return;
    }
    if (r.flows.length === 0 && r.directNode) {
      jumpToFlow(r.directNode.id);
      return;
    }
    setOpen((v) => !v);
  };

  const buttonTitle = () => {
    const r = resolved();
    if (r.flows.length === 1) {
      return `Open BPMN flow: ${r.flows[0].entryNode.label}`;
    }
    if (r.flows.length > 1) {
      return `${r.flows.length} flows use this — click to choose`;
    }
    if (r.directNode) {
      return `Open in Flow Explorer: ${r.directNode.label}`;
    }
    return "Open in Flow Explorer";
  };

  return (
    <Show when={canShow()}>
      <div
        ref={containerRef}
        class="relative inline-flex shrink-0"
        onClick={(e) => e.stopPropagation()}
      >
        <button
          type="button"
          onClick={handleTriggerClick}
          title={buttonTitle()}
          class={`inline-flex items-center gap-1 rounded border font-mono transition ${
            props.compact
              ? "border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] px-1.5 py-[1px] text-[10px] text-[var(--vscode-fg-muted)] hover:border-[var(--vscode-accent)] hover:text-[var(--vscode-fg-bright)]"
              : "border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-0.5 text-[11px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-[var(--vscode-fg-bright)]"
          }`}
        >
          <Workflow class={props.compact ? "h-2.5 w-2.5 text-[#c586c0]" : "h-3 w-3 text-[#c586c0]"} />
          <span>
            {flowCount() === 0
              ? "Flow"
              : flowCount() === 1
                ? "Flow"
                : `Flows (${flowCount()})`}
          </span>
          <Show when={flowCount() > 1}>
            <ChevronDown class="h-2.5 w-2.5 opacity-70" />
          </Show>
        </button>

        <Show when={open() && flowCount() > 1}>
          <div class="absolute top-full right-0 z-50 mt-1 w-[320px] max-w-[85vw] overflow-hidden rounded-md border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] shadow-2xl">
            <div class="border-b border-[var(--vscode-border)] px-2.5 py-1.5 font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Flows using{" "}
              <span class="normal-case text-[var(--vscode-fg-bright)]">
                {props.entityCommand ??
                  props.serviceOp ??
                  resolved().directNode?.label ??
                  "this"}
              </span>{" "}
              ({flowCount()})
            </div>

            <div class="max-h-[260px] overflow-y-auto py-1">
              <For each={resolved().flows}>
                {(item) => {
                  const color = () =>
                    kindAccent(item.entryNode.kind, isLight());
                  return (
                    <button
                      type="button"
                      onClick={() =>
                        jumpToFlow(item.entryNode.id, item.selectNodeId)
                      }
                      class="flex w-full items-center gap-2 px-2.5 py-1.5 text-left font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)]"
                      title={`${item.entryNode.subkind ?? item.entryNode.crate_name}::${item.entryNode.label}`}
                    >
                      <DomainSymbol
                        kind={item.entryNode.kind}
                        color={color()}
                        size={12.5}
                      />
                      <div class="min-w-0 flex-1">
                        <div class="truncate font-medium text-[var(--vscode-fg-bright)]">
                          {item.entryNode.label}
                        </div>
                        <div class="truncate text-[10px] text-[var(--vscode-fg-muted)]">
                          {item.entryNode.subkind ?? item.entryNode.crate_name}
                          <Show when={item.via}>
                            {(v) => ` · via ${v().split("::").pop()}`}
                          </Show>
                        </div>
                      </div>
                      <Show when={item.entryNode.diff}>
                        {(d) => (
                          <span
                            class="shrink-0 rounded px-1 text-[9.5px] font-bold"
                            style={{
                              color:
                                d() === "added"
                                  ? "#73c991"
                                  : d() === "removed"
                                    ? "#f14c4c"
                                    : "#e2c08d",
                            }}
                          >
                            {d() === "added" ? "+" : d() === "removed" ? "−" : "~"}
                          </span>
                        )}
                      </Show>
                      <ArrowRight class="h-3 w-3 shrink-0 opacity-50" />
                    </button>
                  );
                }}
              </For>
            </div>

            <Show when={resolved().directNode}>
              {(dn) => (
                <div class="border-t border-[var(--vscode-border)] p-1">
                  <button
                    type="button"
                    onClick={() => jumpToFlow(dn().id)}
                    class="flex w-full items-center justify-between gap-2 rounded px-2 py-1 font-mono text-[10.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
                  >
                    <span class="truncate">
                      Focus directly on {dn().label.split("::").pop()}
                    </span>
                    <ArrowRight class="h-3 w-3 shrink-0" />
                  </button>
                </div>
              )}
            </Show>
          </div>
        </Show>
      </div>
    </Show>
  );
}
