import type { FlowDiffStatus, FlowEdge, FlowNode } from "./api";
import type { FlowIndex } from "./flow-slicer";

export interface FlowPath {
  id: string;
  nodes: FlowNode[];
  edges: FlowEdge[];
  hasAsync: boolean;
  diffStatuses: FlowDiffStatus[];
}

export interface MultiPathResult {
  waypoints: FlowNode[];
  reversed: boolean;
  paths: FlowPath[];
  truncated: boolean;
}

/**
 * Find all simple directed paths connecting an ordered list of Shift+Clicked waypoints
 * (e.g. [A, B] or [A, B, C]). If [A, B] has no path forward, automatically checks B -> A
 * so clicking downstream-then-upstream still works seamlessly.
 */
export function findAllPathsBetweenWaypoints(
  index: FlowIndex,
  waypointIds: string[],
  opts?: {
    maxPaths?: number;
    maxDepthPerLeg?: number;
    showAsync?: boolean;
    diffViewMode?: "before" | "changed" | "after";
  },
): MultiPathResult {
  const maxPaths = opts?.maxPaths ?? 16;
  const maxDepth = opts?.maxDepthPerLeg ?? 12;
  const allowAsync = opts?.showAsync ?? true;
  const diffMode = opts?.diffViewMode ?? "changed";
  const edgeOk = (e: FlowEdge) =>
    (allowAsync || !e.async_edge) &&
    !(diffMode === "before" && e.diff === "added") &&
    !(diffMode === "after" && e.diff === "removed");
  const nodeOk = (n: FlowNode | undefined) =>
    !!n &&
    !(diffMode === "before" && n.diff === "added") &&
    !(diffMode === "after" && n.diff === "removed");

  const waypoints = waypointIds
    .map((id) => index.nodeById.get(id))
    .filter((n): n is FlowNode => !!n);

  if (waypoints.length < 2) {
    return { waypoints, reversed: false, paths: [], truncated: false };
  }

  const runOrdered = (ids: string[]): { paths: FlowPath[]; truncated: boolean } => {
    let truncated = false;

    const findLegPaths = (
      startId: string,
      endId: string,
      maxLegPaths: number,
    ): Array<{ nodeIds: string[]; edges: FlowEdge[] }> => {
      const results: Array<{ nodeIds: string[]; edges: FlowEdge[] }> = [];
      const visited = new Set<string>([startId]);
      const pathNodes: string[] = [startId];
      const pathEdges: FlowEdge[] = [];

      const dfs = (curId: string, depth: number, allowedEntityEvents?: Set<string>) => {
        if (results.length >= maxLegPaths) {
          truncated = true;
          return;
        }
        if (curId === endId && pathEdges.length > 0) {
          results.push({
            nodeIds: pathNodes.slice(),
            edges: pathEdges.slice(),
          });
          return;
        }
        if (depth >= maxDepth) return;

        const fromNode = index.nodeById.get(curId);
        const outs = index.outEdges.get(curId) ?? [];
        for (const e of outs) {
          if (visited.has(e.to)) continue;
          if (!edgeOk(e) || !nodeOk(index.nodeById.get(e.to))) continue;
          // Respect Entity command -> PublicEvent event matching so we don't fabricate impossible paths
          if (
            fromNode?.kind === "entity" &&
            e.kind === "emits" &&
            allowedEntityEvents &&
            allowedEntityEvents.size > 0
          ) {
            const evs = e.emits_events ?? [];
            if (evs.length > 0 && !evs.some((ev) => allowedEntityEvents.has(ev))) {
              continue;
            }
          }
          // If arriving at an Entity via a read-only Query, don't emit PublicEvents
          if (
            fromNode?.kind === "entity" &&
            e.kind === "emits" &&
            pathEdges.length > 0 &&
            pathEdges[pathEdges.length - 1].kind === "queries"
          ) {
            continue;
          }

          visited.add(e.to);
          pathNodes.push(e.to);
          pathEdges.push(e);

          const nextAllowed =
            e.kind === "mutates" && e.emits_events?.length
              ? new Set(e.emits_events)
              : undefined;

          dfs(e.to, depth + 1, nextAllowed);

          pathEdges.pop();
          pathNodes.pop();
          visited.delete(e.to);
          if (results.length >= maxLegPaths) {
            truncated = true;
            return;
          }
        }
      };

      dfs(startId, 0);
      results.sort((a, b) => a.edges.length - b.edges.length);
      return results;
    };

    // Combine legs [w0->w1], [w1->w2], ...
    let combined: Array<{ nodeIds: string[]; edges: FlowEdge[] }> = [
      { nodeIds: [ids[0]], edges: [] },
    ];

    for (let leg = 0; leg < ids.length - 1; leg++) {
      const legPaths = findLegPaths(ids[leg], ids[leg + 1], maxPaths * 2);
      if (legPaths.length === 0) {
        return { paths: [], truncated };
      }
      const nextCombined: Array<{ nodeIds: string[]; edges: FlowEdge[] }> = [];
      for (const prefix of combined) {
        const prefixSet = new Set(prefix.nodeIds);
        for (const lp of legPaths) {
          // Avoid duplicating interior nodes across legs
          const tailNodes = lp.nodeIds.slice(1);
          if (tailNodes.some((nid) => prefixSet.has(nid))) continue;
          nextCombined.push({
            nodeIds: [...prefix.nodeIds, ...tailNodes],
            edges: [...prefix.edges, ...lp.edges],
          });
          if (nextCombined.length >= maxPaths * 2) {
            truncated = true;
            break;
          }
        }
        if (nextCombined.length >= maxPaths * 2) break;
      }
      combined = nextCombined;
      if (combined.length === 0) return { paths: [], truncated };
    }

    combined.sort((a, b) => a.edges.length - b.edges.length);
    if (combined.length > maxPaths) {
      combined = combined.slice(0, maxPaths);
      truncated = true;
    }

    const paths: FlowPath[] = combined.map((c, idx) => {
      const nodes = c.nodeIds
        .map((id) => index.nodeById.get(id)!)
        .filter(Boolean);
      const diffSet = new Set<FlowDiffStatus>();
      for (const n of nodes) if (n.diff) diffSet.add(n.diff);
      for (const e of c.edges) if (e.diff) diffSet.add(e.diff);
      return {
        id: `path-${idx}`,
        nodes,
        edges: c.edges,
        hasAsync: c.edges.some((e) => e.async_edge),
        diffStatuses: Array.from(diffSet),
      };
    });

    return { paths, truncated };
  };

  const fwd = runOrdered(waypoints.map((w) => w.id));
  if (fwd.paths.length > 0 || waypoints.length > 2) {
    return {
      waypoints,
      reversed: false,
      paths: fwd.paths,
      truncated: fwd.truncated,
    };
  }

  // Fallback for 2 waypoints: try reverse direction (B -> A)
  const revWaypoints = [...waypoints].reverse();
  const rev = runOrdered(revWaypoints.map((w) => w.id));
  if (rev.paths.length > 0) {
    return {
      waypoints: revWaypoints,
      reversed: true,
      paths: rev.paths,
      truncated: rev.truncated,
    };
  }

  return { waypoints, reversed: false, paths: [], truncated: false };
}

