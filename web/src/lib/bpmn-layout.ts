import type { FlowEdge, FlowNode } from "./api";

export type BpmnShape =
  | "start_event"
  | "message_event"
  | "end_event"
  | "data_store"
  | "task";

export interface BpmnLane {
  key: string;
  label: string;
  layer: string;
  y: number;
  height: number;
}

export interface BpmnNodeLayout {
  node: FlowNode;
  shape: BpmnShape;
  laneKey: string;
  col: number;
  x: number;
  y: number;
  w: number;
  h: number;
  titleLine: string;
  subtitleLine?: string;
}

export interface BpmnEdgeLayout {
  edge: FlowEdge;
  path: string;
  labelX: number;
  labelY: number;
  crossLane: boolean;
}

export interface BpmnLayoutResult {
  lanes: BpmnLane[];
  nodes: BpmnNodeLayout[];
  edges: BpmnEdgeLayout[];
  width: number;
  height: number;
  laneHeaderWidth: number;
}

const READ_OP_PREFIXES = [
  "find_",
  "maybe_find_",
  "maybe_",
  "list_",
  "get_",
  "has_",
  "is_",
  "assert_",
  "verify_",
  "check_",
  "count_",
  "load_",
  "read_",
  "lookup_",
  "resolve_",
  "today",
  "now",
];

/**
 * In BPMN mode (when `showReads` is false), hide pure read-only lookup ServiceOps
 * (`find_by_id`, `find_active_customer`, `list_all_*`, etc.) so the diagram reads
 * like a crisp business process flow rather than a noisy call graph.
 */
export function filterBpmnPlumbing(
  nodes: FlowNode[],
  edges: FlowEdge[],
  rootId: string,
  showReads: boolean,
): { nodes: FlowNode[]; edges: FlowEdge[] } {
  if (showReads) return { nodes, edges };

  const outMap = new Map<string, FlowEdge[]>();
  const inMap = new Map<string, FlowEdge[]>();
  for (const e of edges) {
    (outMap.get(e.from) ?? outMap.set(e.from, []).get(e.from)!).push(e);
    (inMap.get(e.to) ?? inMap.set(e.to, []).get(e.to)!).push(e);
  }

  const hiddenIds = new Set<string>();
  const isPureReadName = (opName: string) =>
    READ_OP_PREFIXES.some((p) => opName === p || opName.startsWith(p));

  // Iteratively prune pure read leaf ServiceOps (so `CreditService::find_all` -> `RepoService::find_all` both prune cleanly)
  let changed = true;
  while (changed) {
    changed = false;
    for (const n of nodes) {
      if (hiddenIds.has(n.id)) continue;
      if (n.id === rootId) continue;
      if (n.diff) continue; // Always keep PR-changed nodes visible!
      if (n.kind !== "service_op") continue;

      const opName = n.label.split("::").pop() ?? n.label;
      if (!isPureReadName(opName)) continue;

      const activeOuts = (outMap.get(n.id) ?? []).filter(
        (e) => !hiddenIds.has(e.to),
      );
      // Keep if it triggers any mutation, ledger posting, spawn, emit, IO, or diff edge
      const hasSideEffect = activeOuts.some(
        (e) =>
          !!e.diff ||
          e.kind === "mutates" ||
          e.kind === "posts_ledger" ||
          e.kind === "spawns" ||
          e.kind === "emits" ||
          e.kind === "external_io" ||
          e.kind === "calls",
      );
      if (hasSideEffect) continue;

      // Also keep if any incoming edge itself was added/removed in a PR diff
      const hasDiffIn = (inMap.get(n.id) ?? []).some((e) => !!e.diff);
      if (hasDiffIn) continue;

      hiddenIds.add(n.id);
      changed = true;
    }
  }

  if (hiddenIds.size === 0) return { nodes, edges };

  const keptNodes = nodes.filter((n) => !hiddenIds.has(n.id));
  const keptSet = new Set(keptNodes.map((n) => n.id));
  const keptEdges = edges.filter((e) => keptSet.has(e.from) && keptSet.has(e.to));
  return { nodes: keptNodes, edges: keptEdges };
}

function shapeForNode(n: FlowNode): BpmnShape {
  switch (n.kind) {
    case "gql_mutation":
    case "gql_query":
    case "http_route":
      return "start_event";
    case "public_event":
      return "message_event";
    case "gql_subscription":
      return "end_event";
    case "entity":
    case "ledger":
      return "data_store";
    default:
      return "task";
  }
}

