import {
  createEffect,
  createMemo,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import dagre from "@dagrejs/dagre";
import {
  ArrowRight,
  ChevronRight,
  ExternalLink,
  Maximize2,
  Minimize2,
  Plus,
  Workflow,
  X,
  ZoomIn,
  ZoomOut,
} from "@/components/icons";
import type { FlowEdge, FlowNode, FlowNodeKind, ProcessPlan } from "@/lib/api";
import {
  filterBpmnPlumbing,
  layoutBpmnFlow,
  type BpmnLayoutResult,
} from "@/lib/bpmn-layout";
import {
  sliceFlowGraph,
  type FlowDiffViewMode,
  type FlowIndex,
} from "@/lib/flow-slicer";
import {
  findAllPathsBetweenWaypoints,
  type MultiPathResult,
} from "@/lib/flow-trace";
import { DomainSymbol, DomainSymbolSvg } from "@/components/DomainSymbol";
import { FlowTracePane } from "@/components/FlowTracePane";
import { useWorkbench } from "@/lib/workbench";

export interface FlowCanvasProps {
  index: FlowIndex;
  rootId: string;
  initialSelectedId?: string | null;
  changedSpecPaths?: Set<string> | null;
  onFocusNode: (nodeId: string) => void;
  onOpenSpec: (node: FlowNode) => void;
}

interface NodeStyle {
  badge: string;
  color: string;
  fill: string;
  stroke: string;
  pill?: boolean;
}

function styleForNode(node: FlowNode, isLight: boolean): NodeStyle {
  if (isLight) {
    switch (node.kind) {
      case "gql_mutation":
        return {
          badge: `${node.subkind ?? "gql"} · mutation`,
          color: "#8250df",
          fill: "#faf6ff",
          stroke: "#8250df",
        };
      case "gql_query":
        return {
          badge: `${node.subkind ?? "gql"} · query`,
          color: "#0969da",
          fill: "#f3f8ff",
          stroke: "#0969da",
        };
      case "gql_subscription":
        return {
          badge: `${node.subkind ?? "gql"} · subscription`,
          color: "#0e7a6d",
          fill: "#f2fbf9",
          stroke: "#0e7a6d",
        };
      case "http_route":
        return {
          badge: `${node.subkind ?? "http"} · route`,
          color: "#9a6700",
          fill: "#fffdf2",
          stroke: "#9a6700",
        };
      case "effect":
        return {
          badge: node.detail ? `effect · ${node.detail}` : "effect",
          color: "#9a6700",
          fill: "#fffbf0",
          stroke: "#b07d12",
        };
      case "service_op":
        return {
          badge: `service · ${node.crate_name}`,
          color: "#0969da",
          fill: "#f4f8fe",
          stroke: "#0969da",
        };
      case "entity":
        return {
          badge: `entity · ${node.crate_name}`,
          color: "#0e7a6d",
          fill: "#f2fbf9",
          stroke: "#0e7a6d",
        };
      case "public_event":
        return {
          badge: node.subkind ?? "public event",
          color: "#bc4c00",
          fill: "#fff6f0",
          stroke: "#bc4c00",
          pill: true,
        };
      case "job":
        return {
          badge: `${node.subkind ?? "job"} · ${node.crate_name}`,
          color: "#7c3aed",
          fill: "#f8f5ff",
          stroke: "#7c3aed",
        };
      case "ledger":
        return {
          badge: `ledger · ${node.crate_name}`,
          color: "#1a7f37",
          fill: "#f3fbf5",
          stroke: "#1a7f37",
        };
      case "io":
        return {
          badge: "external io",
          color: "#0550ae",
          fill: "#f3f8ff",
          stroke: "#0550ae",
        };
      case "plan":
        return {
          badge: `plan · ${node.crate_name}`,
          color: "#9a6700",
          fill: "#fffbf0",
          stroke: "#b07d12",
        };
    }
  }
  switch (node.kind) {
    case "gql_mutation":
      return {
        badge: `${node.subkind ?? "gql"} · mutation`,
        color: "#c586c0",
        fill: "#221b23",
        stroke: "#c586c0",
      };
    case "gql_query":
      return {
        badge: `${node.subkind ?? "gql"} · query`,
        color: "#569cd6",
        fill: "#1a2029",
        stroke: "#569cd6",
      };
    case "gql_subscription":
      return {
        badge: `${node.subkind ?? "gql"} · subscription`,
        color: "#4ec9b0",
        fill: "#182321",
        stroke: "#4ec9b0",
      };
    case "http_route":
      return {
        badge: `${node.subkind ?? "http"} · route`,
        color: "#dcdcaa",
        fill: "#23221a",
        stroke: "#dcdcaa",
      };
    case "effect":
      return {
        badge: node.detail ? `effect · ${node.detail}` : "effect",
        color: "#d7ba7d",
        fill: "#221f18",
        stroke: "#d7ba7d",
      };
    case "service_op":
      return {
        badge: `service · ${node.crate_name}`,
        color: "#569cd6",
        fill: "#1a2029",
        stroke: "#569cd6",
      };
    case "entity":
      return {
        badge: `entity · ${node.crate_name}`,
        color: "#4ec9b0",
        fill: "#182422",
        stroke: "#4ec9b0",
      };
    case "public_event":
      return {
        badge: node.subkind ?? "public event",
        color: "#ce9178",
        fill: "#261d1a",
        stroke: "#ce9178",
        pill: true,
      };
    case "job":
      return {
        badge: `${node.subkind ?? "job"} · ${node.crate_name}`,
        color: "#b180d7",
        fill: "#211b27",
        stroke: "#b180d7",
      };
    case "ledger":
      return {
        badge: `ledger · ${node.crate_name}`,
        color: "#6a9955",
        fill: "#1a2218",
        stroke: "#6a9955",
      };
    case "io":
      return {
        badge: "external io",
        color: "#9cdcfe",
        fill: "#182228",
        stroke: "#9cdcfe",
      };
    case "plan":
      return {
        badge: `plan · ${node.crate_name}`,
        color: "#dcdcaa",
        fill: "#23221a",
        stroke: "#dcdcaa",
      };
  }
}

function edgeColor(edge: FlowEdge, isLight: boolean): string {
  if (edge.diff === "added") return isLight ? "#1a7f37" : "#73c991";
  if (edge.diff === "removed") return isLight ? "#cf222e" : "#f14c4c";
  if (isLight) {
    switch (edge.kind) {
      case "emits":
      case "consumes":
        return "#bc4c00";
      case "spawns":
        return "#7c3aed";
      case "mutates":
        return "#0e7a6d";
      case "posts_ledger":
        return "#1a7f37";
      case "external_io":
        return "#0550ae";
      case "plan_phase":
        return "#9a6700";
      default:
        return "#57606a";
    }
  }
  switch (edge.kind) {
    case "emits":
    case "consumes":
      return "#ce9178";
    case "spawns":
      return "#b180d7";
    case "mutates":
      return "#4ec9b0";
    case "posts_ledger":
      return "#6a9955";
    case "external_io":
      return "#9cdcfe";
    case "plan_phase":
      return "#dcdcaa";
    default:
      return "#6e88a8";
  }
}

function diffVisual(
  diff: FlowNode["diff"],
  isLight: boolean,
): {
  letter: string;
  label: string;
  color: string;
  fill?: string;
} | null {
  if (diff === "added") {
    return isLight
      ? { letter: "+", label: "added", color: "#1a7f37", fill: "#ebfaef" }
      : { letter: "+", label: "added", color: "#73c991", fill: "#14241b" };
  }
  if (diff === "removed") {
    return isLight
      ? { letter: "−", label: "removed", color: "#cf222e", fill: "#fff0f0" }
      : { letter: "−", label: "removed", color: "#f14c4c", fill: "#281719" };
  }
  if (diff === "modified") {
    return isLight
      ? { letter: "~", label: "modified", color: "#9a6700" }
      : { letter: "~", label: "modified", color: "#e2c08d" };
  }
  return null;
}

interface PositionedNode {
  node: FlowNode;
  x: number;
  y: number;
  w: number;
  h: number;
  titleLine: string;
  subtitleLine?: string;
}

interface PositionedEdge {
  edge: FlowEdge;
  path: string;
  labelX: number;
  labelY: number;
}

interface LayoutResult {
  nodes: PositionedNode[];
  edges: PositionedEdge[];
  width: number;
  height: number;
}

function buildSplinePath(points: Array<{ x: number; y: number }>): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M ${points[0].x} ${points[0].y}`;
  if (points.length === 2) {
    const [a, b] = points;
    const mx = (a.x + b.x) / 2;
    return `M ${a.x} ${a.y} C ${mx} ${a.y}, ${mx} ${b.y}, ${b.x} ${b.y}`;
  }
  let d = `M ${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const p = points[i];
    const next = points[i + 1];
    const mx = (p.x + next.x) / 2;
    const my = (p.y + next.y) / 2;
    d += ` Q ${p.x} ${p.y}, ${mx} ${my}`;
  }
  const last = points[points.length - 1];
  d += ` L ${last.x} ${last.y}`;
  return d;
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
  return { title: node.label };
}

function middleTruncateNode(text: string, maxLen: number): string {
  if (text.length <= maxLen) return text;
  const tail = Math.max(12, Math.floor(maxLen * 0.54));
  const head = Math.max(6, maxLen - tail - 1);
  return `${text.slice(0, head)}…${text.slice(text.length - tail)}`;
}

function layoutFlowGraph(nodes: FlowNode[], edges: FlowEdge[]): LayoutResult {
  if (nodes.length === 0) {
    return { nodes: [], edges: [], width: 400, height: 240 };
  }

  const g = new dagre.graphlib.Graph({ multigraph: true });
  g.setGraph({
    rankdir: "LR",
    ranksep: 90,
    nodesep: 22,
    edgesep: 16,
    marginx: 28,
    marginy: 24,
  });
  g.setDefaultEdgeLabel(() => ({}));

  const metaById = new Map<
    string,
    { node: FlowNode; w: number; h: number; title: string; subtitle?: string }
  >();

  for (const n of nodes) {
    const { title, subtitle } = splitTitle(n);
    const style = styleForNode(n, false);
    const maxChars = Math.max(
      Math.min(title.length, 40),
      Math.min(subtitle?.length ?? 0, 38) * 0.9,
      Math.min(style.badge.length, 36) * 0.82,
    );
    const w = Math.max(168, Math.min(345, Math.round(maxChars * 7.4 + 34)));
    const h = subtitle ? 58 : 48;
    metaById.set(n.id, { node: n, w, h, title, subtitle });
    g.setNode(n.id, { width: w, height: h });
  }

  const edgeLookup = new Map<string, FlowEdge>();
  for (let i = 0; i < edges.length; i++) {
    const e = edges[i];
    if (!metaById.has(e.from) || !metaById.has(e.to)) continue;
    const key = `${e.from}__${e.to}__${i}`;
    edgeLookup.set(key, e);
    g.setEdge(e.from, e.to, { label: e.label ?? "", width: 50, height: 14 }, key);
  }

  dagre.layout(g);

  const posNodes: PositionedNode[] = [];
  let maxX = 0;
  let maxY = 0;

  for (const id of g.nodes()) {
    const m = metaById.get(id);
    const pos = g.node(id);
    if (!m || !pos) continue;
    const x = pos.x - m.w / 2;
    const y = pos.y - m.h / 2;
    maxX = Math.max(maxX, x + m.w + 48);
    maxY = Math.max(maxY, y + m.h + 44);
    posNodes.push({
      node: m.node,
      x,
      y,
      w: m.w,
      h: m.h,
      titleLine: m.title,
      subtitleLine: m.subtitle,
    });
  }

  const posEdges: PositionedEdge[] = [];
  for (const eObj of g.edges()) {
    const e = eObj.name ? edgeLookup.get(eObj.name) : undefined;
    const dagEdge = g.edge(eObj);
    if (!e || !dagEdge?.points) continue;
    const pts = dagEdge.points as Array<{ x: number; y: number }>;
    const mid = pts[Math.floor(pts.length / 2)] ?? pts[0];
    posEdges.push({
      edge: e,
      path: buildSplinePath(pts),
      labelX: mid.x,
      labelY: mid.y,
    });
  }

  return {
    nodes: posNodes,
    edges: posEdges,
    width: Math.max(480, Math.ceil(maxX)),
    height: Math.max(260, Math.ceil(maxY)),
  };
}