export interface EdgeStepDetail {
  title: string;
  lines: string[];
  sourceRelPath?: string;
}

export interface AsyncContinuationHop {
  edge: FlowEdge;
  target: FlowNode;
  downstream: Array<{ edge: FlowEdge; target: FlowNode }>;
}

/**
 * Collect the async delivery & worker continuation downstream of an async edge
 * (`Entity -> PublicEvent`, `PublicEvent -> Job/Subscription`, or `Service/Effect -> Job`).
 */
export function collectAsyncContinuation(
  index: FlowIndex,
  edge: FlowEdge,
  toNode: FlowNode,
  diffViewMode?: "before" | "changed" | "after",
): AsyncContinuationHop[] {
  if (!edge.async_edge) return [];
  const diffMode = diffViewMode ?? "changed";
  const edgeOk = (e: FlowEdge) =>
    !(diffMode === "before" && e.diff === "added") &&
    !(diffMode === "after" && e.diff === "removed");
  const nodeOk = (n: FlowNode | undefined): n is FlowNode =>
    !!n &&
    !(diffMode === "before" && n.diff === "added") &&
    !(diffMode === "after" && n.diff === "removed");

  const hops: AsyncContinuationHop[] = [];
  const outs = index.outEdges.get(toNode.id) ?? [];

  for (const outEdge of outs) {
    if (!edgeOk(outEdge)) continue;
    const tgt = index.nodeById.get(outEdge.to);
    if (!nodeOk(tgt)) continue;

    // For a PublicEvent, follow every consumer (Job / Subscription) + 1 hop of what that consumer executes
    // For a Job, follow its direct calls / mutations / IO / spawned child jobs
    const downstream: Array<{ edge: FlowEdge; target: FlowNode }> = [];
    if (toNode.kind === "public_event" || tgt.kind === "job") {
      for (const nextE of index.outEdges.get(tgt.id) ?? []) {
        if (!edgeOk(nextE)) continue;
        const nextNode = index.nodeById.get(nextE.to);
        if (!nodeOk(nextNode)) continue;
        downstream.push({ edge: nextE, target: nextNode });
        if (downstream.length >= 6) break;
      }
    }

    hops.push({ edge: outEdge, target: tgt, downstream });
    if (hops.length >= 10) break;
  }

  return hops;
}