function laneInfoForNode(n: FlowNode): { key: string; label: string; layer: string } {
  if (
    n.kind === "gql_mutation" ||
    n.kind === "gql_query" ||
    n.kind === "gql_subscription" ||
    n.kind === "http_route"
  ) {
    const srv = n.subkind || n.crate_name || "ingress";
    return { key: `ingress:${srv}`, label: srv, layer: n.layer || "ingress" };
  }
  const c = n.crate_name || "domain";
  const layer = n.layer || (n.kind === "io" ? "adapter" : "domain");
  return { key: `${layer}:${c}`, label: c, layer };
}

function layerRank(layer: string): number {
  switch (layer.toLowerCase()) {
    case "ingress":
      return 0;
    case "app":
      return 1;
    case "domain":
      return 2;
    case "lib":
      return 3;
    case "adapter":
      return 4;
    default:
      return 5;
  }
}

function splitTitle(node: FlowNode): { title: string; subtitle?: string } {
  if (node.kind === "service_op") {
    const idx = node.label.indexOf("::");
    if (idx !== -1) {
      return {
        title: node.label.slice(idx + 2),
        subtitle: node.label.slice(0, idx),
      };
    }
  }
  if (node.kind === "io") {
    const segs = node.label.split("::");
    if (segs.length >= 2) {
      return {
        title: segs.slice(-2).join("::"),
        subtitle: segs.slice(0, -2).join("::") || undefined,
      };
    }
  }
  if (node.kind === "public_event") {
    return { title: node.label, subtitle: node.subkind };
  }
  if (node.kind === "effect") {
    return { title: node.label, subtitle: node.detail };
  }
  if (node.kind === "job") {
    return { title: node.label, subtitle: node.subkind ?? "job" };
  }
  return { title: node.label };
}

function measureNode(node: FlowNode, shape: BpmnShape): {
  w: number;
  h: number;
  title: string;
  subtitle?: string;
} {
  const { title, subtitle } = splitTitle(node);
  const chars = Math.max(
    Math.min(title.length, 32),
    Math.min(subtitle?.length ?? 0, 30) * 0.88,
  );
  if (shape === "start_event" || shape === "message_event" || shape === "end_event") {
    // Circle on left + crisp label beside it
    const w = Math.max(168, Math.min(310, Math.round(chars * 7.2 + 64)));
    return { w, h: 48, title, subtitle };
  }
  if (shape === "data_store") {
    const w = Math.max(168, Math.min(295, Math.round(chars * 7.2 + 38)));
    return { w, h: 58, title, subtitle };
  }
  // Task card
  const w = Math.max(176, Math.min(310, Math.round(chars * 7.2 + 40)));
  const h = subtitle ? 56 : 46;
  return { w, h, title, subtitle };
}

function roundedOrthogonalPath(pts: Array<{ x: number; y: number }>, r = 7): string {
  // Collapse collinear / duplicate points first
  const clean: Array<{ x: number; y: number }> = [];
  for (const p of pts) {
    const prev = clean[clean.length - 1];
    if (prev && Math.abs(prev.x - p.x) < 0.5 && Math.abs(prev.y - p.y) < 0.5) {
      continue;
    }
    if (clean.length >= 2) {
      const a = clean[clean.length - 2];
      const b = clean[clean.length - 1];
      const sameX = Math.abs(a.x - b.x) < 0.5 && Math.abs(b.x - p.x) < 0.5;
      const sameY = Math.abs(a.y - b.y) < 0.5 && Math.abs(b.y - p.y) < 0.5;
      if (sameX || sameY) {
        clean[clean.length - 1] = p;
        continue;
      }
    }
    clean.push(p);
  }
  if (clean.length === 0) return "";
  if (clean.length === 1) return `M ${clean[0].x} ${clean[0].y}`;
  if (clean.length === 2) {
    return `M ${clean[0].x} ${clean[0].y} L ${clean[1].x} ${clean[1].y}`;
  }

  let d = `M ${clean[0].x} ${clean[0].y}`;
  for (let i = 1; i < clean.length - 1; i++) {
    const prev = clean[i - 1];
    const curr = clean[i];
    const next = clean[i + 1];
    const v1x = prev.x - curr.x;
    const v1y = prev.y - curr.y;
    const v2x = next.x - curr.x;
    const v2y = next.y - curr.y;
    const len1 = Math.hypot(v1x, v1y);
    const len2 = Math.hypot(v2x, v2y);
    const rad = Math.min(r, len1 / 2, len2 / 2);
    if (rad < 1) {
      d += ` L ${curr.x} ${curr.y}`;
      continue;
    }
    const p1x = curr.x + (v1x / len1) * rad;
    const p1y = curr.y + (v1y / len1) * rad;
    const p2x = curr.x + (v2x / len2) * rad;
    const p2y = curr.y + (v2y / len2) * rad;
    d += ` L ${p1x} ${p1y} Q ${curr.x} ${curr.y}, ${p2x} ${p2y}`;
  }
  const last = clean[clean.length - 1];
  d += ` L ${last.x} ${last.y}`;
  return d;
}