// Dedicated layout for ProcessPlan (`EodPlan`) phase dependency DAG
interface PositionedPhase {
  name: string;
  blocking: boolean;
  targetJobId?: string;
  targetLabel?: string;
  after: string[];
  diff?: FlowNode["diff"];
  x: number;
  y: number;
  w: number;
  h: number;
}

interface PlanLayout {
  phases: PositionedPhase[];
  edges: Array<{ from: string; to: string; path: string }>;
  width: number;
  height: number;
}

function layoutProcessPlan(plan: ProcessPlan): PlanLayout {
  const g = new dagre.graphlib.Graph({ multigraph: true });
  g.setGraph({
    rankdir: "LR",
    ranksep: 68,
    nodesep: 22,
    marginx: 36,
    marginy: 36,
  });
  g.setDefaultEdgeLabel(() => ({}));

  const phaseByName = new Map(plan.phases.map((p) => [p.name, p]));
  const sizeByName = new Map<string, { w: number; h: number }>();

  for (const ph of plan.phases) {
    const shortTarget = ph.target_label?.split("::").pop() ?? "";
    const chars = Math.max(ph.name.length, shortTarget.length * 0.92, 16);
    const w = Math.max(180, Math.min(280, Math.round(chars * 7.4 + 34)));
    const h = ph.target_label ? 56 : 44;
    sizeByName.set(ph.name, { w, h });
    g.setNode(ph.name, { width: w, height: h });
  }

  for (const ph of plan.phases) {
    for (const dep of ph.after) {
      if (phaseByName.has(dep)) {
        g.setEdge(dep, ph.name);
      }
    }
  }

  dagre.layout(g);

  let maxX = 0;
  let maxY = 0;
  const phases: PositionedPhase[] = [];
  for (const ph of plan.phases) {
    const pos = g.node(ph.name);
    const sz = sizeByName.get(ph.name)!;
    if (!pos) continue;
    const x = pos.x - sz.w / 2;
    const y = pos.y - sz.h / 2;
    maxX = Math.max(maxX, x + sz.w + 48);
    maxY = Math.max(maxY, y + sz.h + 44);
    phases.push({
      name: ph.name,
      blocking: ph.blocking,
      targetJobId: ph.target_job_id,
      targetLabel: ph.target_label,
      after: ph.after,
      diff: ph.diff,
      x,
      y,
      w: sz.w,
      h: sz.h,
    });
  }

  const edges: Array<{ from: string; to: string; path: string }> = [];
  for (const eObj of g.edges()) {
    const de = g.edge(eObj);
    if (!de?.points) continue;
    edges.push({
      from: eObj.v,
      to: eObj.w,
      path: buildSplinePath(de.points as Array<{ x: number; y: number }>),
    });
  }

  return {
    phases,
    edges,
    width: Math.max(520, Math.ceil(maxX)),
    height: Math.max(300, Math.ceil(maxY)),
  };
}

function kindShortLabel(kind: FlowNodeKind): string {
  switch (kind) {
    case "gql_mutation":
      return "mutation";
    case "gql_query":
      return "query";
    case "gql_subscription":
      return "subscription";
    case "http_route":
      return "http";
    case "effect":
      return "effect";
    case "service_op":
      return "service";
    case "entity":
      return "entity";
    case "public_event":
      return "event";
    case "job":
      return "job";
    case "ledger":
      return "ledger";
    case "io":
      return "io";
    case "plan":
      return "plan";
  }
}