/**
 * Extract the exact concise `.spec` lines explaining how a single edge `fromNode -> toNode`
 * executes step-by-step (stages, authz, op calls, entity emits, outbox triggers).
 */
export function extractEdgeSteps(
  edge: FlowEdge,
  fromNode: FlowNode,
  toNode: FlowNode,
  fromSpec: string | null,
  toSpec: string | null,
): EdgeStepDetail[] {
  const sections: EdgeStepDetail[] = [];

  // 1. Ingress -> Effect / Service / Entity
  if (
    fromSpec &&
    (fromNode.kind === "gql_mutation" ||
      fromNode.kind === "gql_query" ||
      fromNode.kind === "gql_subscription" ||
      fromNode.kind === "http_route")
  ) {
    const block = extractTopBlock(fromSpec, (line) => {
      const t = line.trim();
      return (
        !line.startsWith(" ") &&
        (t.includes(` ${fromNode.label}(`) ||
          t.includes(` ${fromNode.label}:`) ||
          t.startsWith(`http_route ${fromNode.label}`))
      );
    });
    if (block.length > 0) {
      sections.push({
        title: "Ingress Dispatch",
        lines: block.slice(0, 6),
        sourceRelPath: fromNode.spec_path,
      });
    }
  }

  // 2. Effect / Job -> Service / Entity / IO / Job
  if (fromSpec && (fromNode.kind === "effect" || fromNode.kind === "job")) {
    const lines = fromSpec.split("\n");
    const targetNeedle = extractTargetMethodNeedle(toNode, edge);
    const stageLines: string[] = [];
    let curStage = "";
    let inStages = false;
    for (const raw of lines) {
      const t = raw.trim();
      if (raw.startsWith("stages:")) {
        inStages = true;
        continue;
      }
      if (!raw.startsWith(" ") && t.length > 0) {
        inStages = false;
      }
      if (!inStages) continue;
      if (t.startsWith("stage [")) {
        curStage = t;
      } else if (
        t.startsWith("-> [") &&
        matchesTarget(t, toNode, edge, targetNeedle)
      ) {
        if (curStage && !stageLines.includes(curStage)) stageLines.push(curStage);
        stageLines.push(`  ${t}`);
      }
    }
    if (stageLines.length > 0) {
      sections.push({
        title: "Execution Stage",
        lines: stageLines.slice(0, 6),
        sourceRelPath: fromNode.spec_path,
      });
    }

    // Matching lines inside `run:`
    const runLines: string[] = [];
    let inRun = false;
    for (const raw of lines) {
      const t = raw.trim();
      if (raw.startsWith("run:")) {
        inRun = true;
        continue;
      }
      if (!raw.startsWith(" ") && t.length > 0) inRun = false;
      if (!inRun || !t) continue;
      if (
        (targetNeedle && t.includes(targetNeedle)) ||
        t.includes(toNode.label.split("::").pop() ?? "")
      ) {
        runLines.push(t);
      }
    }
    if (runLines.length > 0) {
      sections.push({
        title: "Run Step",
        lines: runLines.slice(0, 5),
        sourceRelPath: fromNode.spec_path,
      });
    }
  }

  // 3. ServiceOp -> ServiceOp / Entity / Ledger / Job
  if (fromSpec && fromNode.kind === "service_op") {
    const opName = fromNode.label.split("::").pop() ?? "";
    const opBlock = extractTopBlock(fromSpec, (line) => {
      if (line.startsWith(" ")) return false;
      const t = line.trim();
      return t.startsWith(`op ${opName}(`) || t.startsWith(`query ${opName}(`);
    });
    if (opBlock.length > 0) {
      const targetNeedle = extractTargetMethodNeedle(toNode, edge);
      const picked: string[] = [opBlock[0].trim()];
      for (const raw of opBlock.slice(1)) {
        const t = raw.trim();
        if (
          t.startsWith("scope:") ||
          t.startsWith("rejects:") ||
          (targetNeedle && t.includes(targetNeedle)) ||
          t.includes(toNode.label.split("::").pop() ?? "")
        ) {
          picked.push(`  ${t}`);
        }
      }
      sections.push({
        title: `Service Op · ${opName}`,
        lines: picked.slice(0, 7),
        sourceRelPath: fromNode.spec_path,
      });
    }
  }

  // 4. Entity -> PublicEvent
  if (edge.kind === "emits") {
    const evVariants = edge.emits_events ?? [];
    if (fromSpec && evVariants.length > 0) {
      const emitLines = fromSpec
        .split("\n")
        .map((l) => l.trim())
        .filter(
          (t) =>
            (t.startsWith("emit ") || t.startsWith("emits ")) &&
            evVariants.some((v) => t.includes(v)),
        );
      if (emitLines.length > 0) {
        sections.push({
          title: "Entity Emit",
          lines: emitLines.slice(0, 4),
          sourceRelPath: fromNode.spec_path,
        });
      }
    }
    if (toSpec) {
      const evBlock = extractTopBlock(
        toSpec,
        (l) => !l.startsWith(" ") && l.trim() === `event ${toNode.label}:`,
      );
      if (evBlock.length > 0) {
        sections.push({
          title: "Public Event Contract",
          lines: evBlock.slice(0, 7),
          sourceRelPath: toNode.spec_path,
        });
      }
    }
  }

  // 5. PublicEvent -> Job / GqlSubscription AND Spawns -> Job runtime contract
  if ((edge.kind === "consumes" || edge.kind === "spawns") && toSpec) {
    if (toNode.kind === "job") {
      const lines = toSpec.split("\n");
      const metaLines: string[] = [];
      for (const raw of lines) {
        const t = raw.trim();
        if (!raw.startsWith(" ") && t && !t.startsWith("#") && metaLines.length === 0) {
          metaLines.push(t);
        } else if (t.startsWith("host:") || t.startsWith("sig:")) {
          metaLines.push(t);
        }
      }
      if (metaLines.length > 0) {
        sections.push({
          title: `Worker Runtime · ${toNode.subkind ?? "job"}`,
          lines: metaLines.slice(0, 4),
          sourceRelPath: toNode.spec_path,
        });
      }

      const trigBlock = extractTopBlock(
        toSpec,
        (l) => !l.startsWith(" ") && l.trim().startsWith("trigger "),
      );
      if (trigBlock.length > 0) {
        sections.push({
          title: "Outbox Trigger",
          lines: trigBlock.slice(0, 8),
          sourceRelPath: toNode.spec_path,
        });
      }

      const stagesBlock = extractTopBlock(
        toSpec,
        (l) => !l.startsWith(" ") && l.trim() === "stages:",
      );
      if (stagesBlock.length > 1) {
        sections.push({
          title: "Worker Stages",
          lines: stagesBlock.slice(1, 9),
          sourceRelPath: toNode.spec_path,
        });
      }
    } else if (toNode.kind === "gql_subscription") {
      const subBlock = extractTopBlock(
        toSpec,
        (l) =>
          !l.startsWith(" ") &&
          l.trim().startsWith(`gql_subscription ${toNode.label}(`),
      );
      if (subBlock.length > 0) {
        sections.push({
          title: "GraphQL Subscription",
          lines: subBlock.slice(0, 5),
          sourceRelPath: toNode.spec_path,
        });
      }
    }
  }

  return sections;
}

