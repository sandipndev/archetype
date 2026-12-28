import type { FlowEdge, FlowGraph, FlowNode, ProcessPlan } from "./api";

export interface FlowIndex {
  graph: FlowGraph;
  nodeById: Map<string, FlowNode>;
  outEdges: Map<string, FlowEdge[]>;
  inEdges: Map<string, FlowEdge[]>;
  planById: Map<string, ProcessPlan>;
}

/** Map a File Explorer `.spec` path to its corresponding Flow Explorer root node ID, if applicable. */
export function inferFlowNodeIdFromSpecPath(relPath: string): string | null {
  if (relPath === "jobs/_plans.spec") return "plan:EodPlan";
  const parts = relPath.split("/");
  if (parts.length < 3) return null;
  const [pillar, crateName, file] = parts;
  if (!file.endsWith(".spec") || file.startsWith("_")) return null;
  const stem = file.slice(0, -".spec".length);
  if (pillar === "entities") return `entity:${crateName}::${stem}`;
  if (pillar === "effects") return `effect:${crateName}::${stem}`;
  if (pillar === "jobs") return `job:${crateName}::${stem}`;
  return null;
}

export function buildFlowIndex(graph: FlowGraph): FlowIndex {
  const nodeById = new Map<string, FlowNode>();
  const outEdges = new Map<string, FlowEdge[]>();
  const inEdges = new Map<string, FlowEdge[]>();
  const planById = new Map<string, ProcessPlan>();

  for (const n of graph.nodes) {
    nodeById.set(n.id, n);
  }
  for (const p of graph.plans) {
    planById.set(p.id, p);
  }
  for (const e of graph.edges) {
    let out = outEdges.get(e.from);
    if (!out) {
      out = [];
      outEdges.set(e.from, out);
    }
    out.push(e);

    let inc = inEdges.get(e.to);
    if (!inc) {
      inc = [];
      inEdges.set(e.to, inc);
    }
    inc.push(e);
  }

  return { graph, nodeById, outEdges, inEdges, planById };
}

export type FlowDiffViewMode = "before" | "changed" | "after";

export interface SliceOptions {
  rootId: string;
  showAsync: boolean;
  showLedgerAndIo: boolean;
  showQueries: boolean;
  diffViewMode?: FlowDiffViewMode;
  expandedDownstream: Set<string>;
  expandedUpstream: Set<string>;
  maxNodes?: number;
}

export interface SlicedFlow {
  rootId: string;
  nodes: FlowNode[];
  edges: FlowEdge[];
  hiddenDownstream: Map<string, number>;
  hiddenUpstream: Map<string, number>;
}

function edgeKey(e: FlowEdge): string {
  return `${e.from}|${e.to}|${e.kind}|${e.label ?? ""}|${e.diff ?? ""}`;
}

function isLedgerOrIo(node: FlowNode): boolean {
  return node.kind === "ledger" || node.kind === "io";
}

function isIngress(node: FlowNode): boolean {
  return (
    node.kind === "gql_mutation" ||
    node.kind === "gql_query" ||
    node.kind === "gql_subscription" ||
    node.kind === "http_route"
  );
}

/**
 * Extract a clean, readable end-to-end execution subgraph around `rootId` with
 * surgical Entity-command -> PublicEvent filtering and on-demand `+N` expansion.
 */