export function FlowCanvas(props: FlowCanvasProps) {
  const wb = useWorkbench();
  const isLight = () => wb.theme() === "light";

  const [showAsync, setShowAsync] = createSignal(true);
  const [showLedgerAndIo, setShowLedgerAndIo] = createSignal(true);
  const [showQueries, setShowQueries] = createSignal(false);
  const [canvasStyle, setCanvasStyle] = createSignal<"bpmn" | "graph">("bpmn");
  const [diffViewMode, setDiffViewMode] =
    createSignal<FlowDiffViewMode>("changed");
  const isDiffGraph = () => !!props.index.graph.diff_summary;
  const isChangedDiffView = () => isDiffGraph() && diffViewMode() === "changed";
  const isBpmnView = () => !activePlan() && canvasStyle() === "bpmn";
  const [expandedDown, setExpandedDown] = createSignal<Set<string>>(new Set());
  const [expandedUp, setExpandedUp] = createSignal<Set<string>>(new Set());
  const [selectedNodeId, setSelectedNodeId] = createSignal<string | null>(null);
  const [selectedPhaseName, setSelectedPhaseName] = createSignal<string | null>(
    null,
  );
  const [selectedEdge, setSelectedEdge] = createSignal<FlowEdge | null>(null);
  const [savedWaypointsForBack, setSavedWaypointsForBack] = createSignal<string[]>([]);
  const [hoveredEdgeKey, setHoveredEdgeKey] = createSignal<string | null>(null);
  const [shiftWaypoints, setShiftWaypoints] = createSignal<string[]>([]);
  const [activePathIdx, setActivePathIdx] = createSignal(0);
  const [hoveredId, setHoveredId] = createSignal<string | null>(null);
  const [trail, setTrail] = createSignal<string[]>([]);
  const [fullscreen, setFullscreen] = createSignal(false);

  // Pan & Zoom state
  const [scale, setScale] = createSignal(1);
  const [tx, setTx] = createSignal(24);
  const [ty, setTy] = createSignal(24);
  let containerRef: HTMLDivElement | undefined;
  let dragging = false;
  let dragMoved = false;
  let dragStartX = 0;
  let dragStartY = 0;
  let originTx = 0;
  let originTy = 0;

  const activePlan = createMemo<ProcessPlan | null>(() => {
    return props.index.planById.get(props.rootId) ?? null;
  });

  const rootNode = createMemo(() => props.index.nodeById.get(props.rootId));

  // Reset per-root state and maintain breadcrumb trail when rootId changes
  createEffect(() => {
    const rid = props.rootId;
    const initSel = props.initialSelectedId ?? null;
    setExpandedDown(new Set<string>());
    setExpandedUp(new Set<string>());
    setSelectedNodeId(initSel && initSel !== rid ? initSel : null);
    setSelectedPhaseName(null);
    setSelectedEdge(null);
    setShiftWaypoints([]);
    setActivePathIdx(0);
    setHoveredId(null);
    setHoveredEdgeKey(null);
    setTrail((prev) => {
      const existingIdx = prev.indexOf(rid);
      if (existingIdx !== -1) return prev.slice(0, existingIdx + 1);
      if (prev.length === 0) return [rid];
      const next = [...prev, rid];
      return next.length > 7 ? next.slice(next.length - 7) : next;
    });
  });

  const sliced = createMemo(() => {
    if (activePlan()) return null;
    return sliceFlowGraph(props.index, {
      rootId: props.rootId,
      showAsync: showAsync(),
      showLedgerAndIo: showLedgerAndIo(),
      showQueries: showQueries(),
      diffViewMode: isDiffGraph() ? diffViewMode() : undefined,
      expandedDownstream: expandedDown(),
      expandedUpstream: expandedUp(),
    });
  });

  const flowLayout = createMemo<LayoutResult | null>(() => {
    if (isBpmnView()) return null;
    const sl = sliced();
    if (!sl) return null;
    return layoutFlowGraph(sl.nodes, sl.edges);
  });

  const bpmnLayout = createMemo<BpmnLayoutResult | null>(() => {
    if (!isBpmnView()) return null;
    const sl = sliced();
    if (!sl) return null;
    const filtered = filterBpmnPlumbing(
      sl.nodes,
      sl.edges,
      props.rootId,
      showQueries(),
    );
    return layoutBpmnFlow(filtered.nodes, filtered.edges);
  });

  const planLayout = createMemo<PlanLayout | null>(() => {
    const p = activePlan();
    if (!p) return null;
    return layoutProcessPlan(p);
  });

  const canvasBounds = createMemo(() => {
    const pl = planLayout();
    if (pl) return { width: pl.width, height: pl.height };
    const bl = bpmnLayout();
    if (bl) return { width: bl.width, height: bl.height };
    const fl = flowLayout();
    if (fl) return { width: fl.width, height: fl.height };
    return { width: 600, height: 320 };
  });

  const fitView = (minReadableScale = 0.25) => {
    if (!containerRef) return;
    const rect = containerRef.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const b = canvasBounds();
    const padX = 28;
    const padY = 44;
    const rawFit = Math.min(
      (rect.width - padX) / b.width,
      (rect.height - padY) / b.height,
    );
    const fitScale = Math.min(1.05, Math.max(minReadableScale, rawFit));
    setScale(fitScale);
    if (b.width * fitScale > rect.width) {
      // Align cleanly to left edge so swimlane headers & entry point are always visible
      setTx(20);
    } else {
      setTx(Math.round((rect.width - b.width * fitScale) / 2));
    }
    setTy(Math.round((rect.height - b.height * fitScale) / 2));
  };

  const resetZoom100 = () => {
    if (!containerRef) {
      setScale(1);
      setTx(28);
      setTy(28);
      return;
    }
    const rect = containerRef.getBoundingClientRect();
    const b = canvasBounds();
    setScale(1);
    setTx(Math.max(24, Math.round((rect.width - b.width) / 2)));
    setTy(Math.max(24, Math.round((rect.height - b.height) / 2)));
  };

  const zoomAroundCenter = (factor: number) => {
    if (!containerRef) return;
    const rect = containerRef.getBoundingClientRect();
    const cx = rect.width / 2;
    const cy = rect.height / 2;
    const prev = scale();
    const next = Math.min(2.4, Math.max(0.2, prev * factor));
    const ratio = next / prev;
    setScale(next);
    setTx(cx - (cx - tx()) * ratio);
    setTy(cy - (cy - ty()) * ratio);
  };

  // Auto-fit when root, view style, or fullscreen changes
  createEffect(() => {
    const _rid = props.rootId;
    const _fs = fullscreen();
    const _style = canvasStyle();
    void _rid;
    void _fs;
    void _style;
    const minScale = activePlan() ? 0.35 : isBpmnView() ? 0.42 : 0.68;
    requestAnimationFrame(() => fitView(minScale));
  });

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (fullscreen()) setFullscreen(false);
        else {
          setSelectedNodeId(null);
          setSelectedPhaseName(null);
          setSelectedEdge(null);
          setShiftWaypoints([]);
          setHoveredId(null);
          setHoveredEdgeKey(null);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  // Never allow hover highlight to get stuck when layout shifts under the cursor
  createEffect(() => {
    void flowLayout();
    void bpmnLayout();
    setHoveredId(null);
  });

  const edgeIdKey = (e: FlowEdge) =>
    `${e.from}|${e.to}|${e.kind}|${e.label ?? ""}|${e.diff ?? ""}`;

  const multiPathResult = createMemo<MultiPathResult | null>(() => {
    const wps = shiftWaypoints();
    if (wps.length < 2) return null;
    return findAllPathsBetweenWaypoints(props.index, wps, {
      showAsync: showAsync(),
      diffViewMode: isDiffGraph() ? diffViewMode() : undefined,
    });
  });

  createEffect(() => {
    void multiPathResult();
    setActivePathIdx(0);
  });

  const activeTracePath = createMemo(() => {
    const mp = multiPathResult();
    if (!mp || mp.paths.length === 0) return null;
    const idx = Math.min(activePathIdx(), mp.paths.length - 1);
    return mp.paths[Math.max(0, idx)] ?? null;
  });

  const showRightTracePane = () =>
    !!selectedEdge() || shiftWaypoints().length >= 2;

  const hasCustomViewState = () =>
    !!selectedNodeId() ||
    !!selectedPhaseName() ||
    !!selectedEdge() ||
    shiftWaypoints().length > 0 ||
    expandedDown().size > 0 ||
    expandedUp().size > 0;

  const resetViewState = () => {
    setSelectedNodeId(null);
    setSelectedPhaseName(null);
    setSelectedEdge(null);
    setShiftWaypoints([]);
    setActivePathIdx(0);
    setHoveredId(null);
    setHoveredEdgeKey(null);
    setExpandedDown(new Set<string>());
    setExpandedUp(new Set<string>());
    requestAnimationFrame(() => fitView(activePlan() ? 0.35 : 0.68));
  };

  // Highlighted connected path around selected/hovered node, clicked edge, or active multi-node path
  const focusHighlightId = () => hoveredId() ?? selectedNodeId();

  const highlightedEdgeKeys = createMemo<Set<string> | null>(() => {
    const se = selectedEdge();
    if (se) return new Set([edgeIdKey(se)]);
    const ap = activeTracePath();
    if (ap) return new Set(ap.edges.map(edgeIdKey));
    return null;
  });

  const highlightedSet = createMemo(() => {
    const se = selectedEdge();
    if (se) return new Set<string>([se.from, se.to]);

    const ap = activeTracePath();
    if (ap) return new Set<string>(ap.nodes.map((n) => n.id));

    const fid = focusHighlightId();
    const sl = sliced();
    if (!fid || !sl) return null;

    const adjOut = new Map<string, string[]>();
    const adjIn = new Map<string, string[]>();
    for (const e of sl.edges) {
      let o = adjOut.get(e.from);
      if (!o) {
        o = [];
        adjOut.set(e.from, o);
      }
      o.push(e.to);

      let inc = adjIn.get(e.to);
      if (!inc) {
        inc = [];
        adjIn.set(e.to, inc);
      }
      inc.push(e.from);
    }

    const connected = new Set<string>([fid]);
    // Walk upstream
    const qUp = [fid];
    while (qUp.length > 0) {
      const c = qUp.shift()!;
      for (const p of adjIn.get(c) ?? []) {
        if (!connected.has(p)) {
          connected.add(p);
          qUp.push(p);
        }
      }
    }
    // Walk downstream
    const qDown = [fid];
    while (qDown.length > 0) {
      const c = qDown.shift()!;
      for (const nxt of adjOut.get(c) ?? []) {
        if (!connected.has(nxt)) {
          connected.add(nxt);
          qDown.push(nxt);
        }
      }
    }
    return connected;
  });

  // Highlighted connected phases for ProcessPlan
  const planHighlightId = () => hoveredId() ?? selectedPhaseName();
  const highlightedPhases = createMemo(() => {
    const pid = planHighlightId();
    const pl = planLayout();
    if (!pid || !pl) return null;

    const adjOut = new Map<string, string[]>();
    const adjIn = new Map<string, string[]>();
    for (const e of pl.edges) {
      (adjOut.get(e.from) ?? adjOut.set(e.from, []).get(e.from)!).push(e.to);
      (adjIn.get(e.to) ?? adjIn.set(e.to, []).get(e.to)!).push(e.from);
    }

    const set = new Set<string>([pid]);
    const q1 = [pid];
    while (q1.length) {
      const c = q1.shift()!;
      for (const p of adjIn.get(c) ?? []) {
        if (!set.has(p)) {
          set.add(p);
          q1.push(p);
        }
      }
    }
    const q2 = [pid];
    while (q2.length) {
      const c = q2.shift()!;
      for (const n of adjOut.get(c) ?? []) {
        if (!set.has(n)) {
          set.add(n);
          q2.push(n);
        }
      }
    }
    return set;
  });

  const handleWheel = (e: WheelEvent) => {
    if (!containerRef) return;
    e.preventDefault();
    const rect = containerRef.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;
    const prev = scale();
    const zoomFactor = e.ctrlKey
      ? Math.exp(-e.deltaY * 0.01)
      : e.deltaY < 0
        ? 1.12
        : 1 / 1.12;
    const next = Math.min(2.4, Math.max(0.2, prev * zoomFactor));
    const ratio = next / prev;
    setScale(next);
    setTx(mx - (mx - tx()) * ratio);
    setTy(my - (my - ty()) * ratio);
  };

  const handlePointerDown = (e: PointerEvent) => {
    const target = e.target as HTMLElement | null;
    if (
      target?.closest(
        "button, a, [data-graph-toolbar], [data-node-card], [data-edge-hit]",
      )
    ) {
      return;
    }
    dragging = true;
    dragMoved = false;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    originTx = tx();
    originTy = ty();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };

  const handlePointerMove = (e: PointerEvent) => {
    if (!dragging) return;
    const dx = e.clientX - dragStartX;
    const dy = e.clientY - dragStartY;
    if (Math.abs(dx) > 3 || Math.abs(dy) > 3) dragMoved = true;
    setTx(originTx + dx);
    setTy(originTy + dy);
  };

  const handlePointerUp = (e: PointerEvent) => {
    if (!dragging) return;
    dragging = false;
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    if (!dragMoved) {
      setSelectedNodeId(null);
      setSelectedPhaseName(null);
      setSelectedEdge(null);
      setShiftWaypoints([]);
      setHoveredId(null);
      setHoveredEdgeKey(null);
    }
  };

  const toggleExpandDown = (id: string, e?: MouseEvent) => {
    e?.stopPropagation();
    setHoveredId(null);
    setExpandedDown((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggleExpandUp = (id: string, e?: MouseEvent) => {
    e?.stopPropagation();
    setHoveredId(null);
    setExpandedUp((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectedNode = createMemo(() => {
    const id = selectedNodeId();
    return id ? props.index.nodeById.get(id) ?? null : null;
  });

  const selectedPhase = createMemo(() => {
    const name = selectedPhaseName();
    const p = activePlan();
    if (!name || !p) return null;
    return p.phases.find((ph) => ph.name === name) ?? null;
  });

  const handleNodeClick = (node: FlowNode, e: MouseEvent) => {
    e.stopPropagation();
    if (e.metaKey || e.ctrlKey) {
      if (node.spec_path) props.onOpenSpec(node);
      return;
    }
    if (e.shiftKey) {
      setSelectedEdge(null);
      setSelectedNodeId(null);
      setHoveredId(null);
      setShiftWaypoints((prev) => {
        if (prev.includes(node.id)) {
          return prev.filter((id) => id !== node.id);
        }
        return [...prev, node.id];
      });
      return;
    }
    setSelectedEdge(null);
    setShiftWaypoints([]);
    setSelectedNodeId((prev) => (prev === node.id ? null : node.id));
  };

  const handleEdgeClick = (edge: FlowEdge, e: MouseEvent) => {
    e.stopPropagation();
    setSelectedNodeId(null);
    setShiftWaypoints([]);
    setHoveredId(null);
    setSelectedEdge((prev) =>
      prev && edgeIdKey(prev) === edgeIdKey(edge) ? null : edge,
    );
  };

  const handleNodeDoubleClick = (node: FlowNode, e: MouseEvent) => {
    e.stopPropagation();
    if (node.spec_path) {
      props.onOpenSpec(node);
    } else if (node.id !== props.rootId) {
      props.onFocusNode(node.id);
    }
  };

  return (
    <div
      class={
        fullscreen()
          ? "fixed inset-0 z-50 flex flex-col bg-[#141414]"
          : "flex h-full min-h-0 flex-col bg-[#141414]"
      }
    >
      {/* Top Bar: Breadcrumb trail + Layer toggles */}
      <div class="flex h-[38px] shrink-0 items-center justify-between gap-3 border-b border-[var(--vscode-border)] bg-[#1a1a1a] px-3 select-none">
        {/* Trail */}
        <div class="flex min-w-0 items-center gap-1 overflow-x-auto font-mono text-[11.5px]">
          <Workflow class="mr-1 h-3.5 w-3.5 shrink-0 text-[#c586c0]" />
          <For each={trail()}>
            {(tid, i) => {
              const n = props.index.nodeById.get(tid);
              const isLast = () => i() === trail().length - 1;
              return (
                <>
                  <Show when={i() > 0}>
                    <ChevronRight class="h-3 w-3 shrink-0 text-[var(--vscode-fg-muted)] opacity-50" />
                  </Show>
                  <button
                    type="button"
                    onClick={() => props.onFocusNode(tid)}
                    class={`shrink-0 rounded px-1.5 py-[1px] transition ${
                      isLast()
                        ? "bg-[var(--vscode-elevated)] font-medium text-[var(--vscode-fg-bright)]"
                        : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
                    }`}
                    title={tid}
                  >
                    {n?.label ?? tid}
                  </button>
                </>
              );
            }}
          </For>
          <Show when={rootNode()}>
            {(rn) => (
              <span class="ml-1.5 hidden shrink-0 items-center gap-1 rounded bg-[#262626] px-1.5 py-[1px] text-[10px] text-[var(--vscode-fg-muted)] md:inline-flex">
                <DomainSymbol
                  kind={rn().kind}
                  color={styleForNode(rn(), isLight()).color}
                  size={11}
                />
                <span>
                  {kindShortLabel(rn().kind)} · {rn().crate_name}
                </span>
              </span>
            )}
          </Show>
        </div>

        {/* Layer filter toggles & BPMN | Graph + Before | Changed | After + root open-spec */}
        <div class="flex shrink-0 items-center gap-1.5">
          <Show when={!activePlan()}>
            <div class="mr-1 inline-flex rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-[1px] font-mono text-[10.5px]">
              <button
                type="button"
                onClick={() => setCanvasStyle("bpmn")}
                class={`rounded-[2px] px-2 py-[1px] transition ${
                  canvasStyle() === "bpmn"
                    ? "bg-[var(--vscode-active)] font-medium text-white"
                    : "text-[var(--vscode-fg-muted)] hover:text-white"
                }`}
                title="Swimlane BPMN process flow (monochrome lanes, orthogonal arrows)"
              >
                BPMN
              </button>
              <button
                type="button"
                onClick={() => setCanvasStyle("graph")}
                class={`rounded-[2px] px-2 py-[1px] transition ${
                  canvasStyle() === "graph"
                    ? "bg-[var(--vscode-active)] font-medium text-white"
                    : "text-[var(--vscode-fg-muted)] hover:text-white"
                }`}
                title="Raw Dagre call graph"
              >
                Graph
              </button>
            </div>
          </Show>

          <Show when={isDiffGraph() && !activePlan()}>
            <div class="mr-1 inline-flex rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-[1px] font-mono text-[10.5px]">
              {(["before", "changed", "after"] as const).map((mode) => (
                <button
                  type="button"
                  onClick={() => setDiffViewMode(mode)}
                  class={`rounded-[2px] px-2 py-[1px] capitalize transition ${
                    diffViewMode() === mode
                      ? "bg-[var(--vscode-active)] font-medium text-white"
                      : "text-[var(--vscode-fg-muted)] hover:text-white"
                  }`}
                  title={
                    mode === "before"
                      ? "Base flow before PR (no diff colors)"
                      : mode === "changed"
                        ? "Diff view: neutral unchanged + red/green changes"
                        : "Head flow after PR (no diff colors)"
                  }
                >
                  {mode}
                </button>
              ))}
            </div>
          </Show>

          <Show when={!activePlan()}>
            <button
              type="button"
              onClick={() => setShowAsync((v) => !v)}
              class={`rounded border px-2 py-[2px] font-mono text-[10.5px] transition ${
                showAsync()
                  ? "border-[#ce9178]/50 bg-[#ce9178]/15 text-[#f0b49c]"
                  : "border-[var(--vscode-border-strong)] text-[var(--vscode-fg-muted)] hover:text-white"
              }`}
              title="Show async boundaries (Public Events, Jobs, Subscriptions)"
            >
              Async
            </button>
            <button
              type="button"
              onClick={() => setShowLedgerAndIo((v) => !v)}
              class={`rounded border px-2 py-[2px] font-mono text-[10.5px] transition ${
                showLedgerAndIo()
                  ? "border-[#6a9955]/50 bg-[#6a9955]/15 text-[#98c379]"
                  : "border-[var(--vscode-border-strong)] text-[var(--vscode-fg-muted)] hover:text-white"
              }`}
              title="Show Ledger Templates & External IO"
            >
              Ledger & IO
            </button>
            <button
              type="button"
              onClick={() => setShowQueries((v) => !v)}
              class={`rounded border px-2 py-[2px] font-mono text-[10.5px] transition ${
                showQueries()
                  ? "border-[#569cd6]/50 bg-[#569cd6]/15 text-[#9cdcfe]"
                  : "border-[var(--vscode-border-strong)] text-[var(--vscode-fg-muted)] hover:text-white"
              }`}
              title="Include read-only entity queries"
            >
              Reads
            </button>
          </Show>

          <Show when={rootNode()?.spec_path}>
            <button
              type="button"
              onClick={() => rootNode() && props.onOpenSpec(rootNode()!)}
              class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-[2px] font-mono text-[10.5px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)] hover:text-white"
              title="Open root spec in File Explorer"
            >
              <span>Spec</span>
              <ExternalLink class="h-3 w-3" />
            </button>
          </Show>
        </div>
      </div>

      {/* Main Row: Interactive SVG Canvas + Optional Right Trace Pane */}
      <div class="flex min-h-0 flex-1 overflow-hidden">
        {/* Interactive SVG Canvas */}
        <div
          ref={containerRef}
          onWheel={handleWheel}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          class="relative min-h-0 flex-1 cursor-grab overflow-hidden active:cursor-grabbing"
          style={{
            "background-image": isLight()
              ? "radial-gradient(rgba(0,0,0,0.09) 1px, transparent 1px)"
              : "radial-gradient(rgba(255,255,255,0.055) 1px, transparent 1px)",
            "background-size": "20px 20px",
          }}
        >
          <Show
            when={
              !activePlan() &&
              isDiffGraph() &&
              sliced() &&
              sliced()!.nodes.length === 0 &&
              rootNode()
            }
          >
            <div class="pointer-events-auto absolute inset-0 z-10 flex flex-col items-center justify-center gap-2 font-mono text-[12px] text-[var(--vscode-fg-muted)]">
              <span>
                <strong class="text-[var(--vscode-fg-bright)]">
                  {rootNode()!.label}
                </strong>{" "}
                {rootNode()!.diff === "added"
                  ? "did not exist before this PR."
                  : "was removed in this PR."}
              </span>
              <button
                type="button"
                onClick={() => setDiffViewMode("changed")}
                class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2.5 py-1 text-[11px] text-[var(--vscode-fg-bright)] hover:border-[var(--vscode-accent)]"
              >
                Switch to Changed view
              </button>
            </div>
          </Show>

          <svg class="h-full w-full select-none">
            <defs>
              <marker
                id="flow-arrow-muted"
                viewBox="0 0 10 10"
                refX="8.5"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto"
              >
                <path
                  d="M 0 1.5 L 9 5 L 0 8.5 z"
                  fill={isLight() ? "#8c959f" : "#636b78"}
                />
              </marker>
              <marker
                id="flow-arrow-sync"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#7c98b6" />
            </marker>
            <marker
              id="flow-arrow-async"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#ce9178" />
            </marker>
            <marker
              id="flow-arrow-mut"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#4ec9b0" />
            </marker>
            <marker
              id="flow-arrow-ledger"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#6a9955" />
            </marker>
            <marker
              id="flow-arrow-spawn"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#b180d7" />
            </marker>
            <marker
              id="flow-arrow-plan"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#dcdcaa" />
            </marker>
            <marker
              id="flow-arrow-added"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#73c991" />
            </marker>
            <marker
              id="flow-arrow-removed"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#f14c4c" />
            </marker>
            <marker
              id="flow-arrow-bpmn-sync"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6.5"
              markerHeight="6.5"
              orient="auto"
            >
              <path
                d="M 0.5 1.5 L 9 5 L 0.5 8.5 z"
                fill={isLight() ? "#374151" : "#c9d1d9"}
              />
            </marker>
            <marker
              id="flow-arrow-bpmn-msg"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto"
            >
              <path
                d="M 1 1.6 L 8.8 5 L 1 8.4 z"
                fill={isLight() ? "#ffffff" : "#16181c"}
                stroke={isLight() ? "#374151" : "#c9d1d9"}
                stroke-width="1.35"
                stroke-linejoin="round"
              />
            </marker>
            <marker
              id="flow-arrow-bpmn-focus"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="6.5"
              markerHeight="6.5"
              orient="auto"
            >
              <path
                d="M 0.5 1.5 L 9 5 L 0.5 8.5 z"
                fill={isLight() ? "#005fb8" : "#4fc1ff"}
              />
            </marker>
            <marker
              id="flow-arrow-bpmn-msg-focus"
              viewBox="0 0 10 10"
              refX="8.5"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto"
            >
              <path
                d="M 1 1.6 L 8.8 5 L 1 8.4 z"
                fill={isLight() ? "#ffffff" : "#16181c"}
                stroke={isLight() ? "#005fb8" : "#4fc1ff"}
                stroke-width="1.45"
                stroke-linejoin="round"
              />
            </marker>
          </defs>

          <g transform={`translate(${tx()}, ${ty()}) scale(${scale()})`}>
            {/* MODE A: Process Plan DAG (EodPlan) */}
            <Show when={planLayout()}>
              {(pl) => (
                <>
                  <For each={pl().edges}>
                    {(e) => {
                      const hl = highlightedPhases();
                      const active = !hl || (hl.has(e.from) && hl.has(e.to));
                      return (
                        <path
                          d={e.path}
                          fill="none"
                          stroke={active ? "#dcdcaa" : "#444"}
                          stroke-width={active ? 1.5 : 1}
                          stroke-opacity={active ? 0.72 : 0.22}
                          marker-end="url(#flow-arrow-plan)"
                        />
                      );
                    }}
                  </For>

                  <For each={pl().phases}>
                    {(ph) => {
                      const hl = highlightedPhases();
                      const dimmed = () => !!(hl && !hl.has(ph.name));
                      const isSel = () => selectedPhaseName() === ph.name;
                      const shortTarget = ph.targetLabel?.split("::").pop();
                      const dv = diffVisual(ph.diff, isLight());
                      const accent = dv
                        ? dv.color
                        : ph.blocking
                          ? isLight()
                            ? "#9a6700"
                            : "#dcdcaa"
                          : isLight()
                            ? "#0e7a6d"
                            : "#4ec9b0";
                      return (
                        <g
                          data-node-card="true"
                          transform={`translate(${ph.x}, ${ph.y})`}
                          class="cursor-pointer"
                          style={{
                            opacity: dimmed() ? 0.22 : 1,
                            transition: "opacity 120ms ease",
                          }}
                          onMouseEnter={() => setHoveredId(ph.name)}
                          onMouseLeave={() => setHoveredId(null)}
                          onClick={(e) => {
                            e.stopPropagation();
                            if ((e.metaKey || e.ctrlKey) && ph.targetJobId) {
                              const jn = props.index.nodeById.get(ph.targetJobId);
                              if (jn) props.onOpenSpec(jn);
                              return;
                            }
                            setSelectedPhaseName((prev) =>
                              prev === ph.name ? null : ph.name,
                            );
                          }}
                          onDblClick={(e) => {
                            e.stopPropagation();
                            if (ph.targetJobId) {
                              props.onFocusNode(ph.targetJobId);
                            }
                          }}
                        >
                          <rect
                            width={ph.w}
                            height={ph.h}
                            rx={6}
                            fill={
                              dv?.fill ??
                              (isLight()
                                ? isSel()
                                  ? "#eef4ff"
                                  : "#ffffff"
                                : isSel()
                                  ? "#27251c"
                                  : "#1d1d1d")
                            }
                            stroke={
                              isSel()
                                ? isLight()
                                  ? "#005fb8"
                                  : "#ffffff"
                                : accent
                            }
                            stroke-width={isSel() || dv ? 1.7 : 1.1}
                            stroke-dasharray={
                              ph.diff === "removed" ? "4 3" : undefined
                            }
                            stroke-opacity={isSel() || dv ? 0.95 : 0.65}
                          />
                          <rect
                            x={0}
                            y={0}
                            width={3.5}
                            height={ph.h}
                            rx={2}
                            fill={accent}
                          />
                          <text
                            x={12}
                            y={15}
                            fill={accent}
                            font-family="ui-monospace, monospace"
                            font-size="9.5"
                            opacity="0.88"
                          >
                            {ph.blocking ? "blocking" : "non-blocking"}
                          </text>
                          <text
                            x={12}
                            y={31}
                            fill={isLight() ? "#111318" : "#f0f0f0"}
                            font-family="ui-monospace, monospace"
                            font-size="11.5"
                            font-weight="600"
                          >
                            {ph.name}
                          </text>
                          <Show when={shortTarget}>
                            <text
                              x={12}
                              y={46}
                              fill={isLight() ? "#7c3aed" : "#b180d7"}
                              font-family="ui-monospace, monospace"
                              font-size="10.5"
                            >
                              → {shortTarget}
                            </text>
                          </Show>
                        </g>
                      );
                    }}
                  </For>
                </>
              )}
            </Show>

            {/* MODE B1: Swimlane BPMN Diagram (Default for non-Plan flows) */}
            <Show when={bpmnLayout()}>
              {(bl) => {
                const poolTop = () => bl().lanes[0]?.y ?? 24;
                const poolBottom = () => {
                  const last = bl().lanes[bl().lanes.length - 1];
                  return last ? last.y + last.height : bl().height - 24;
                };
                const poolW = () => Math.max(400, bl().width - 16);
                const poolH = () => Math.max(96, poolBottom() - poolTop());
                const headerW = () => bl().laneHeaderWidth;

                const layerPillStyle = (layer: string) => {
                  const l = layer.toLowerCase();
                  if (isLight()) {
                    if (l === "ingress") return { fg: "#6e40c9", bg: "#f3ecff" };
                    if (l === "app") return { fg: "#0969da", bg: "#eaf3ff" };
                    if (l === "domain") return { fg: "#0e7a6d", bg: "#e8f8f5" };
                    if (l === "adapter") return { fg: "#9a6700", bg: "#fdf5e6" };
                    return { fg: "#57606a", bg: "#eef1f4" };
                  }
                  if (l === "ingress") return { fg: "#c586c0", bg: "#2b202d" };
                  if (l === "app") return { fg: "#569cd6", bg: "#1b2838" };
                  if (l === "domain") return { fg: "#4ec9b0", bg: "#192d29" };
                  if (l === "adapter") return { fg: "#dcdcaa", bg: "#2d2a1d" };
                  return { fg: "#9da5b4", bg: "#25282e" };
                };

                const wrapLaneLabel = (label: string): string[] => {
                  if (label.length <= 16) return [label];
                  const sepIdx =
                    label.lastIndexOf("-", 16) !== -1
                      ? label.lastIndexOf("-", 16)
                      : label.lastIndexOf("_", 16);
                  if (sepIdx > 3) {
                    const line1 = label.slice(0, sepIdx + 1);
                    const rest = label.slice(sepIdx + 1);
                    return [
                      line1,
                      rest.length > 16 ? `${rest.slice(0, 15)}…` : rest,
                    ];
                  }
                  return [`${label.slice(0, 15)}…`];
                };

                return (
                  <>
                    {/* Swimlane Pool & Horizontal Lanes */}
                    <g>
                      <For each={bl().lanes}>
                        {(lane, idx) => {
                          const even = () => idx() % 2 === 0;
                          const laneFill = () =>
                            isLight()
                              ? even()
                                ? "#ffffff"
                                : "#f7f9fb"
                              : even()
                                ? "#17191d"
                                : "#1c1e23";
                          const headFill = () =>
                            isLight()
                              ? even()
                                ? "#f3f5f8"
                                : "#edf0f4"
                              : even()
                                ? "#1e2026"
                                : "#22252c";
                          const lines = wrapLaneLabel(lane.label);
                          const lp = () => layerPillStyle(lane.layer);
                          const centerY = lane.y + lane.height / 2;
                          return (
                            <g>
                              {/* Lane body */}
                              <rect
                                x={0}
                                y={lane.y}
                                width={poolW()}
                                height={lane.height}
                                fill={laneFill()}
                              />
                              {/* Lane left header box */}
                              <rect
                                x={0}
                                y={lane.y}
                                width={headerW()}
                                height={lane.height}
                                fill={headFill()}
                              />
                              {/* Horizontal lane separator */}
                              <Show when={idx() > 0}>
                                <line
                                  x1={0}
                                  y1={lane.y}
                                  x2={poolW()}
                                  y2={lane.y}
                                  stroke={isLight() ? "#d0d7de" : "#2e323b"}
                                  stroke-width={1}
                                />
                              </Show>
                              {/* Lane crate title */}
                              <text
                                x={14}
                                y={
                                  lines.length > 1
                                    ? centerY - 12
                                    : centerY - 5
                                }
                                fill={isLight() ? "#1f2328" : "#e6edf3"}
                                font-family="ui-sans-serif, system-ui, sans-serif"
                                font-size="11.5"
                                font-weight="600"
                              >
                                <For each={lines}>
                                  {(ln, li) => (
                                    <tspan
                                      x={14}
                                      dy={li() === 0 ? 0 : 14}
                                    >
                                      {ln}
                                    </tspan>
                                  )}
                                </For>
                              </text>
                              {/* Subtle architectural layer badge */}
                              <g
                                transform={`translate(14, ${
                                  lines.length > 1 ? centerY + 12 : centerY + 6
                                })`}
                              >
                                <rect
                                  width={
                                    Math.max(38, lane.layer.length * 6.1 + 12)
                                  }
                                  height={15}
                                  rx={3}
                                  fill={lp().bg}
                                />
                                <text
                                  x={6}
                                  y={10.5}
                                  fill={lp().fg}
                                  font-family="ui-monospace, monospace"
                                  font-size="8.5"
                                  font-weight="600"
                                  letter-spacing="0.04em"
                                >
                                  {lane.layer.toUpperCase()}
                                </text>
                              </g>
                            </g>
                          );
                        }}
                      </For>

                      {/* Vertical divider separating lane headers from diagram body */}
                      <Show when={bl().lanes.length > 0}>
                        <line
                          x1={headerW()}
                          y1={poolTop()}
                          x2={headerW()}
                          y2={poolBottom()}
                          stroke={isLight() ? "#c5cdd6" : "#343942"}
                          stroke-width={1.2}
                        />
                        {/* Outer pool border */}
                        <rect
                          x={0}
                          y={poolTop()}
                          width={poolW()}
                          height={poolH()}
                          rx={6}
                          fill="none"
                          stroke={isLight() ? "#c5cdd6" : "#343942"}
                          stroke-width={1.3}
                        />
                      </Show>
                    </g>

                    {/* Orthogonal 90° BPMN Connectors */}
                    <For each={bl().edges}>
                      {(pe) => {
                        const eKey = edgeIdKey(pe.edge);
                        const hl = highlightedSet();
                        const hlEdges = highlightedEdgeKeys();
                        const active = () => {
                          if (hlEdges) return hlEdges.has(eKey);
                          return (
                            !hl ||
                            (hl.has(pe.edge.from) && hl.has(pe.edge.to))
                          );
                        };
                        const isEdgeSel = () =>
                          !!selectedEdge() &&
                          edgeIdKey(selectedEdge()!) === eKey;
                        const isEdgeHov = () => hoveredEdgeKey() === eKey;
                        const showDiff = () =>
                          isChangedDiffView() && !!pe.edge.diff;

                        const strokeColor = () => {
                          if (isEdgeSel() || isEdgeHov()) {
                            return isLight() ? "#005fb8" : "#4fc1ff";
                          }
                          if (showDiff()) {
                            if (pe.edge.diff === "added") {
                              return isLight() ? "#1a7f37" : "#73c991";
                            }
                            if (pe.edge.diff === "removed") {
                              return isLight() ? "#cf222e" : "#f14c4c";
                            }
                          }
                          return edgeColor(
                            { ...pe.edge, diff: undefined },
                            isLight(),
                          );
                        };

                        const marker = () => {
                          if (isEdgeSel() || isEdgeHov()) {
                            return pe.edge.async_edge
                              ? "url(#flow-arrow-bpmn-msg-focus)"
                              : "url(#flow-arrow-bpmn-focus)";
                          }
                          if (showDiff()) {
                            if (pe.edge.diff === "added") {
                              return "url(#flow-arrow-added)";
                            }
                            if (pe.edge.diff === "removed") {
                              return "url(#flow-arrow-removed)";
                            }
                          }
                          return pe.edge.kind === "emits" ||
                            pe.edge.kind === "consumes"
                            ? "url(#flow-arrow-async)"
                            : pe.edge.kind === "spawns"
                              ? "url(#flow-arrow-spawn)"
                              : pe.edge.kind === "mutates"
                                ? "url(#flow-arrow-mut)"
                                : pe.edge.kind === "posts_ledger"
                                  ? "url(#flow-arrow-ledger)"
                                  : "url(#flow-arrow-sync)";
                        };

                        const isDashed = () =>
                          pe.edge.async_edge ||
                          (showDiff() && pe.edge.diff === "removed");

                        const edgePrefix = () =>
                          showDiff()
                            ? pe.edge.diff === "added"
                              ? "+ "
                              : pe.edge.diff === "removed"
                                ? "− "
                                : ""
                            : "";

                        const displayLabel = () => {
                          let raw = pe.edge.label ?? "";
                          const commaSub = raw.indexOf(", sub:");
                          if (commaSub !== -1) raw = raw.slice(0, commaSub);
                          // Keep monochrome BPMN crisp: omit bare generic "calls" unless hovered/selected/diff
                          if (
                            !showDiff() &&
                            !isEdgeSel() &&
                            !isEdgeHov() &&
                            (raw === "calls" || raw === "")
                          ) {
                            return "";
                          }
                          if (raw.length > 22) raw = `${raw.slice(0, 21)}…`;
                          const pfx = edgePrefix();
                          return raw ? `${pfx}${raw}` : pfx.trim();
                        };

                        return (
                          <g
                            data-edge-hit="true"
                            class="cursor-pointer"
                            style={{
                              opacity: active() || isEdgeHov() ? 1 : 0.22,
                              transition: "opacity 120ms ease",
                            }}
                            onMouseEnter={() => setHoveredEdgeKey(eKey)}
                            onMouseLeave={() =>
                              setHoveredEdgeKey((prev) =>
                                prev === eKey ? null : prev,
                              )
                            }
                            onPointerDown={(e) => e.stopPropagation()}
                            onClick={(e) => handleEdgeClick(pe.edge, e)}
                          >
                            {/* Wide 14px transparent hit target */}
                            <path
                              d={pe.path}
                              fill="none"
                              stroke="transparent"
                              stroke-width={14}
                            />
                            <path
                              d={pe.path}
                              fill="none"
                              stroke={strokeColor()}
                              stroke-width={
                                showDiff()
                                  ? isEdgeSel() || isEdgeHov()
                                    ? 4.0
                                    : 3.4
                                  : isEdgeSel() || isEdgeHov()
                                    ? 2.6
                                    : 1.4
                              }
                              stroke-dasharray={
                                isDashed()
                                  ? showDiff()
                                    ? "8 5"
                                    : "6 4"
                                  : undefined
                              }
                              stroke-opacity={
                                active() || isEdgeHov()
                                  ? showDiff() || isEdgeSel() || isEdgeHov()
                                    ? 1
                                    : isChangedDiffView()
                                      ? 0.72
                                      : 0.85
                                  : 0.3
                              }
                              marker-end={marker()}
                            />
                            <Show when={displayLabel()}>
                              {(lbl) => (
                                <g
                                  transform={`translate(${pe.labelX}, ${pe.labelY})`}
                                >
                                  <title>
                                    {showDiff()
                                      ? `[${pe.edge.diff}] ${pe.edge.label ?? pe.edge.kind} — click to inspect edge`
                                      : `${pe.edge.label || pe.edge.kind} — click to inspect edge`}
                                  </title>
                                  <rect
                                    x={-(lbl().length * 3.1 + 6)}
                                    y={-8}
                                    width={lbl().length * 6.2 + 12}
                                    height={15}
                                    rx={3}
                                    fill={isLight() ? "#ffffff" : "#17191d"}
                                    fill-opacity="0.96"
                                    stroke={
                                      showDiff() || isEdgeSel() || isEdgeHov()
                                        ? strokeColor()
                                        : isLight()
                                          ? "#d0d7de"
                                          : "#2e323b"
                                    }
                                    stroke-width={showDiff() ? 1.5 : 0.8}
                                  />
                                  <text
                                    text-anchor="middle"
                                    y={3}
                                    fill={strokeColor()}
                                    font-family="ui-monospace, monospace"
                                    font-size="9.5"
                                    font-weight={
                                      showDiff() || isEdgeSel() ? "700" : "400"
                                    }
                                  >
                                    {lbl()}
                                  </text>
                                </g>
                              )}
                            </Show>
                          </g>
                        );
                      }}
                    </For>

                    {/* BPMN 2.0 Nodes (Graph Semantic Color Palette) */}
                    <For each={bl().nodes}>
                      {(bn) => {
                        const style = () => styleForNode(bn.node, isLight());
                        const dv = () =>
                          isChangedDiffView()
                            ? diffVisual(bn.node.diff, isLight())
                            : null;
                        const isRoot = () => bn.node.id === props.rootId;
                        const isSel = () => selectedNodeId() === bn.node.id;
                        const waypointIdx = () =>
                          shiftWaypoints().indexOf(bn.node.id);
                        const isWaypoint = () => waypointIdx() !== -1;
                        const hl = highlightedSet();
                        const dimmed = () => !!(hl && !hl.has(bn.node.id));
                        const touched = () =>
                          isChangedDiffView() &&
                          !dv() &&
                          !!(
                            props.changedSpecPaths &&
                            bn.node.spec_path &&
                            props.changedSpecPaths.has(bn.node.spec_path)
                          );
                        const hiddenDown = () =>
                          sliced()?.hiddenDownstream.get(bn.node.id) ?? 0;
                        const hiddenUp = () =>
                          sliced()?.hiddenUpstream.get(bn.node.id) ?? 0;

                        const accentBlue = () =>
                          isLight() ? "#005fb8" : "#4fc1ff";
                        const nodeFill = () => dv()?.fill ?? style().fill;
                        const cardStroke = () => dv()?.color ?? style().stroke;
                        const accentColor = () => dv()?.color ?? style().color;
                        const nodeStroke = () =>
                          isSel() || isWaypoint()
                            ? isLight()
                              ? "#005fb8"
                              : "#ffffff"
                            : cardStroke();
                        const textMain = () =>
                          dv() && bn.node.diff === "removed"
                            ? isLight()
                              ? "#a40e26"
                              : "#f4a1a1"
                            : isLight()
                              ? "#111318"
                              : "#f3f3f3";
                        const strokeW = () =>
                          dv()
                            ? 3.4
                            : isSel() || isWaypoint() || isRoot()
                              ? 1.9
                              : 1.2;
                        const dashArr = () =>
                          dv() && bn.node.diff === "removed"
                            ? "7 4"
                            : undefined;

                        const isEventShape =
                          bn.shape === "start_event" ||
                          bn.shape === "message_event" ||
                          bn.shape === "end_event";

                        return (
                          <g
                            data-node-card="true"
                            transform={`translate(${bn.x}, ${bn.y})`}
                            class="cursor-pointer"
                            style={{
                              opacity: dimmed() ? 0.3 : 1,
                              transition: "opacity 120ms ease",
                            }}
                            onMouseEnter={() => setHoveredId(bn.node.id)}
                            onMouseLeave={() => setHoveredId(null)}
                            onClick={(e) => handleNodeClick(bn.node, e)}
                            onDblClick={(e) =>
                              handleNodeDoubleClick(bn.node, e)
                            }
                          >
                            <title>
                              {bn.node.label}
                              {bn.node.detail ? ` — ${bn.node.detail}` : ""}
                            </title>

                            {/* Thick Diff / Root / Waypoint outer halo */}
                            <Show when={dv() || isRoot() || isWaypoint()}>
                              <rect
                                x={dv() ? -4.5 : -4}
                                y={dv() ? -4.5 : -4}
                                width={bn.w + (dv() ? 9 : 8)}
                                height={bn.h + (dv() ? 9 : 8)}
                                rx={isEventShape ? bn.h / 2 + 5 : 13}
                                fill="none"
                                stroke={
                                  isWaypoint()
                                    ? accentBlue()
                                    : dv()
                                      ? dv()!.color
                                      : cardStroke()
                                }
                                stroke-width={
                                  dv() ? 3.5 : isWaypoint() ? 2 : 1.5
                                }
                                stroke-opacity={
                                  dv() ? 0.24 : isWaypoint() ? 0.75 : 0.45
                                }
                              />
                            </Show>

                            {/* SHAPE 1: BPMN Event (Start / Message / End) */}
                            <Show when={isEventShape}>
                              <>
                                {/* Capsule connecting circle & label so arrows land flush */}
                                <rect
                                  width={bn.w}
                                  height={bn.h}
                                  rx={bn.h / 2}
                                  fill={nodeFill()}
                                  stroke={nodeStroke()}
                                  stroke-width={strokeW()}
                                  stroke-dasharray={dashArr()}
                                  stroke-opacity={
                                    isSel() || isRoot() || isWaypoint() || dv()
                                      ? 0.95
                                      : 0.72
                                  }
                                />
                                {/* Authentic BPMN Event Circle on left */}
                                <circle
                                  cx={24}
                                  cy={bn.h / 2}
                                  r={15}
                                  fill={nodeFill()}
                                  stroke={accentColor()}
                                  stroke-width={
                                    bn.shape === "end_event" ? 2.8 : 1.6
                                  }
                                />
                                {/* Double ring for Message Event (PublicEvent) */}
                                <Show when={bn.shape === "message_event"}>
                                  <circle
                                    cx={24}
                                    cy={bn.h / 2}
                                    r={11.5}
                                    fill="none"
                                    stroke={accentColor()}
                                    stroke-width={1.1}
                                  />
                                </Show>
                                {/* Shared DomainSymbol centered inside the BPMN event ring */}
                                <DomainSymbolSvg
                                  kind={bn.node.kind}
                                  color={accentColor()}
                                  x={16.5}
                                  y={bn.h / 2 - 7.5}
                                  size={15}
                                />
                                {/* Event subtitle */}
                                <text
                                  x={47}
                                  y={17}
                                  fill={accentColor()}
                                  font-family="ui-monospace, monospace"
                                  font-size="9.2"
                                  opacity="0.92"
                                >
                                  {bn.shape === "start_event"
                                    ? bn.node.kind === "gql_mutation"
                                      ? "mutation"
                                      : bn.node.kind === "gql_query"
                                        ? "query"
                                        : "http route"
                                    : bn.shape === "end_event"
                                      ? "subscription"
                                      : bn.subtitleLine ?? "event"}
                                </text>
                                {/* Event title */}
                                <text
                                  x={47}
                                  y={33}
                                  fill={textMain()}
                                  text-decoration={
                                    dv() && bn.node.diff === "removed"
                                      ? "line-through"
                                      : undefined
                                  }
                                  font-family="ui-monospace, monospace"
                                  font-size="11"
                                  font-weight="600"
                                >
                                  {middleTruncateNode(
                                    bn.titleLine,
                                    Math.max(22, Math.floor((bn.w - 58) / 6.7)),
                                  )}
                                </text>
                              </>
                            </Show>

                            {/* SHAPE 2: BPMN Data Store Cylinder (Entity / Ledger) */}
                            <Show when={bn.shape === "data_store"}>
                              <>
                                {/* Cylinder body */}
                                <path
                                  d={`M 2 9 L 2 ${bn.h - 9} A ${bn.w / 2 - 2} 7 0 0 0 ${bn.w - 2} ${bn.h - 9} L ${bn.w - 2} 9 Z`}
                                  fill={nodeFill()}
                                  stroke={nodeStroke()}
                                  stroke-width={strokeW()}
                                  stroke-dasharray={dashArr()}
                                  stroke-opacity={
                                    isSel() || isRoot() || isWaypoint() || dv()
                                      ? 0.95
                                      : 0.78
                                  }
                                />
                                {/* Cylinder top ellipse */}
                                <ellipse
                                  cx={bn.w / 2}
                                  cy={9}
                                  rx={bn.w / 2 - 2}
                                  ry={7}
                                  fill={nodeFill()}
                                  stroke={nodeStroke()}
                                  stroke-width={strokeW()}
                                  stroke-dasharray={dashArr()}
                                  stroke-opacity={
                                    isSel() || isRoot() || isWaypoint() || dv()
                                      ? 0.95
                                      : 0.78
                                  }
                                />
                                {/* Subtle tinted top lid highlight */}
                                <ellipse
                                  cx={bn.w / 2}
                                  cy={9}
                                  rx={bn.w / 2 - 2.5}
                                  ry={6.5}
                                  fill={accentColor()}
                                  fill-opacity="0.14"
                                />
                                {/* BPMN Data Store subtle second rim */}
                                <path
                                  d={`M 2 14 A ${bn.w / 2 - 2} 7 0 0 0 ${bn.w - 2} 14`}
                                  fill="none"
                                  stroke={accentColor()}
                                  stroke-width={0.9}
                                  stroke-opacity="0.45"
                                />
                                <g transform={`translate(${bn.w / 2 - 26}, 20.5)`}>
                                  <DomainSymbolSvg
                                    kind={bn.node.kind}
                                    color={accentColor()}
                                    x={0}
                                    y={0}
                                    size={11}
                                  />
                                  <text
                                    x={14}
                                    y={9}
                                    fill={accentColor()}
                                    font-family="ui-monospace, monospace"
                                    font-size="9"
                                    opacity="0.92"
                                  >
                                    {bn.node.kind === "ledger"
                                      ? "ledger"
                                      : "entity"}
                                  </text>
                                </g>
                                <text
                                  x={bn.w / 2}
                                  y={44}
                                  text-anchor="middle"
                                  fill={textMain()}
                                  text-decoration={
                                    dv() && bn.node.diff === "removed"
                                      ? "line-through"
                                      : undefined
                                  }
                                  font-family="ui-monospace, monospace"
                                  font-size="11"
                                  font-weight="600"
                                >
                                  {middleTruncateNode(
                                    bn.titleLine,
                                    Math.max(24, Math.floor((bn.w - 22) / 6.7)),
                                  )}
                                </text>
                              </>
                            </Show>

                            {/* SHAPE 3: BPMN Task Card (ServiceOp / Effect / Job / IO) */}
                            <Show when={bn.shape === "task"}>
                              <>
                                <rect
                                  width={bn.w}
                                  height={bn.h}
                                  rx={9}
                                  fill={nodeFill()}
                                  stroke={nodeStroke()}
                                  stroke-width={strokeW()}
                                  stroke-dasharray={dashArr()}
                                  stroke-opacity={
                                    isSel() || isRoot() || isWaypoint() || dv()
                                      ? 0.95
                                      : 0.75
                                  }
                                />
                                {/* Top-left unified DomainSymbol */}
                                <DomainSymbolSvg
                                  kind={bn.node.kind}
                                  color={accentColor()}
                                  x={9.5}
                                  y={8.5}
                                  size={12.5}
                                />
                                {/* Subtitle line */}
                                <Show when={bn.subtitleLine}>
                                  {(sub) => (
                                    <text
                                      x={26}
                                      y={18}
                                      fill={accentColor()}
                                      font-family="ui-monospace, monospace"
                                      font-size="9.5"
                                      opacity="0.92"
                                    >
                                      {sub().length > 28
                                        ? `${sub().slice(0, 27)}…`
                                        : sub()}
                                    </text>
                                  )}
                                </Show>
                                {/* Task primary name */}
                                <text
                                  x={bn.subtitleLine ? 12 : 26}
                                  y={bn.subtitleLine ? 39 : 28}
                                  fill={textMain()}
                                  text-decoration={
                                    dv() && bn.node.diff === "removed"
                                      ? "line-through"
                                      : undefined
                                  }
                                  font-family="ui-monospace, monospace"
                                  font-size="11.5"
                                  font-weight="600"
                                >
                                  {middleTruncateNode(
                                    bn.titleLine,
                                    Math.max(26, Math.floor((bn.w - 24) / 6.9)),
                                  )}
                                </text>
                              </>
                            </Show>

                            {/* Shift+Click numbered waypoint badge */}
                            <Show when={isWaypoint()}>
                              <g transform="translate(-8, -8)">
                                <circle
                                  cx={8}
                                  cy={8}
                                  r={9}
                                  fill={isLight() ? "#005fb8" : "#0078d4"}
                                  stroke={isLight() ? "#ffffff" : "#141414"}
                                  stroke-width={1.5}
                                />
                                <text
                                  x={8}
                                  y={11.5}
                                  text-anchor="middle"
                                  fill="#ffffff"
                                  font-family="ui-monospace, monospace"
                                  font-size="10"
                                  font-weight="700"
                                >
                                  {waypointIdx() + 1}
                                </text>
                              </g>
                            </Show>

                            {/* Diff status pill (+ / ~ / −) */}
                            <Show when={dv()}>
                              {(d) => (
                                <g
                                  transform={`translate(${bn.w - 22}, ${
                                    bn.shape === "data_store" ? 15 : 4
                                  })`}
                                >
                                  <rect
                                    width={17}
                                    height={16}
                                    rx={4}
                                    fill={d().color}
                                  />
                                  <text
                                    x={8.5}
                                    y={12}
                                    text-anchor="middle"
                                    fill={isLight() ? "#ffffff" : "#111318"}
                                    font-family="ui-monospace, monospace"
                                    font-size="11.5"
                                    font-weight="800"
                                  >
                                    {d().letter}
                                  </text>
                                </g>
                              )}
                            </Show>

                            {/* Fallback file-touched dot */}
                            <Show when={touched()}>
                              <circle
                                cx={bn.w - 10}
                                cy={bn.shape === "data_store" ? 21 : 11}
                                r={3.2}
                                fill={isLight() ? "#9a6700" : "#e2c08d"}
                              />
                            </Show>

                            {/* Expand upstream chip (+N on left edge) */}
                            <Show when={hiddenUp() > 0}>
                              <g
                                transform={`translate(-14, ${bn.h / 2 - 9})`}
                                onPointerDown={(e) => e.stopPropagation()}
                                onClick={(e) => toggleExpandUp(bn.node.id, e)}
                                class="cursor-pointer"
                              >
                                <title>
                                  Expand {hiddenUp()} upstream caller(s)
                                </title>
                                <rect
                                  width={26}
                                  height={18}
                                  rx={9}
                                  fill={isLight() ? "#ffffff" : "#252526"}
                                  stroke={nodeStroke()}
                                  stroke-width={1}
                                />
                                <text
                                  x={13}
                                  y={12}
                                  text-anchor="middle"
                                  fill={isLight() ? "#111318" : "#e0e0e0"}
                                  font-family="ui-monospace, monospace"
                                  font-size="9.5"
                                  font-weight="600"
                                >
                                  +{hiddenUp()}
                                </text>
                              </g>
                            </Show>

                            {/* Expand downstream chip (+N on right edge) */}
                            <Show when={hiddenDown() > 0}>
                              <g
                                transform={`translate(${bn.w - 12}, ${bn.h / 2 - 9})`}
                                onPointerDown={(e) => e.stopPropagation()}
                                onClick={(e) => toggleExpandDown(bn.node.id, e)}
                                class="cursor-pointer"
                              >
                                <title>
                                  Expand {hiddenDown()} downstream target(s)
                                </title>
                                <rect
                                  width={26}
                                  height={18}
                                  rx={9}
                                  fill={isLight() ? "#ffffff" : "#252526"}
                                  stroke={nodeStroke()}
                                  stroke-width={1}
                                />
                                <text
                                  x={13}
                                  y={12}
                                  text-anchor="middle"
                                  fill={isLight() ? "#111318" : "#e0e0e0"}
                                  font-family="ui-monospace, monospace"
                                  font-size="9.5"
                                  font-weight="600"
                                >
                                  +{hiddenDown()}
                                </text>
                              </g>
                            </Show>
                          </g>
                        );
                      }}
                    </For>
                  </>
                );
              }}
            </Show>

            {/* MODE B2: Standard End-to-End Flow Graph */}
            <Show when={flowLayout()}>
              {(fl) => (
                <>
                  {/* Edges */}
                  <For each={fl().edges}>
                    {(pe) => {
                      const eKey = edgeIdKey(pe.edge);
                      const hl = highlightedSet();
                      const hlEdges = highlightedEdgeKeys();
                      const active = () => {
                        if (hlEdges) return hlEdges.has(eKey);
                        return !hl || (hl.has(pe.edge.from) && hl.has(pe.edge.to));
                      };
                      const isEdgeSel = () =>
                        !!selectedEdge() && edgeIdKey(selectedEdge()!) === eKey;
                      const isEdgeHov = () => hoveredEdgeKey() === eKey;
                      const showDiff = () => isChangedDiffView() && !!pe.edge.diff;
                      const color = () => {
                        if (showDiff()) {
                          if (pe.edge.diff === "added") {
                            return isLight() ? "#1a7f37" : "#73c991";
                          }
                          if (pe.edge.diff === "removed") {
                            return isLight() ? "#cf222e" : "#f14c4c";
                          }
                        }
                        return edgeColor({ ...pe.edge, diff: undefined }, isLight());
                      };
                      const marker = () => {
                        if (showDiff()) {
                          if (pe.edge.diff === "added") return "url(#flow-arrow-added)";
                          if (pe.edge.diff === "removed") return "url(#flow-arrow-removed)";
                        }
                        return pe.edge.kind === "emits" || pe.edge.kind === "consumes"
                          ? "url(#flow-arrow-async)"
                          : pe.edge.kind === "spawns"
                            ? "url(#flow-arrow-spawn)"
                            : pe.edge.kind === "mutates"
                              ? "url(#flow-arrow-mut)"
                              : pe.edge.kind === "posts_ledger"
                                ? "url(#flow-arrow-ledger)"
                                : "url(#flow-arrow-sync)";
                      };
                      const isDashed = () =>
                        pe.edge.async_edge || (showDiff() && pe.edge.diff === "removed");
                      const edgePrefix = () =>
                        showDiff()
                          ? pe.edge.diff === "added"
                            ? "+ "
                            : pe.edge.diff === "removed"
                              ? "− "
                              : ""
                          : "";
                      return (
                        <g
                          data-edge-hit="true"
                          class="cursor-pointer"
                          style={{
                            opacity: active() || isEdgeHov() ? 1 : 0.24,
                            transition: "opacity 120ms ease",
                          }}
                          onMouseEnter={() => setHoveredEdgeKey(eKey)}
                          onMouseLeave={() =>
                            setHoveredEdgeKey((prev) => (prev === eKey ? null : prev))
                          }
                          onPointerDown={(e) => e.stopPropagation()}
                          onClick={(e) => handleEdgeClick(pe.edge, e)}
                        >
                          {/* Wide transparent hit area so clicking arrows is effortless */}
                          <path
                            d={pe.path}
                            fill="none"
                            stroke="transparent"
                            stroke-width={14}
                          />
                          <path
                            d={pe.path}
                            fill="none"
                            stroke={
                              isEdgeSel()
                                ? isLight()
                                  ? "#005fb8"
                                  : "#4fc1ff"
                                : color()
                            }
                            stroke-width={
                              showDiff()
                                ? isEdgeSel() || isEdgeHov()
                                  ? 4.0
                                  : 3.4
                                : isEdgeSel() || isEdgeHov()
                                  ? 2.8
                                  : pe.edge.async_edge
                                    ? 1.5
                                    : 1.4
                            }
                            stroke-dasharray={
                              isDashed() ? (showDiff() ? "8 5" : "5 4") : undefined
                            }
                            stroke-opacity={
                              active() || isEdgeHov()
                                ? showDiff() || isEdgeSel() || isEdgeHov()
                                  ? 1
                                  : isChangedDiffView()
                                    ? 0.72
                                    : 0.8
                                : 0.3
                            }
                            marker-end={marker()}
                          />
                          <Show when={pe.edge.label || edgePrefix()}>
                            {(_) => {
                              const rawLbl = pe.edge.label ?? "";
                              const shortLbl = () => {
                                let s = rawLbl;
                                const commaSub = s.indexOf(", sub:");
                                if (commaSub !== -1) s = s.slice(0, commaSub);
                                if (s.length > 22) s = `${s.slice(0, 21)}…`;
                                const pfx = edgePrefix();
                                return s ? `${pfx}${s}` : pfx.trim();
                              };
                              return (
                                <g
                                  transform={`translate(${pe.labelX}, ${pe.labelY - 7})`}
                                >
                                  <title>
                                    {showDiff()
                                      ? `[${pe.edge.diff}] ${rawLbl} — click to inspect edge`
                                      : `${rawLbl || pe.edge.kind} — click to inspect edge`}
                                  </title>
                                  <rect
                                    x={-(shortLbl().length * 3.1 + 6)}
                                    y={-8}
                                    width={shortLbl().length * 6.2 + 12}
                                    height={15}
                                    rx={3}
                                    fill={isLight() ? "#f7f8fa" : "#141414"}
                                    fill-opacity="0.94"
                                    stroke={
                                      showDiff() || isEdgeSel() || isEdgeHov()
                                        ? isEdgeSel()
                                          ? isLight()
                                            ? "#005fb8"
                                            : "#4fc1ff"
                                          : color()
                                        : "none"
                                    }
                                    stroke-width={showDiff() ? 1.5 : 0.9}
                                  />
                                  <text
                                    text-anchor="middle"
                                    y={3}
                                    fill={
                                      isEdgeSel()
                                        ? isLight()
                                          ? "#005fb8"
                                          : "#4fc1ff"
                                        : color()
                                    }
                                    font-family="ui-monospace, monospace"
                                    font-size="9.5"
                                    font-weight={
                                      showDiff() || isEdgeSel() ? "600" : "400"
                                    }
                                  >
                                    {shortLbl()}
                                  </text>
                                </g>
                              );
                            }}
                          </Show>
                        </g>
                      );
                    }}
                  </For>

                  {/* Nodes */}
                  <For each={fl().nodes}>
                    {(pn) => {
                      const style = () => styleForNode(pn.node, isLight());
                      const dv = () =>
                        isChangedDiffView()
                          ? diffVisual(pn.node.diff, isLight())
                          : null;
                      const isRoot = () => pn.node.id === props.rootId;
                      const isSel = () => selectedNodeId() === pn.node.id;
                      const waypointIdx = () => shiftWaypoints().indexOf(pn.node.id);
                      const isWaypoint = () => waypointIdx() !== -1;
                      const hl = highlightedSet();
                      const dimmed = () => !!(hl && !hl.has(pn.node.id));
                      const touched = () =>
                        isChangedDiffView() &&
                        !dv() &&
                        !!(
                          props.changedSpecPaths &&
                          pn.node.spec_path &&
                          props.changedSpecPaths.has(pn.node.spec_path)
                        );
                      const cardFill = () => dv()?.fill ?? style().fill;
                      const cardStroke = () => dv()?.color ?? style().stroke;
                      const hiddenDown = () =>
                        sliced()?.hiddenDownstream.get(pn.node.id) ?? 0;
                      const hiddenUp = () =>
                        sliced()?.hiddenUpstream.get(pn.node.id) ?? 0;

                      return (
                        <g
                          data-node-card="true"
                          transform={`translate(${pn.x}, ${pn.y})`}
                          class="cursor-pointer"
                          style={{
                            opacity: dimmed() ? 0.34 : 1,
                            transition: "opacity 120ms ease",
                          }}
                          onMouseEnter={() => setHoveredId(pn.node.id)}
                          onMouseLeave={() => setHoveredId(null)}
                          onClick={(e) => handleNodeClick(pn.node, e)}
                          onDblClick={(e) => handleNodeDoubleClick(pn.node, e)}
                        >
                          {/* Thick Diff / Root / Waypoint outer halo */}
                          <Show when={dv() || isRoot() || isWaypoint()}>
                            <rect
                              x={dv() ? -4.5 : -3}
                              y={dv() ? -4.5 : -3}
                              width={pn.w + (dv() ? 9 : 6)}
                              height={pn.h + (dv() ? 9 : 6)}
                              rx={style().pill ? 19 : 10}
                              fill="none"
                              stroke={
                                isWaypoint()
                                  ? isLight()
                                    ? "#005fb8"
                                    : "#4fc1ff"
                                  : dv()
                                    ? dv()!.color
                                    : cardStroke()
                              }
                              stroke-width={dv() ? 3.5 : isWaypoint() ? 2 : 1.5}
                              stroke-opacity={
                                dv() ? 0.24 : isWaypoint() ? 0.75 : 0.45
                              }
                            />
                          </Show>

                          <rect
                            width={pn.w}
                            height={pn.h}
                            rx={style().pill ? 15 : 6}
                            fill={cardFill()}
                            stroke={
                              isSel() || isWaypoint()
                                ? isLight()
                                  ? "#005fb8"
                                  : "#ffffff"
                                : cardStroke()
                            }
                            stroke-width={
                              dv()
                                ? 3.4
                                : isSel() || isRoot() || isWaypoint()
                                  ? 1.9
                                  : 1.15
                            }
                            stroke-dasharray={
                              dv() && pn.node.diff === "removed"
                                ? "7 4"
                                : undefined
                            }
                            stroke-opacity={
                              isSel() || isRoot() || isWaypoint() || dv()
                                ? 1
                                : 0.72
                            }
                          />

                          {/* Left accent bar on rectangular cards */}
                          <Show when={!style().pill}>
                            <rect
                              x={0}
                              y={0}
                              width={dv() ? 5.5 : 3.5}
                              height={pn.h}
                              rx={2}
                              fill={dv()?.color ?? style().color}
                            />
                          </Show>

                          {/* Shift+Click numbered waypoint badge */}
                          <Show when={isWaypoint()}>
                            <g transform="translate(-8, -8)">
                              <circle
                                cx={8}
                                cy={8}
                                r={9}
                                fill={isLight() ? "#005fb8" : "#0078d4"}
                                stroke={isLight() ? "#ffffff" : "#141414"}
                                stroke-width={1.5}
                              />
                              <text
                                x={8}
                                y={11.5}
                                text-anchor="middle"
                                fill="#ffffff"
                                font-family="ui-monospace, monospace"
                                font-size="10"
                                font-weight="700"
                              >
                                {waypointIdx() + 1}
                              </text>
                            </g>
                          </Show>

                          {/* Unified DomainSymbol + Top badge */}
                          <DomainSymbolSvg
                            kind={pn.node.kind}
                            color={dv()?.color ?? style().color}
                            x={style().pill ? 12 : 10}
                            y={6}
                            size={11.5}
                          />
                          <text
                            x={style().pill ? 27 : 25}
                            y={15}
                            fill={style().color}
                            font-family="ui-monospace, monospace"
                            font-size="9.5"
                            opacity="0.92"
                          >
                            {style().badge.length > 29
                              ? `${style().badge.slice(0, 28)}…`
                              : style().badge}
                          </text>

                          {/* Diff status pill (+ / ~ / -) */}
                          <Show when={dv()}>
                            {(d) => (
                              <g transform={`translate(${pn.w - 22}, 4)`}>
                                <rect
                                  width={17}
                                  height={16}
                                  rx={4}
                                  fill={d().color}
                                />
                                <text
                                  x={8.5}
                                  y={12}
                                  text-anchor="middle"
                                  fill={isLight() ? "#ffffff" : "#111318"}
                                  font-family="ui-monospace, monospace"
                                  font-size="11.5"
                                  font-weight="800"
                                >
                                  {d().letter}
                                </text>
                              </g>
                            )}
                          </Show>

                          {/* Fallback file-touched dot when no node-level diff */}
                          <Show when={touched()}>
                            <circle
                              cx={pn.w - 10}
                              cy={11}
                              r={3.5}
                              fill={isLight() ? "#9a6700" : "#e2c08d"}
                            />
                          </Show>

                          {/* Subtitle (service name on service_op) */}
                          <Show when={pn.subtitleLine}>
                            {(sub) => (
                              <text
                                x={style().pill ? 14 : 12}
                                y={30}
                                fill={isLight() ? "#57606a" : "#9da5b4"}
                                font-family="ui-monospace, monospace"
                                font-size="10"
                              >
                                {sub().length > 34
                                  ? `${sub().slice(0, 33)}…`
                                  : sub()}
                              </text>
                            )}
                          </Show>

                          {/* Primary label */}
                          <text
                            x={style().pill ? 14 : 12}
                            y={pn.subtitleLine ? 46 : 34}
                            fill={
                              dv() && pn.node.diff === "removed"
                                ? isLight()
                                  ? "#a40e26"
                                  : "#f4a1a1"
                                : isLight()
                                  ? "#111318"
                                  : "#f3f3f3"
                            }
                            text-decoration={
                              dv() && pn.node.diff === "removed"
                                ? "line-through"
                                : undefined
                            }
                            font-family="ui-monospace, monospace"
                            font-size="11.5"
                            font-weight="600"
                          >
                            {middleTruncateNode(pn.titleLine, 40)}
                          </text>

                          {/* Expand upstream chip (+N on left edge) */}
                          <Show when={hiddenUp() > 0}>
                            <g
                              transform={`translate(-14, ${pn.h / 2 - 9})`}
                              onPointerDown={(e) => e.stopPropagation()}
                              onClick={(e) => toggleExpandUp(pn.node.id, e)}
                              class="cursor-pointer"
                            >
                              <title>Expand {hiddenUp()} upstream caller(s)</title>
                              <rect
                                width={26}
                                height={18}
                                rx={9}
                                fill={isLight() ? "#ffffff" : "#252526"}
                                stroke={style().stroke}
                                stroke-width={1}
                              />
                              <text
                                x={13}
                                y={12}
                                text-anchor="middle"
                                fill={isLight() ? "#111318" : "#e0e0e0"}
                                font-family="ui-monospace, monospace"
                                font-size="9.5"
                                font-weight="600"
                              >
                                +{hiddenUp()}
                              </text>
                            </g>
                          </Show>

                          {/* Expand downstream chip (+N on right edge) */}
                          <Show when={hiddenDown() > 0}>
                            <g
                              transform={`translate(${pn.w - 12}, ${pn.h / 2 - 9})`}
                              onPointerDown={(e) => e.stopPropagation()}
                              onClick={(e) => toggleExpandDown(pn.node.id, e)}
                              class="cursor-pointer"
                            >
                              <title>Expand {hiddenDown()} downstream target(s)</title>
                              <rect
                                width={26}
                                height={18}
                                rx={9}
                                fill={isLight() ? "#ffffff" : "#252526"}
                                stroke={style().stroke}
                                stroke-width={1}
                              />
                              <text
                                x={13}
                                y={12}
                                text-anchor="middle"
                                fill={isLight() ? "#111318" : "#e0e0e0"}
                                font-family="ui-monospace, monospace"
                                font-size="9.5"
                                font-weight="600"
                              >
                                +{hiddenDown()}
                              </text>
                            </g>
                          </Show>
                        </g>
                      );
                    }}
                  </For>
                </>
              )}
            </Show>
          </g>
        </svg>

        {/* Floating Reset & Shift+Click Hint pill */}
        <Show when={hasCustomViewState()}>
          <div
            data-graph-toolbar="true"
            class="absolute top-3 left-3 flex flex-wrap items-center gap-1.5"
          >
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                resetViewState();
              }}
              class="inline-flex items-center gap-1.5 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg-sidebar)]/95 px-2.5 py-1 font-mono text-[11px] text-[var(--vscode-fg-bright)] shadow-lg backdrop-blur transition hover:border-[var(--vscode-accent)]"
              title="Clear selection & collapse expansions (Esc)"
            >
              <X class="h-3 w-3 text-[var(--vscode-fg-muted)]" />
              <span>
                {expandedDown().size > 0 || expandedUp().size > 0
                  ? "Reset view"
                  : "Clear focus"}
              </span>
            </button>
            <Show when={shiftWaypoints().length === 1}>
              <span class="rounded border border-[var(--vscode-accent)]/40 bg-[var(--vscode-bg-sidebar)]/95 px-2.5 py-1 font-mono text-[11px] text-[var(--vscode-fg)] shadow-lg backdrop-blur">
                Shift+Click another node to trace all paths from{" "}
                <strong class="text-[var(--vscode-fg-bright)]">
                  {props.index.nodeById
                    .get(shiftWaypoints()[0])
                    ?.label.split("::")
                    .pop() ?? "node"}
                </strong>
              </span>
            </Show>
          </div>
        </Show>

        {/* Legend pill (bottom-left, hides extra hint text when right trace pane is open) */}
        <div
          data-graph-toolbar="true"
          class="pointer-events-none absolute bottom-3 left-3 hidden items-center gap-3 rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg-sidebar)]/92 px-2.5 py-1 font-mono text-[10px] text-[var(--vscode-fg-muted)] backdrop-blur xl:flex"
        >
          <span class="flex items-center gap-1">
            <span class="inline-block h-[1.5px] w-3.5 bg-[#7c98b6]" />
            sync
          </span>
          <span class="flex items-center gap-1">
            <span class="inline-block w-3.5 border-t border-dashed border-[#ce9178]" />
            async
          </span>
          <Show when={isChangedDiffView()}>
            <span class="flex items-center gap-2 border-l border-[var(--vscode-border-strong)] pl-2.5">
              <span class="text-[#73c991]">+ added</span>
              <span class="text-[#e2c08d]">~ modified</span>
              <span class="text-[#f14c4c]">− removed</span>
            </span>
          </Show>
          <Show when={!showRightTracePane()}>
            <span class="opacity-65">
              Click arrow · Shift+Click paths · ⌘+Click spec
            </span>
          </Show>
        </div>

        {/* Floating Zoom/Fit/Fullscreen Toolbar */}
        <div
          data-graph-toolbar="true"
          class="absolute right-3 bottom-3 flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg-sidebar)]/95 p-1 shadow-lg backdrop-blur"
        >
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              zoomAroundCenter(1 / 1.2);
            }}
            class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Zoom Out"
          >
            <ZoomOut class="h-3.5 w-3.5" />
          </button>
          <span class="min-w-[38px] text-center font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
            {Math.round(scale() * 100)}%
          </span>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              zoomAroundCenter(1.2);
            }}
            class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Zoom In"
          >
            <ZoomIn class="h-3.5 w-3.5" />
          </button>
          <div class="mx-0.5 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              fitView();
            }}
            class="rounded px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Fit Graph"
          >
            Fit
          </button>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              resetZoom100();
            }}
            class="rounded px-1.5 py-0.5 font-mono text-[10.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title="100% Zoom"
          >
            100%
          </button>
          <div class="mx-0.5 h-3.5 w-[1px] bg-[var(--vscode-border-strong)]" />
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              setFullscreen((v) => !v);
            }}
            class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title={fullscreen() ? "Exit Fullscreen (Esc)" : "Fullscreen"}
          >
            <Show
              when={fullscreen()}
              fallback={<Maximize2 class="h-3.5 w-3.5" />}
            >
              <Minimize2 class="h-3.5 w-3.5" />
            </Show>
          </button>
        </div>
        </div>

        {/* Right Outline-slot Flow Trace Pane (opens on arrow click or Shift+Click multi-node) */}
        <Show when={showRightTracePane()}>
          <FlowTracePane
            index={props.index}
            diffViewMode={isDiffGraph() ? diffViewMode() : undefined}
            selectedEdge={selectedEdge()}
            fromNode={
              selectedEdge()
                ? props.index.nodeById.get(selectedEdge()!.from) ?? null
                : null
            }
            toNode={
              selectedEdge()
                ? props.index.nodeById.get(selectedEdge()!.to) ?? null
                : null
            }
            multiPath={multiPathResult()}
            activePathIdx={activePathIdx()}
            canReturnToPaths={savedWaypointsForBack().length >= 2}
            onReturnToPaths={() => {
              const saved = savedWaypointsForBack();
              setSelectedEdge(null);
              setShiftWaypoints(saved);
              setSavedWaypointsForBack([]);
            }}
            onSelectPathIdx={setActivePathIdx}
            onFocusNode={(id) => {
              setSelectedEdge(null);
              setShiftWaypoints([]);
              setSavedWaypointsForBack([]);
              props.onFocusNode(id);
            }}
            onOpenSpec={props.onOpenSpec}
            onSelectEdge={(edge) => {
              if (shiftWaypoints().length >= 2) {
                setSavedWaypointsForBack(shiftWaypoints());
              }
              setShiftWaypoints([]);
              setSelectedNodeId(null);
              setSelectedEdge(edge);
            }}
            onClear={() => {
              setSelectedEdge(null);
              setShiftWaypoints([]);
              setSavedWaypointsForBack([]);
              setHoveredEdgeKey(null);
            }}
          />
        </Show>
      </div>

      {/* Slim Bottom Inspector Strip for Selected Node */}
      <Show when={selectedNode()}>
        {(sn) => {
          const st = () => styleForNode(sn(), isLight());
          const hDown = () => sliced()?.hiddenDownstream.get(sn().id) ?? 0;
          const hUp = () => sliced()?.hiddenUpstream.get(sn().id) ?? 0;
          return (
            <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-[var(--vscode-border-strong)] bg-[#1c1c1c] px-3 py-2 font-mono text-[11.5px]">
              <div class="flex min-w-0 items-center gap-2">
                <Show when={diffVisual(sn().diff, isLight())}>
                  {(d) => (
                    <span
                      class="shrink-0 rounded px-1.5 py-[1px] text-[10px] font-semibold uppercase"
                      style={{
                        color: d().color,
                        background: `${d().color}24`,
                      }}
                    >
                      {d().label}
                    </span>
                  )}
                </Show>
                <span
                  class="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-[1px] text-[10px] font-semibold"
                  style={{
                    color: st().color,
                    background: `${st().color}1f`,
                  }}
                >
                  <DomainSymbol kind={sn().kind} color={st().color} size={11} />
                  <span>{st().badge}</span>
                </span>
                <span class="truncate font-semibold text-[var(--vscode-fg-bright)]">
                  {sn().label}
                </span>
                <Show when={sn().detail && sn().kind !== "effect"}>
                  <span class="hidden truncate text-[10.5px] text-[var(--vscode-fg-muted)] lg:inline">
                    {sn().detail}
                  </span>
                </Show>
              </div>

              <div class="flex shrink-0 items-center gap-1.5">
                <Show when={hUp() > 0}>
                  <button
                    type="button"
                    onClick={() => toggleExpandUp(sn().id)}
                    class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-1 text-[11px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                  >
                    <Plus class="h-3 w-3" />
                    <span>Upstream ({hUp()})</span>
                  </button>
                </Show>
                <Show when={hDown() > 0}>
                  <button
                    type="button"
                    onClick={() => toggleExpandDown(sn().id)}
                    class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-1 text-[11px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                  >
                    <Plus class="h-3 w-3" />
                    <span>Expand ({hDown()})</span>
                  </button>
                </Show>
                <Show when={sn().id !== props.rootId}>
                  <button
                    type="button"
                    onClick={() => props.onFocusNode(sn().id)}
                    class="inline-flex items-center gap-1 rounded border border-[#c586c0]/45 bg-[#c586c0]/15 px-2.5 py-1 text-[11px] text-[#e5b5e2] transition hover:bg-[#c586c0]/25 hover:text-white"
                  >
                    <ArrowRight class="h-3 w-3" />
                    <span>Focus flow here</span>
                  </button>
                </Show>
                <Show when={sn().spec_path}>
                  <button
                    type="button"
                    onClick={() => props.onOpenSpec(sn())}
                    class="inline-flex items-center gap-1 rounded border border-[var(--vscode-accent)]/50 bg-[var(--vscode-accent)]/15 px-2.5 py-1 text-[11px] text-[#9cdcfe] transition hover:bg-[var(--vscode-accent)]/25 hover:text-white"
                  >
                    <span>Open in File Explorer</span>
                    <ExternalLink class="h-3 w-3" />
                  </button>
                </Show>
                <button
                  type="button"
                  onClick={() => setSelectedNodeId(null)}
                  class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
                  title="Close"
                >
                  <X class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          );
        }}
      </Show>

      {/* Slim Bottom Inspector Strip for Selected ProcessPlan Phase */}
      <Show when={selectedPhase()}>
        {(ph) => {
          const targetNode = () =>
            ph().target_job_id
              ? props.index.nodeById.get(ph().target_job_id!) ?? null
              : null;
          return (
            <div class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t border-[var(--vscode-border-strong)] bg-[#1c1c1c] px-3 py-2 font-mono text-[11.5px]">
              <div class="flex min-w-0 items-center gap-2">
                <span
                  class="shrink-0 rounded px-1.5 py-[1px] text-[10px] font-semibold"
                  style={{
                    color: ph().blocking ? "#dcdcaa" : "#4ec9b0",
                    background: ph().blocking ? "#dcdcaa1f" : "#4ec9b01f",
                  }}
                >
                  {ph().blocking ? "blocking phase" : "non-blocking phase"}
                </span>
                <span class="truncate font-semibold text-[var(--vscode-fg-bright)]">
                  {ph().name}
                </span>
                <Show when={ph().target_label}>
                  <span class="truncate text-[10.5px] text-[#b180d7]">
                    → {ph().target_label}
                  </span>
                </Show>
              </div>

              <div class="flex shrink-0 items-center gap-1.5">
                <Show when={ph().target_job_id}>
                  {(jid) => (
                    <button
                      type="button"
                      onClick={() => props.onFocusNode(jid())}
                      class="inline-flex items-center gap-1 rounded border border-[#c586c0]/45 bg-[#c586c0]/15 px-2.5 py-1 text-[11px] text-[#e5b5e2] transition hover:bg-[#c586c0]/25 hover:text-white"
                    >
                      <ArrowRight class="h-3 w-3" />
                      <span>Trace job flow</span>
                    </button>
                  )}
                </Show>
                <Show when={targetNode()?.spec_path}>
                  <button
                    type="button"
                    onClick={() => targetNode() && props.onOpenSpec(targetNode()!)}
                    class="inline-flex items-center gap-1 rounded border border-[var(--vscode-accent)]/50 bg-[var(--vscode-accent)]/15 px-2.5 py-1 text-[11px] text-[#9cdcfe] transition hover:bg-[var(--vscode-accent)]/25 hover:text-white"
                  >
                    <span>Open job in File Explorer</span>
                    <ExternalLink class="h-3 w-3" />
                  </button>
                </Show>
                <button
                  type="button"
                  onClick={() => setSelectedPhaseName(null)}
                  class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
                >
                  <X class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          );
        }}
      </Show>
    </div>
  );
}