function extractTopBlock(
  spec: string,
  matchStart: (line: string) => boolean,
): string[] {
  const lines = spec.split("\n");
  const out: string[] = [];
  let active = false;
  for (const raw of lines) {
    if (!active) {
      if (matchStart(raw)) {
        active = true;
        out.push(raw);
      }
    } else {
      if (!raw.startsWith(" ") && raw.trim().length > 0) break;
      if (raw.trim().length > 0) out.push(raw);
    }
  }
  return out;
}

function extractTargetMethodNeedle(toNode: FlowNode, edge: FlowEdge): string {
  if (edge.label) {
    const clean = edge.label
      .replace(/^on\s+/, "")
      .replace(/\(\)$/, "")
      .split(",")[0]
      .trim();
    if (clean && clean !== "tx" && clean !== "io" && clean !== "posts" && clean !== "spawns") {
      return clean;
    }
  }
  const tail = toNode.label.split("::").pop() ?? toNode.label;
  return tail;
}

function matchesTarget(
  line: string,
  toNode: FlowNode,
  edge: FlowEdge,
  needle: string,
): boolean {
  if (line.includes(toNode.label)) return true;
  const tail = toNode.label.split("::").pop();
  if (tail && line.includes(tail)) return true;
  if (needle && line.includes(needle)) return true;
  if (edge.kind === "external_io" && line.includes("[io]")) return true;
  return false;
}