/**
 * Compute a clean horizontal Swimlane BPMN layout with orthogonal 90° Manhattan connectors.
 */
export function layoutBpmnFlow(
  nodes: FlowNode[],
  edges: FlowEdge[],
): BpmnLayoutResult {
  const LANE_HEADER_W = 152;
  const PAD_LEFT = 36;
  const PAD_RIGHT = 56;
  const PAD_TOP = 24;
  const PAD_BOTTOM = 28;
  const COL_GAP = 122;
  const ROW_GAP = 28;
  const LANE_PAD_Y = 34;

  if (nodes.length === 0) {
    return {
      lanes: [],
      nodes: [],
      edges: [],
      width: 520,
      height: 260,
      laneHeaderWidth: LANE_HEADER_W,
    };
  }

  const nodeIds = new Set(nodes.map((n) => n.id));
  const validEdges = edges.filter((e) => nodeIds.has(e.from) && nodeIds.has(e.to));

  // ── 1. Longest-path topological column assignment (cycle-safe Bellman-Ford) ─
  const colMap = new Map<string, number>();
  for (const n of nodes) colMap.set(n.id, 0);

  const maxIters = Math.min(nodes.length + 1, 24);
  for (let iter = 0; iter < maxIters; iter++) {
    let updated = false;
    for (const e of validEdges) {
      if (e.from === e.to) continue;
      const uCol = colMap.get(e.from) ?? 0;
      const vCol = colMap.get(e.to) ?? 0;
      // Keep cross-lane synchronous handoffs able to flow left-to-right cleanly
      if (vCol < uCol + 1 && uCol + 1 < nodes.length + 2) {
        colMap.set(e.to, uCol + 1);
        updated = true;
      }
    }
    if (!updated) break;
  }

  // Pull pure sources right up to min(child.col) - 1 so upstream callers sit cleanly beside their target
  const outById = new Map<string, FlowEdge[]>();
  const inCount = new Map<string, number>();
  for (const n of nodes) inCount.set(n.id, 0);
  for (const e of validEdges) {
    if (e.from === e.to) continue;
    (outById.get(e.from) ?? outById.set(e.from, []).get(e.from)!).push(e);
    inCount.set(e.to, (inCount.get(e.to) ?? 0) + 1);
  }
  for (const n of nodes) {
    if ((inCount.get(n.id) ?? 0) === 0) {
      const outs = outById.get(n.id) ?? [];
      if (outs.length > 0) {
        const minChildCol = Math.min(...outs.map((e) => colMap.get(e.to) ?? 1));
        if (minChildCol > 1) {
          colMap.set(n.id, minChildCol - 1);
        }
      }
    }
  }

  // Normalize columns to start at 0
  const minCol = Math.min(...Array.from(colMap.values()));
  if (minCol > 0) {
    for (const [id, c] of colMap) colMap.set(id, c - minCol);
  }

  // ── 2. Group into Swimlanes & order lanes cleanly ───────────────────────────
  interface LaneBucket {
    key: string;
    label: string;
    layer: string;
    minCol: number;
    nodes: FlowNode[];
  }
  const laneBuckets = new Map<string, LaneBucket>();
  const nodeLaneKey = new Map<string, string>();

  for (const n of nodes) {
    const info = laneInfoForNode(n);
    nodeLaneKey.set(n.id, info.key);
    const c = colMap.get(n.id) ?? 0;
    const existing = laneBuckets.get(info.key);
    if (existing) {
      existing.nodes.push(n);
      existing.minCol = Math.min(existing.minCol, c);
    } else {
      laneBuckets.set(info.key, {
        key: info.key,
        label: info.label,
        layer: info.layer,
        minCol: c,
        nodes: [n],
      });
    }
  }

  const orderedBuckets = Array.from(laneBuckets.values()).sort((a, b) => {
    const lr = layerRank(a.layer) - layerRank(b.layer);
    if (lr !== 0) return lr;
    if (a.minCol !== b.minCol) return a.minCol - b.minCol;
    return a.label.localeCompare(b.label);
  });

  // ── 3. Measure all nodes & compute column X widths ──────────────────────────
  const measured = new Map<
    string,
    { shape: BpmnShape; w: number; h: number; title: string; subtitle?: string }
  >();
  const colMaxW = new Map<number, number>();
  let maxCol = 0;

  for (const n of nodes) {
    const shape = shapeForNode(n);
    const m = measureNode(n, shape);
    measured.set(n.id, { shape, ...m });
    const c = colMap.get(n.id) ?? 0;
    maxCol = Math.max(maxCol, c);
    colMaxW.set(c, Math.max(colMaxW.get(c) ?? 150, m.w));
  }

  const colX = new Map<number, number>();
  let curX = LANE_HEADER_W + PAD_LEFT;
  for (let c = 0; c <= maxCol; c++) {
    colX.set(c, curX);
    curX += (colMaxW.get(c) ?? 170) + COL_GAP;
  }
  const totalWidth = Math.max(680, curX - COL_GAP + PAD_RIGHT);

  // ── 4. Stack nodes cleanly inside each lane's (lane, col) cells ─────────────
  const lanes: BpmnLane[] = [];
  const positionedNodes: BpmnNodeLayout[] = [];
  const nodePosById = new Map<string, BpmnNodeLayout>();

  let curY = PAD_TOP;
  for (const bucket of orderedBuckets) {
    const byCol = new Map<number, FlowNode[]>();
    for (const n of bucket.nodes) {
      const c = colMap.get(n.id) ?? 0;
      (byCol.get(c) ?? byCol.set(c, []).get(c)!).push(n);
    }

    // Sort nodes within a cell deterministically (diff nodes first, then label)
    let laneContentH = 56;
    const colHeights = new Map<number, number>();
    for (const [c, list] of byCol) {
      list.sort((a, b) => {
        const da = a.diff ? 0 : 1;
        const db = b.diff ? 0 : 1;
        if (da !== db) return da - db;
        return a.label.localeCompare(b.label);
      });
      let h = 0;
      for (let i = 0; i < list.length; i++) {
        h += measured.get(list[i].id)!.h;
        if (i < list.length - 1) h += ROW_GAP;
      }
      colHeights.set(c, h);
      laneContentH = Math.max(laneContentH, h);
    }

    const laneH = Math.max(96, laneContentH + LANE_PAD_Y * 2);
    lanes.push({
      key: bucket.key,
      label: bucket.label,
      layer: bucket.layer,
      y: curY,
      height: laneH,
    });

    for (const [c, list] of byCol) {
      const colH = colHeights.get(c) ?? 56;
      let y = curY + Math.round((laneH - colH) / 2);
      const cellX = colX.get(c) ?? LANE_HEADER_W + PAD_LEFT;
      const cellW = colMaxW.get(c) ?? 170;
      for (const n of list) {
        const m = measured.get(n.id)!;
        // Center narrower nodes slightly inside their column for tidy vertical alignment
        const x = cellX + Math.round((cellW - m.w) / 2);
        const layout: BpmnNodeLayout = {
          node: n,
          shape: m.shape,
          laneKey: bucket.key,
          col: c,
          x,
          y,
          w: m.w,
          h: m.h,
          titleLine: m.title,
          subtitleLine: m.subtitle,
        };
        positionedNodes.push(layout);
        nodePosById.set(n.id, layout);
        y += m.h + ROW_GAP;
      }
    }

    curY += laneH;
  }

  const totalHeight = Math.max(300, curY + PAD_BOTTOM);

  // ── 5. Orthogonal 90° Manhattan Edge Routing with staggered channels ────────
  // Group parallel edges between the same (from, to) pair so diff edges never overlap!
  const pairGroups = new Map<string, FlowEdge[]>();
  for (const e of validEdges) {
    const k = `${e.from}::${e.to}`;
    (pairGroups.get(k) ?? pairGroups.set(k, []).get(k)!).push(e);
  }

  // Track vertical channel usage per column gap so crossing vertical segments separate cleanly
  const gutterCounter = new Map<number, number>();
  const positionedEdges: BpmnEdgeLayout[] = [];

  for (const group of pairGroups.values()) {
    for (let pIdx = 0; pIdx < group.length; pIdx++) {
      const e = group[pIdx];
      const u = nodePosById.get(e.from);
      const v = nodePosById.get(e.to);
      if (!u || !v) continue;

      const crossLane = u.laneKey !== v.laneKey;
      const parallelOffset = (pIdx - (group.length - 1) / 2) * 18;

      // Anchor points
      const uRightX = u.x + u.w;
      const uCenterX = u.x + u.w / 2;
      const uMidY = u.y + u.h / 2 + parallelOffset;
      const vLeftX = v.x;
      const vCenterX = v.x + v.w / 2;
      const vMidY = v.y + v.h / 2 + parallelOffset;

      let pts: Array<{ x: number; y: number }>;
      let labelX: number;
      let labelY: number;

      if (u.col < v.col) {
        // Standard forward left-to-right orthogonal elbow
        const gapKey = u.col * 100 + (crossLane ? 1 : 0);
        const slot = gutterCounter.get(gapKey) ?? 0;
        gutterCounter.set(gapKey, slot + 1);
        const jitter = ((slot % 5) - 2) * 8;
        const baseMidX =
          u.col + 1 === v.col
            ? (uRightX + vLeftX) / 2 + jitter
            : uRightX + COL_GAP * 0.45 + jitter;

        if (Math.abs(uMidY - vMidY) < 2 && u.col + 1 === v.col) {
          pts = [
            { x: uRightX, y: uMidY },
            { x: vLeftX, y: vMidY },
          ];
          labelX = (uRightX + vLeftX) / 2;
          labelY = uMidY - 11;
        } else if (v.col > u.col + 1 && !crossLane && Math.abs(uMidY - vMidY) < 12) {
          // Long horizontal jump in the same lane: route cleanly along lane top corridor with generous clearance
          const lane = lanes.find((l) => l.key === u.laneKey);
          const corridorY = lane
            ? lane.y + 12 + pIdx * 16 + (slot % 2) * 5
            : uMidY - 40 - pIdx * 16;
          const exitX = uRightX + 26 + pIdx * 10;
          const entryX = vLeftX - 28 - pIdx * 10;
          pts = [
            { x: uRightX, y: uMidY },
            { x: exitX, y: uMidY },
            { x: exitX, y: corridorY },
            { x: entryX, y: corridorY },
            { x: entryX, y: vMidY },
            { x: vLeftX, y: vMidY },
          ];
          // Stagger parallel edge labels horizontally so diff +/- labels never overlap
          const span = entryX - exitX;
          const frac =
            group.length > 1 ? 0.34 + (pIdx / (group.length - 1)) * 0.32 : 0.5;
          labelX = exitX + span * frac;
          labelY = corridorY - 9;
        } else {
          pts = [
            { x: uRightX, y: uMidY },
            { x: baseMidX, y: uMidY },
            { x: baseMidX, y: vMidY },
            { x: vLeftX, y: vMidY },
          ];
          // Place label cleanly away from node borders & +N expand chips
          const horizEntry = Math.abs(vLeftX - baseMidX);
          const horizExit = Math.abs(baseMidX - uRightX);
          const vertDrop = Math.abs(vMidY - uMidY);
          if (horizEntry >= 72) {
            labelX = baseMidX + (vLeftX - baseMidX) * 0.44;
            labelY = vMidY - 11;
          } else if (horizExit >= 72) {
            labelX = uRightX + (baseMidX - uRightX) * 0.56;
            labelY = uMidY - 11;
          } else if (vertDrop >= 46) {
            labelX = baseMidX;
            labelY = (uMidY + vMidY) / 2;
          } else {
            labelX = (uRightX + vLeftX) / 2;
            labelY = Math.min(uMidY, vMidY) - 11;
          }
        }
      } else if (u.col === v.col) {
        // Pure vertical same-column handoff (classic BPMN cross-lane vertical arrow!)
        const goingDown = v.y > u.y;
        const x = uCenterX + parallelOffset;
        const y1 = goingDown ? u.y + u.h : u.y;
        const y2 = goingDown ? v.y : v.y + v.h;
        pts = [
          { x, y: y1 },
          { x, y: y2 },
        ];
        labelX = x + 6;
        labelY = (y1 + y2) / 2;
      } else {
        // Back-edge (cycle): route via bottom corridor
        const dropY = Math.max(u.y + u.h, v.y + v.h) + 18 + pIdx * 10;
        pts = [
          { x: uRightX, y: uMidY },
          { x: uRightX + 16, y: uMidY },
          { x: uRightX + 16, y: dropY },
          { x: vLeftX - 16, y: dropY },
          { x: vLeftX - 16, y: vMidY },
          { x: vLeftX, y: vMidY },
        ];
        labelX = (uRightX + vLeftX) / 2;
        labelY = dropY - 6;
      }

      positionedEdges.push({
        edge: e,
        path: roundedOrthogonalPath(pts, 7),
        labelX,
        labelY,
        crossLane,
      });
    }
  }

  return {
    lanes,
    nodes: positionedNodes,
    edges: positionedEdges,
    width: totalWidth,
    height: totalHeight,
    laneHeaderWidth: LANE_HEADER_W,
  };
}