export function sliceFlowGraph(idx: FlowIndex, opts: SliceOptions): SlicedFlow {
  const root = idx.nodeById.get(opts.rootId);
  if (!root) {
    return {
      rootId: opts.rootId,
      nodes: [],
      edges: [],
      hiddenDownstream: new Map(),
      hiddenUpstream: new Map(),
    };
  }

  const diffMode = opts.diffViewMode ?? "changed";
  const nodeAllowedByDiff = (n: FlowNode): boolean => {
    if (diffMode === "before" && n.diff === "added") return false;
    if (diffMode === "after" && n.diff === "removed") return false;
    return true;
  };
  const edgeAllowedByDiff = (e: FlowEdge): boolean => {
    if (diffMode === "before" && e.diff === "added") return false;
    if (diffMode === "after" && e.diff === "removed") return false;
    return true;
  };

  if (!nodeAllowedByDiff(root)) {
    return {
      rootId: opts.rootId,
      nodes: [],
      edges: [],
      hiddenDownstream: new Map(),
      hiddenUpstream: new Map(),
    };
  }

  const maxNodes = opts.maxNodes ?? 90;
  const visibleNodeIds = new Set<string>([root.id]);
  const visibleEdgeMap = new Map<string, FlowEdge>();

  // Track which entity events were actually emitted along paths reaching an entity,
  // so Entity -> PublicEvent edges only fire for matching commands (e.g. create -> Initialized).
  const entityAllowedEvents = new Map<string, Set<string> | "all">();
  if (root.kind === "entity") {
    entityAllowedEvents.set(root.id, "all");
  }

  const addNode = (id: string): boolean => {
    if (visibleNodeIds.has(id)) return true;
    if (visibleNodeIds.size >= maxNodes) return false;
    if (!idx.nodeById.has(id)) return false;
    visibleNodeIds.add(id);
    return true;
  };

  const addEdge = (e: FlowEdge) => {
    visibleEdgeMap.set(edgeKey(e), e);
  };

  const recordEntityEvents = (entityId: string, events: string[] | undefined) => {
    if (!events || events.length === 0) return;
    const prev = entityAllowedEvents.get(entityId);
    if (prev === "all") return;
    const set = prev ?? new Set<string>();
    for (const ev of events) set.add(ev);
    entityAllowedEvents.set(entityId, set);
  };

  const edgeAllowedDownstream = (
    fromNode: FlowNode,
    e: FlowEdge,
    toNode: FlowNode,
  ): boolean => {
    if (!edgeAllowedByDiff(e) || !nodeAllowedByDiff(toNode)) return false;
    const effectiveDiff = diffMode === "changed" ? e.diff : undefined;
    const effectiveToDiff = diffMode === "changed" ? toNode.diff : undefined;
    if (!opts.showAsync && e.async_edge && !effectiveDiff) return false;
    if (!opts.showLedgerAndIo && isLedgerOrIo(toNode) && !effectiveDiff && !effectiveToDiff) return false;
    if (!opts.showQueries && e.kind === "queries" && fromNode.id !== root.id && !effectiveDiff) {
      return false;
    }
    if (fromNode.kind === "entity" && e.kind === "emits") {
      const allowed = entityAllowedEvents.get(fromNode.id);
      if (!allowed) return false;
      if (allowed !== "all") {
        const edgeEvents = e.emits_events ?? [];
        if (edgeEvents.length > 0 && !edgeEvents.some((ev) => allowed.has(ev))) {
          return false;
        }
      }
    }
    return true;
  };

  // ── 1. Forward traversal helper (reused both from root AND after upstream discovers nodes) ─
  interface FwdItem {
    id: string;
    serviceHopsLeft: number;
    asyncHopsLeft: number;
  }

  const visitedFwd = new Map<string, { s: number; a: number }>();

  const runForwardBfs = (seeds: FwdItem[]) => {
    const fwdQueue: FwdItem[] = [...seeds];
    for (const s of seeds) {
      const prev = visitedFwd.get(s.id);
      visitedFwd.set(s.id, {
        s: Math.max(prev?.s ?? -1, s.serviceHopsLeft),
        a: Math.max(prev?.a ?? -1, s.asyncHopsLeft),
      });
    }

    while (fwdQueue.length > 0 && visibleNodeIds.size < maxNodes) {
      const cur = fwdQueue.shift()!;
      const fromNode = idx.nodeById.get(cur.id);
      if (!fromNode) continue;

      const isExpanded = opts.expandedDownstream.has(cur.id);
      const outs = idx.outEdges.get(cur.id) ?? [];

      for (const e of outs) {
        const toNode = idx.nodeById.get(e.to);
        if (!toNode) continue;
        if (!edgeAllowedDownstream(fromNode, e, toNode)) continue;

        let nextS = cur.serviceHopsLeft;
        let nextA = cur.asyncHopsLeft;
        let shouldFollow = false;

        if (isExpanded) {
          shouldFollow = true;
          nextS = Math.max(nextS, 1);
          nextA = Math.max(nextA, 1);
        } else if (e.kind === "calls") {
          if (
            fromNode.kind === "gql_mutation" ||
            fromNode.kind === "gql_query" ||
            fromNode.kind === "http_route" ||
            fromNode.kind === "effect"
          ) {
            shouldFollow = true;
          } else if (fromNode.kind === "job" || fromNode.kind === "service_op") {
            shouldFollow = cur.serviceHopsLeft > 0;
            nextS = cur.serviceHopsLeft - 1;
          }
        } else if (
          e.kind === "mutates" ||
          e.kind === "queries" ||
          e.kind === "posts_ledger" ||
          e.kind === "external_io"
        ) {
          shouldFollow = true;
        } else if (e.kind === "emits") {
          shouldFollow = cur.asyncHopsLeft > 0 || root.kind === "entity";
        } else if (e.kind === "consumes") {
          shouldFollow = cur.asyncHopsLeft > 0 || root.kind === "public_event";
          nextA = Math.max(0, cur.asyncHopsLeft - 1);
          nextS = Math.min(cur.serviceHopsLeft, 1);
        } else if (e.kind === "spawns") {
          shouldFollow = cur.asyncHopsLeft > 0;
          nextA = Math.max(0, cur.asyncHopsLeft - 1);
          nextS = Math.min(cur.serviceHopsLeft, 1);
        } else if (e.kind === "plan_phase") {
          shouldFollow = true;
          nextS = 0;
          nextA = 0;
        }

        if (!shouldFollow) continue;
        if (!addNode(toNode.id)) continue;
        addEdge(e);

        if (toNode.kind === "entity" && e.kind === "mutates") {
          recordEntityEvents(toNode.id, e.emits_events);
        }

        const prev = visitedFwd.get(toNode.id);
        const shouldEnqueue =
          !prev ||
          nextS > prev.s ||
          nextA > prev.a ||
          (toNode.kind === "entity" && e.kind === "mutates");
        if (shouldEnqueue) {
          visitedFwd.set(toNode.id, {
            s: Math.max(prev?.s ?? -1, nextS),
            a: Math.max(prev?.a ?? -1, nextA),
          });
          fwdQueue.push({
            id: toNode.id,
            serviceHopsLeft: nextS,
            asyncHopsLeft: nextA,
          });
        }
      }
    }
  };

  runForwardBfs([{ id: root.id, serviceHopsLeft: 2, asyncHopsLeft: 1 }]);

  // ── 2. Upstream (reverse) traversal for non-entry roots & subscriptions ────
  const needsUpstream =
    root.kind === "public_event" ||
    root.kind === "job" ||
    root.kind === "effect" ||
    root.kind === "service_op" ||
    root.kind === "entity" ||
    root.kind === "ledger" ||
    root.kind === "io" ||
    root.kind === "gql_subscription" ||
    opts.expandedUpstream.size > 0;

  if (needsUpstream) {
    interface UpItem {
      id: string;
      hopsLeft: number;
      requiredEntityEvents?: Set<string>;
    }

    const initialHops =
      root.kind === "public_event"
        ? 4
        : root.kind === "gql_subscription"
          ? 2
          : root.kind === "job"
            ? 2
            : 2;

    const upQueue: UpItem[] = [{ id: root.id, hopsLeft: initialHops }];
    const visitedUp = new Map<string, number>([[root.id, initialHops]]);

    // Also seed any manually upstream-expanded visible nodes
    for (const expId of opts.expandedUpstream) {
      if (visibleNodeIds.has(expId) && expId !== root.id) {
        upQueue.push({ id: expId, hopsLeft: 2 });
        visitedUp.set(expId, 2);
      }
    }

    while (upQueue.length > 0 && visibleNodeIds.size < maxNodes) {
      const cur = upQueue.shift()!;
      const toNode = idx.nodeById.get(cur.id);
      if (!toNode) continue;

      const isExp = opts.expandedUpstream.has(cur.id);
      const hops = isExp ? Math.max(cur.hopsLeft, 1) : cur.hopsLeft;
      if (hops <= 0) continue;

      const incs = idx.inEdges.get(cur.id) ?? [];
      for (const e of incs) {
        const fromNode = idx.nodeById.get(e.from);
        if (!fromNode) continue;
        if (!edgeAllowedByDiff(e) || !nodeAllowedByDiff(fromNode)) continue;
        const effectiveDiff = diffMode === "changed" ? e.diff : undefined;
        if (!opts.showAsync && e.async_edge && toNode.id !== root.id && !effectiveDiff) continue;
        if (!opts.showQueries && e.kind === "queries" && toNode.id !== root.id && !effectiveDiff) continue;

        // If we stepped upstream from PublicEvent -> Entity with requiredEntityEvents,
        // only include callers that actually emit one of those entity events!
        if (toNode.kind === "entity" && cur.requiredEntityEvents && cur.requiredEntityEvents.size > 0) {
          if (e.kind !== "mutates") continue;
          const emits = e.emits_events ?? [];
          if (emits.length > 0 && !emits.some((ev) => cur.requiredEntityEvents!.has(ev))) {
            continue;
          }
        }

        if (!addNode(fromNode.id)) continue;
        addEdge(e);

        const nextReqEvents =
          toNode.kind === "public_event" && fromNode.kind === "entity" && e.emits_events?.length
            ? new Set(e.emits_events)
            : undefined;

        const nextHops = isIngress(fromNode) ? 0 : hops - 1;
        const prevHops = visitedUp.get(fromNode.id) ?? -1;
        if (nextHops > prevHops || nextReqEvents) {
          visitedUp.set(fromNode.id, Math.max(prevHops, nextHops));
          upQueue.push({
            id: fromNode.id,
            hopsLeft: nextHops,
            requiredEntityEvents: nextReqEvents,
          });
        }
      }
    }
  }

  // ── 2b. Expand any manually expandedDownstream nodes discovered during upstream BFS ───────
  if (opts.expandedDownstream.size > 0) {
    const extraSeeds: FwdItem[] = [];
    for (const expId of opts.expandedDownstream) {
      if (visibleNodeIds.has(expId)) {
        const n = idx.nodeById.get(expId);
        if (n?.kind === "entity") {
          entityAllowedEvents.set(expId, "all");
        }
        extraSeeds.push({ id: expId, serviceHopsLeft: 1, asyncHopsLeft: 1 });
      }
    }
    if (extraSeeds.length > 0) {
      runForwardBfs(extraSeeds);
    }
  }

  // ── 3. Also connect any edges between two already-visible nodes ─────────────
  for (const id of visibleNodeIds) {
    const fromNode = idx.nodeById.get(id)!;
    for (const e of idx.outEdges.get(id) ?? []) {
      if (!visibleNodeIds.has(e.to)) continue;
      if (!edgeAllowedByDiff(e)) continue;
      const toNode = idx.nodeById.get(e.to)!;
      const effectiveDiff = diffMode === "changed" ? e.diff : undefined;
      if (!opts.showAsync && e.async_edge && fromNode.id !== root.id && toNode.id !== root.id && !effectiveDiff) {
        continue;
      }
      if (!opts.showQueries && e.kind === "queries" && fromNode.id !== root.id && !effectiveDiff) {
        continue;
      }
      if (fromNode.kind === "entity" && e.kind === "emits") {
        const allowed = entityAllowedEvents.get(fromNode.id);
        if (allowed && allowed !== "all") {
          const edgeEvents = e.emits_events ?? [];
          if (edgeEvents.length > 0 && !edgeEvents.some((ev) => allowed.has(ev))) {
            continue;
          }
        }
      }
      addEdge(e);
    }
  }

  // ── 4. Compute hidden downstream / upstream counts for `+N` expand chips ────
  const hiddenDownstream = new Map<string, number>();
  const hiddenUpstream = new Map<string, number>();

  for (const id of visibleNodeIds) {
    const node = idx.nodeById.get(id)!;

    const unseenDown = new Set<string>();
    for (const e of idx.outEdges.get(id) ?? []) {
      if (visibleNodeIds.has(e.to)) continue;
      const toNode = idx.nodeById.get(e.to);
      if (!toNode) continue;
      if (!edgeAllowedDownstream(node, e, toNode)) continue;
      unseenDown.add(e.to);
    }
    if (unseenDown.size > 0) hiddenDownstream.set(id, unseenDown.size);

    const unseenUp = new Set<string>();
    for (const e of idx.inEdges.get(id) ?? []) {
      if (visibleNodeIds.has(e.from)) continue;
      const fromNode = idx.nodeById.get(e.from);
      if (!fromNode) continue;
      if (!edgeAllowedByDiff(e) || !nodeAllowedByDiff(fromNode)) continue;
      if (!opts.showAsync && e.async_edge) continue;
      if (!opts.showQueries && e.kind === "queries") continue;
      unseenUp.add(e.from);
    }
    if (unseenUp.size > 0) hiddenUpstream.set(id, unseenUp.size);
  }

  const nodes = Array.from(visibleNodeIds)
    .map((id) => idx.nodeById.get(id)!)
    .filter(Boolean);

  return {
    rootId: opts.rootId,
    nodes,
    edges: Array.from(visibleEdgeMap.values()),
    hiddenDownstream,
    hiddenUpstream,
  };
}
