import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { useLocation, useNavigate } from "@tanstack/solid-router";
import dagre from "@dagrejs/dagre";
import {
  ChevronDown,
  ChevronRight,
  Maximize2,
  X,
  ZoomIn,
  ZoomOut,
} from "@/components/icons";
import { diffTokens, type DiffStatus, type ParseMode } from "@/lib/entity-diff-parser";
import { tokenizeRustLine } from "@/lib/rust-format";
import {
  parseServiceSpec,
  type ParsedServiceDep,
  type ParsedServiceOp,
  type ParsedServiceStep,
  type ServiceDepKind,
} from "@/lib/service-diff-parser";
import { FlowJumpButton } from "./FlowJumpButton";
import { navigateToSymbol, SymbolText } from "./SymbolText";
import { useWorkbench, type SymbolOrigin } from "@/lib/workbench";

interface ServiceVisualDiffProps {
  relPath: string;
  content: string;
  mode: ParseMode;
  /** Full base+diff spec content so the Service Flow graph stays complete even when `In context` is off. */
  fullContent?: string;
  /** Invoked if user clicks an op in the flow graph that isn't visible in compact diff mode. */
  onEnsureFullContext?: () => void;
}

const DEP_KIND_STYLE: Record<
  ServiceDepKind,
  {
    stroke: string;
    hiStroke: string;
    fill: string;
    hiFill: string;
    text: string;
    badgeBg: string;
    label: string;
  }
> = {
  repo: {
    stroke: "#4ec9b0",
    hiStroke: "#5eead4",
    fill: "rgba(78, 201, 176, 0.10)",
    hiFill: "rgba(78, 201, 176, 0.22)",
    text: "#7ee7d2",
    badgeBg: "rgba(78, 201, 176, 0.14)",
    label: "repo",
  },
  service: {
    stroke: "#569cd6",
    hiStroke: "#79c0ff",
    fill: "rgba(86, 156, 214, 0.10)",
    hiFill: "rgba(86, 156, 214, 0.22)",
    text: "#9cdcfe",
    badgeBg: "rgba(86, 156, 214, 0.14)",
    label: "service",
  },
  ledger: {
    stroke: "#89b478",
    hiStroke: "#a7d494",
    fill: "rgba(137, 180, 120, 0.10)",
    hiFill: "rgba(137, 180, 120, 0.22)",
    text: "#b5cea8",
    badgeBg: "rgba(137, 180, 120, 0.15)",
    label: "ledger",
  },
  dep: {
    stroke: "#a39660",
    hiStroke: "#e2c08d",
    fill: "rgba(215, 186, 125, 0.09)",
    hiFill: "rgba(215, 186, 125, 0.20)",
    text: "#dcdcaa",
    badgeBg: "rgba(215, 186, 125, 0.13)",
    label: "dep",
  },
};

function buildSmoothPath(points: { x: number; y: number }[]): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M ${points[0].x} ${points[0].y}`;
  if (points.length === 2) {
    return `M ${points[0].x} ${points[0].y} L ${points[1].x} ${points[1].y}`;
  }
  let d = `M ${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const prev = points[i - 1];
    const curr = points[i];
    const next = points[i + 1];
    const v1x = curr.x - prev.x;
    const v1y = curr.y - prev.y;
    const len1 = Math.hypot(v1x, v1y) || 1;
    const v2x = next.x - curr.x;
    const v2y = next.y - curr.y;
    const len2 = Math.hypot(v2x, v2y) || 1;
    const r = Math.min(12, len1 / 2, len2 / 2);
    d += ` L ${curr.x - (v1x / len1) * r} ${curr.y - (v1y / len1) * r} Q ${curr.x} ${curr.y} ${curr.x + (v2x / len2) * r} ${curr.y + (v2y / len2) * r}`;
  }
  const last = points[points.length - 1];
  d += ` L ${last.x} ${last.y}`;
  return d;
}

function RustStepLine(props: {
  line: string;
  relPath: string;
  origin: SymbolOrigin;
  dimColor?: string;
}) {
  const tokens = createMemo(() => tokenizeRustLine(props.line));
  return (
    <>
      <For each={tokens()}>
        {(tok) => {
          if (tok.kind === "ident") {
            return (
              <SymbolText
                text={tok.text}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[#4ec9b0]"
              />
            );
          }
          const color =
            tok.kind === "keyword"
              ? "#c586c0"
              : tok.kind === "self"
                ? "#569cd6"
                : tok.kind === "macro"
                  ? "#dcdcaa"
                  : tok.kind === "string"
                    ? "#ce9178"
                    : tok.kind === "number"
                      ? "#b5cea8"
                      : props.dimColor;
          return <span style={color ? { color } : undefined}>{tok.text}</span>;
        }}
      </For>
    </>
  );
}

function InlineParamDiff(props: {
  oldText: string;
  newText: string;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const chunks = createMemo(() => diffTokens(props.oldText, props.newText));
  return (
    <span class="break-words font-mono text-[11.5px]">
      <For each={chunks()}>
        {(ch) => (
          <Show
            when={ch.op !== " "}
            fallback={
              <SymbolText
                text={ch.text}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[var(--vscode-fg-muted)]"
              />
            }
          >
            <SymbolText
              text={ch.text}
              relPath={props.relPath}
              origin={props.origin}
              class={
                ch.op === "+"
                  ? "rounded-[2px] bg-[#2ea043]/25 px-0.5 text-[#7ee787]"
                  : "rounded-[2px] bg-[#f85149]/20 px-0.5 text-[#ffa198] line-through"
              }
            />
          </Show>
        )}
      </For>
    </span>
  );
}

interface GraphViewportProps {
  graphWidth: number;
  graphHeight: number;
  isFullscreen: boolean;
  title: string;
  onRequestFullscreen?: () => void;
  onCloseFullscreen?: () => void;
  children: any;
}

function ServiceGraphViewport(props: GraphViewportProps) {
  let containerRef: HTMLDivElement | undefined;
  const [scale, setScale] = createSignal(1);
  const [tx, setTx] = createSignal(0);
  const [ty, setTy] = createSignal(0);
  const [panning, setPanning] = createSignal(false);
  const [hasInteracted, setHasInteracted] = createSignal(false);
  const [viewportSize, setViewportSize] = createSignal({ w: 0, h: 0 });
  let dragStart = { x: 0, y: 0, tx: 0, ty: 0 };

  const MIN_SCALE = 0.2;
  const MAX_SCALE = 2.6;
  const clamp = (s: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, s));

  const inlineHeight = () =>
    Math.min(500, Math.max(220, Math.round(props.graphHeight + 48)));

  const fitToContainer = () => {
    const el = containerRef;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const w = rect.width;
    const h = rect.height;
    if (w <= 0 || h <= 0) return;
    const pad = 20;
    const fitS = clamp(
      Math.min(
        (w - pad * 2) / Math.max(1, props.graphWidth),
        (h - pad * 2) / Math.max(1, props.graphHeight),
        1,
      ),
    );
    setScale(fitS);
    setTx((w - props.graphWidth * fitS) / 2);
    setTy((h - props.graphHeight * fitS) / 2);
  };

  const reset100 = () => {
    const el = containerRef;
    const w = el?.clientWidth ?? 800;
    const h = el?.clientHeight ?? inlineHeight();
    setScale(1);
    setTx((w - props.graphWidth) / 2);
    setTy(Math.max(16, (h - props.graphHeight) / 2));
    setHasInteracted(true);
  };

  const zoomAt = (nextRaw: number, cx: number, cy: number) => {
    const prev = scale();
    const next = clamp(nextRaw);
    if (next === prev) return;
    const ratio = next / prev;
    setTx(cx - (cx - tx()) * ratio);
    setTy(cy - (cy - ty()) * ratio);
    setScale(next);
    setHasInteracted(true);
  };

  const zoomByCenter = (factor: number) => {
    const el = containerRef;
    zoomAt(
      scale() * factor,
      (el?.clientWidth ?? 800) / 2,
      (el?.clientHeight ?? inlineHeight()) / 2,
    );
  };

  createEffect(() => {
    const el = containerRef;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const { width, height } = entry.contentRect;
        if (width > 0 && height > 0) setViewportSize({ w: width, h: height });
      }
    });
    ro.observe(el);
    onCleanup(() => ro.disconnect());
  });

  createEffect(() => {
    const gw = props.graphWidth;
    const gh = props.graphHeight;
    const vs = viewportSize();
    if (gw > 0 && gh > 0 && vs.w > 0 && vs.h > 0 && !hasInteracted()) {
      fitToContainer();
    }
  });

  let lastDims = "";
  createEffect(() => {
    const key = `${Math.round(props.graphWidth)}x${Math.round(props.graphHeight)}`;
    if (lastDims && key !== lastDims) setHasInteracted(false);
    lastDims = key;
  });

  createEffect(() => {
    const el = containerRef;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const rect = el.getBoundingClientRect();
      const factor = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0022));
      zoomAt(scale() * factor, e.clientX - rect.left, e.clientY - rect.top);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    onCleanup(() => el.removeEventListener("wheel", onWheel));
  });

  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement | null)?.closest("[data-svc-node], [data-graph-toolbar], button")) {
      return;
    }
    setPanning(true);
    setHasInteracted(true);
    dragStart = { x: e.clientX, y: e.clientY, tx: tx(), ty: ty() };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e: PointerEvent) => {
    if (!panning()) return;
    setTx(dragStart.tx + (e.clientX - dragStart.x));
    setTy(dragStart.ty + (e.clientY - dragStart.y));
  };

  const onPointerUp = (e: PointerEvent) => {
    if (!panning()) return;
    setPanning(false);
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  };

  return (
    <div
      class={
        props.isFullscreen
          ? "fixed inset-0 z-50 flex flex-col bg-[#141414]"
          : "relative overflow-hidden rounded border border-[var(--vscode-border)] bg-[#161616]"
      }
      style={props.isFullscreen ? undefined : { height: `${inlineHeight()}px` }}
    >
      <Show when={props.isFullscreen}>
        <div class="flex h-[36px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#181818] px-4 font-mono text-[11.5px]">
          <div class="flex items-center gap-2">
            <span class="font-semibold text-[var(--vscode-fg-bright)]">{props.title}</span>
            <span class="text-[var(--vscode-fg-subtle)]">Service Flow</span>
          </div>
          <div class="flex items-center gap-1">
            <button
              type="button"
              onClick={() => zoomByCenter(1 / 1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              <ZoomOut class="h-3.5 w-3.5" />
            </button>
            <span class="min-w-[40px] text-center text-[10.5px] tabular-nums text-[var(--vscode-fg-muted)]">
              {Math.round(scale() * 100)}%
            </span>
            <button
              type="button"
              onClick={() => zoomByCenter(1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              <ZoomIn class="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              onClick={() => {
                setHasInteracted(false);
                fitToContainer();
              }}
              class="ml-1 rounded border border-[var(--vscode-border)] px-1.5 py-0.5 text-[10.5px] text-[var(--vscode-fg-muted)] hover:text-white"
            >
              Fit
            </button>
            <button
              type="button"
              onClick={reset100}
              class="rounded border border-[var(--vscode-border)] px-1.5 py-0.5 text-[10.5px] text-[var(--vscode-fg-muted)] hover:text-white"
            >
              100%
            </button>
            <button
              type="button"
              onClick={props.onCloseFullscreen}
              class="ml-2 rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Close (Esc)"
            >
              <X class="h-4 w-4" />
            </button>
          </div>
        </div>
      </Show>

      <div
        ref={containerRef}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        class={`relative h-full w-full select-none overflow-hidden ${
          panning() ? "cursor-grabbing" : "cursor-grab"
        }`}
        style={{ "touch-action": "none" }}
      >
        <Show when={!props.isFullscreen}>
          <div
            data-graph-toolbar="1"
            onPointerDown={(e) => e.stopPropagation()}
            class="absolute top-2 right-2 z-10 flex items-center gap-0.5 rounded border border-[var(--vscode-border)] bg-[#181818]/90 px-1 py-0.5 font-mono text-[10.5px] backdrop-blur-sm"
          >
            <button
              type="button"
              onClick={() => zoomByCenter(1 / 1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom out"
            >
              <ZoomOut class="h-3 w-3" />
            </button>
            <span class="min-w-[34px] text-center text-[10px] tabular-nums text-[var(--vscode-fg-muted)]">
              {Math.round(scale() * 100)}%
            </span>
            <button
              type="button"
              onClick={() => zoomByCenter(1.25)}
              class="rounded p-1 text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
              title="Zoom in"
            >
              <ZoomIn class="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => {
                setHasInteracted(false);
                fitToContainer();
              }}
              class="rounded px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              Fit
            </button>
            <button
              type="button"
              onClick={reset100}
              class="rounded px-1.5 py-0.5 text-[10px] text-[var(--vscode-fg-muted)] hover:bg-white/[0.08] hover:text-white"
            >
              100%
            </button>
            <Show when={props.onRequestFullscreen}>
              <button
                type="button"
                onClick={props.onRequestFullscreen}
                class="ml-0.5 border-l border-[var(--vscode-border)] py-0.5 pr-0.5 pl-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
                title="Fullscreen"
              >
                <Maximize2 class="h-3 w-3" />
              </button>
            </Show>
          </div>
        </Show>

        <div
          style={{
            transform: `translate3d(${tx()}px, ${ty()}px, 0) scale(${scale()})`,
            "transform-origin": "0 0",
            width: `${props.graphWidth}px`,
            height: `${props.graphHeight}px`,
          }}
        >
          {props.children}
        </div>
      </div>
    </div>
  );
}

function ServiceFlowGraph(props: {
  serviceName: string;
  ops: ParsedServiceOp[];
  queries: ParsedServiceOp[];
  deps: ParsedServiceDep[];
  relPath: string;
  origin: SymbolOrigin;
  highlightedOp: string | null;
  selectedOp: string | null;
  includeQueries: boolean;
  onToggleQueries: (v: boolean) => void;
  onClearSelected: () => void;
  onHoverOp: (name: string | null) => void;
  onSelectOp: (name: string) => void;
}) {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const [hoveredDep, setHoveredDep] = createSignal<string | null>(null);
  const [fullscreen, setFullscreen] = createSignal(false);

  const visibleOps = createMemo(() => {
    if (props.includeQueries || props.ops.length === 0) {
      return [...props.ops, ...props.queries];
    }
    return props.ops;
  });

  const depMap = createMemo(() => new Map(props.deps.map((d) => [d.field, d])));

  const layout = createMemo(() => {
    const ops = visibleOps();
    if (ops.length === 0) {
      return {
        opNodes: [] as { op: ParsedServiceOp; id: string; x: number; y: number; w: number; h: number }[],
        depNodes: [] as { dep: ParsedServiceDep; id: string; x: number; y: number; w: number; h: number }[],
        edges: [] as {
          id: string;
          opName: string;
          depField: string;
          methods: string[];
          status: DiffStatus;
          path: string;
        }[],
        width: 360,
        height: 160,
      };
    }

    const usedDepFields = new Set<string>();
    for (const o of ops) {
      for (const dc of o.depCalls) usedDepFields.add(dc.depField);
    }
    const deps = props.deps.filter((d) => usedDepFields.has(d.field));

    const g = new dagre.graphlib.Graph({ multigraph: true });
    g.setGraph({
      rankdir: "LR",
      nodesep: 14,
      ranksep: 130,
      edgesep: 10,
      marginx: 24,
      marginy: 22,
    });
    g.setDefaultEdgeLabel(() => ({}));

    const OP_H = 30;
    const DEP_H = 38;

    const opWidths = new Map<string, number>();
    for (const o of ops) {
      const id = `op:${o.name}`;
      const prefix = o.status === "added" ? "+ " : o.status === "removed" ? "- " : o.status === "modified" ? "~ " : "";
      const w = Math.max(120, Math.min(260, (prefix.length + o.name.length) * 7.2 + 34));
      opWidths.set(id, w);
      g.setNode(id, { width: w, height: OP_H });
    }

    const depWidths = new Map<string, number>();
    for (const d of deps) {
      const id = `dep:${d.field}`;
      const labelLen = Math.max(d.displayType.length, d.field.length + 6);
      const w = Math.max(132, Math.min(250, labelLen * 7.1 + 28));
      depWidths.set(id, w);
      g.setNode(id, { width: w, height: DEP_H });
    }

    const rawEdges: {
      id: string;
      from: string;
      to: string;
      opName: string;
      depField: string;
      methods: string[];
      status: DiffStatus;
    }[] = [];

    let idx = 0;
    for (const o of ops) {
      for (const dc of o.depCalls) {
        if (!depMap().has(dc.depField)) continue;
        const eid = `e${idx++}`;
        const from = `op:${o.name}`;
        const to = `dep:${dc.depField}`;
        g.setEdge(from, to, {}, eid);
        rawEdges.push({
          id: eid,
          from,
          to,
          opName: o.name,
          depField: dc.depField,
          methods: dc.methods,
          status: dc.status,
        });
      }
    }

    dagre.layout(g);

    const opNodes = ops
      .map((o) => {
        const id = `op:${o.name}`;
        const p = g.node(id);
        if (!p) return null;
        const w = opWidths.get(id) ?? 150;
        return { op: o, id, x: p.x - w / 2, y: p.y - OP_H / 2, w, h: OP_H };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    const depNodes = deps
      .map((d) => {
        const id = `dep:${d.field}`;
        const p = g.node(id);
        if (!p) return null;
        const w = depWidths.get(id) ?? 150;
        return { dep: d, id, x: p.x - w / 2, y: p.y - DEP_H / 2, w, h: DEP_H };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    const edges = rawEdges
      .map((e) => {
        const p = g.edge(e.from, e.to, e.id);
        if (!p?.points?.length) return null;
        return {
          id: e.id,
          opName: e.opName,
          depField: e.depField,
          methods: e.methods,
          status: e.status,
          path: buildSmoothPath(p.points),
        };
      })
      .filter((x): x is NonNullable<typeof x> => x !== null);

    const gm = g.graph();
    return {
      opNodes,
      depNodes,
      edges,
      width: Math.max(360, (gm?.width ?? 600) + 24),
      height: Math.max(160, (gm?.height ?? 240) + 20),
    };
  });

  createEffect(() => {
    if (!fullscreen()) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFullscreen(false);
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const openDepSymbol = (dep: ParsedServiceDep) => {
    // Try resolving the dependency type (or entity name if it's a `*Repo`)
    const candidates = [dep.displayType];
    if (dep.displayType.endsWith("Repo")) {
      candidates.push(dep.displayType.slice(0, -4));
    }
    for (const sym of candidates) {
      const target = wb.resolveSymbolTarget(sym, props.relPath, props.origin);
      if (target) {
        navigateToSymbol(navigate, target);
        return;
      }
    }
  };

  const renderSvg = (idPrefix: string, isModal = false) => {
    const l = layout();
    const activeOp = () => props.highlightedOp;
    const activeDep = () => hoveredDep();
    const hasFilter = () => !!activeOp() || !!activeDep();

    return (
      <svg
        width={l.width}
        height={l.height}
        viewBox={`0 0 ${l.width} ${l.height}`}
        class="block overflow-visible"
      >
        <defs>
          <marker
            id={`${idPrefix}-arr-muted`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="5.5"
            markerHeight="5.5"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#525a66" />
          </marker>
          <marker
            id={`${idPrefix}-arr-repo`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#4ec9b0" />
          </marker>
          <marker
            id={`${idPrefix}-arr-service`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#569cd6" />
          </marker>
          <marker
            id={`${idPrefix}-arr-ledger`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#89b478" />
          </marker>
          <marker
            id={`${idPrefix}-arr-dep`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#d7ba7d" />
          </marker>
          <marker
            id={`${idPrefix}-arr-add`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#3fb950" />
          </marker>
          <marker
            id={`${idPrefix}-arr-rem`}
            viewBox="0 0 10 10"
            refX="8.5"
            refY="5"
            markerWidth="6"
            markerHeight="6"
            orient="auto"
          >
            <path d="M 1 1.5 L 8.5 5 L 1 8.5 z" fill="#f85149" />
          </marker>
        </defs>

        {/* Edges: Op -> Dependency */}
        <g>
          <For each={l.edges}>
            {(edge) => {
              const depKind = () => depMap().get(edge.depField)?.kind ?? "dep";
              const depStyle = () => DEP_KIND_STYLE[depKind()];
              const isHi = () =>
                (!!activeOp() && activeOp() === edge.opName) ||
                (!!activeDep() && activeDep() === edge.depField);
              const isDim = () => hasFilter() && !isHi();
              const stroke = () =>
                isHi()
                  ? depStyle().hiStroke
                  : edge.status === "added"
                    ? "#3fb950"
                    : edge.status === "removed"
                      ? "#f85149"
                      : "#454c57";
              const marker = () =>
                isHi()
                  ? `url(#${idPrefix}-arr-${depKind()})`
                  : edge.status === "added"
                    ? `url(#${idPrefix}-arr-add)`
                    : edge.status === "removed"
                      ? `url(#${idPrefix}-arr-rem)`
                      : `url(#${idPrefix}-arr-muted)`;

              return (
                <path
                  d={edge.path}
                  fill="none"
                  stroke={stroke()}
                  stroke-width={isHi() ? 1.8 : 1.15}
                  stroke-dasharray={edge.status === "removed" ? "4 3" : undefined}
                  opacity={isDim() ? 0.12 : isHi() ? 0.95 : 0.65}
                  marker-end={marker()}
                >
                  <title>{`${edge.opName} → self.${edge.depField}: ${edge.methods.join(", ")}`}</title>
                </path>
              );
            }}
          </For>
        </g>

        {/* Left Nodes: Operations / Queries */}
        <g>
          <For each={l.opNodes}>
            {(pn) => {
              const isConnectedToDep = () =>
                !!activeDep() &&
                pn.op.depCalls.some((dc) => dc.depField === activeDep());
              const isHi = () =>
                activeOp() === pn.op.name || isConnectedToDep();
              const isDim = () => hasFilter() && !isHi();

              const stroke = () =>
                isHi()
                  ? "#3794ff"
                  : pn.op.status === "added"
                    ? "#3fb950"
                    : pn.op.status === "removed"
                      ? "#f85149"
                      : pn.op.status === "modified"
                        ? "#cca700"
                        : pn.op.kind === "query"
                          ? "#4b5263"
                          : "#3c4a5e";

              const fill = () =>
                isHi()
                  ? "rgba(55, 148, 255, 0.14)"
                  : pn.op.status === "added"
                    ? "rgba(63, 185, 80, 0.12)"
                    : pn.op.status === "removed"
                      ? "rgba(248, 81, 73, 0.10)"
                      : pn.op.status === "modified"
                        ? "rgba(204, 167, 0, 0.08)"
                        : "#1e2127";

              const textFill = () =>
                isHi()
                  ? "#ffffff"
                  : pn.op.status === "added"
                    ? "#7ee787"
                    : pn.op.status === "removed"
                      ? "#ffa198"
                      : pn.op.status === "modified"
                        ? "#e2c08d"
                        : pn.op.kind === "query"
                          ? "#9ea7b3"
                          : "#dcdcaa";

              const labelText = () => {
                const prefix =
                  pn.op.status === "added"
                    ? "+ "
                    : pn.op.status === "removed"
                      ? "- "
                      : pn.op.status === "modified"
                        ? "~ "
                        : "";
                const raw = `${prefix}${pn.op.name}`;
                return raw.length > 30 ? `${raw.slice(0, 29)}…` : raw;
              };

              return (
                <g
                  data-svc-node="1"
                  class="cursor-pointer"
                  opacity={isDim() ? 0.22 : 1}
                  onMouseEnter={() => props.onHoverOp(pn.op.name)}
                  onMouseLeave={() => props.onHoverOp(null)}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (isModal) setFullscreen(false);
                    props.onSelectOp(pn.op.name);
                  }}
                >
                  <title>
                    {`${pn.op.kind} ${pn.op.name}(${pn.op.params})${pn.op.returnType ? ` -> ${pn.op.returnType}` : ""}\nClick to jump to steps`}
                  </title>
                  <rect
                    x={pn.x}
                    y={pn.y}
                    width={pn.w}
                    height={pn.h}
                    rx={5}
                    fill={fill()}
                    stroke={stroke()}
                    stroke-width={isHi() ? 1.6 : 1.1}
                    stroke-dasharray={pn.op.status === "removed" ? "4 3" : undefined}
                  />
                  <text
                    x={pn.x + pn.w / 2}
                    y={pn.y + pn.h / 2 + 4}
                    text-anchor="middle"
                    class="font-mono text-[11px] font-medium"
                    fill={textFill()}
                    text-decoration={
                      pn.op.status === "removed" ? "line-through" : undefined
                    }
                  >
                    {labelText()}
                  </text>
                </g>
              );
            }}
          </For>
        </g>

        {/* Right Nodes: Dependencies (Repos, Services, Ledgers, Deps) */}
        <g>
          <For each={l.depNodes}>
            {(pn) => {
              const st = DEP_KIND_STYLE[pn.dep.kind];
              const calledByActiveOp = () => {
                if (!activeOp()) return null;
                const opObj = visibleOps().find((o) => o.name === activeOp());
                return opObj?.depCalls.find((dc) => dc.depField === pn.dep.field) ?? null;
              };
              const isHi = () =>
                activeDep() === pn.dep.field || !!calledByActiveOp();
              const isDim = () => hasFilter() && !isHi();

              const subLine = () => {
                const call = calledByActiveOp();
                if (call) {
                  const joined = call.methods.join(", ");
                  return joined.length > 26 ? `${joined.slice(0, 25)}…` : joined;
                }
                return pn.dep.field === st.label
                  ? st.label
                  : `${pn.dep.field} · ${st.label}`;
              };

              return (
                <g
                  data-svc-node="1"
                  class="cursor-pointer"
                  opacity={isDim() ? 0.22 : 1}
                  onMouseEnter={() => setHoveredDep(pn.dep.field)}
                  onMouseLeave={() => setHoveredDep(null)}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (e.metaKey || e.ctrlKey) {
                      if (isModal) setFullscreen(false);
                      openDepSymbol(pn.dep);
                    }
                  }}
                  onDblClick={(e) => {
                    e.stopPropagation();
                    if (isModal) setFullscreen(false);
                    openDepSymbol(pn.dep);
                  }}
                >
                  <title>
                    {`self.${pn.dep.field}: ${pn.dep.type} [${st.label}]${
                      calledByActiveOp()
                        ? `\nCalled methods: ${calledByActiveOp()!.methods.join(", ")}`
                        : ""
                    }\n⌘+click or double-click to open`}
                  </title>
                  <rect
                    x={pn.x}
                    y={pn.y}
                    width={pn.w}
                    height={pn.h}
                    rx={6}
                    fill={isHi() ? st.hiFill : st.fill}
                    stroke={isHi() ? st.hiStroke : st.stroke}
                    stroke-width={isHi() ? 1.8 : 1.1}
                  />
                  <circle
                    cx={pn.x + 11}
                    cy={pn.y + 11.5}
                    r={3}
                    fill={isHi() ? st.hiStroke : st.stroke}
                  />
                  <text
                    x={pn.x + pn.w / 2 + 4}
                    y={pn.y + 15}
                    text-anchor="middle"
                    class="font-mono text-[11px] font-semibold"
                    fill={isHi() ? "#ffffff" : st.text}
                  >
                    {pn.dep.displayType.length > 23
                      ? `${pn.dep.displayType.slice(0, 22)}…`
                      : pn.dep.displayType}
                  </text>
                  <text
                    x={pn.x + pn.w / 2}
                    y={pn.y + 29}
                    text-anchor="middle"
                    class="font-mono text-[9.5px]"
                    fill={calledByActiveOp() ? st.text : "#8b949e"}
                  >
                    {subLine()}
                  </text>
                </g>
              );
            }}
          </For>
        </g>
      </svg>
    );
  };

  return (
    <div id="service-flow-graph" class="scroll-mt-4 space-y-1.5">
      <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--vscode-fg-muted)]">
        <div class="flex items-center gap-2.5">
          <span class="font-semibold uppercase tracking-wider">Service Flow</span>
          <Show when={props.selectedOp}>
            {(so) => (
              <button
                type="button"
                onClick={props.onClearSelected}
                class="inline-flex items-center gap-1 rounded border border-[#3794ff]/45 bg-[#3794ff]/15 px-1.5 py-[0.5px] font-mono text-[10px] text-[#79c0ff] hover:bg-[#3794ff]/25"
                title="Clear highlighted operation"
              >
                <span>{so()}</span>
                <span class="opacity-75">×</span>
              </button>
            )}
          </Show>
          <Show when={props.ops.length > 0 && props.queries.length > 0}>
            <label class="inline-flex cursor-pointer items-center gap-1.5 font-mono text-[10.5px] text-[var(--vscode-fg-muted)] hover:text-white">
              <input
                type="checkbox"
                checked={props.includeQueries}
                onChange={(e) => props.onToggleQueries(e.currentTarget.checked)}
                class="h-3 w-3 accent-[var(--vscode-accent)]"
              />
              <span>include queries ({props.queries.length})</span>
            </label>
          </Show>
        </div>

        <div class="flex items-center gap-2.5 font-mono text-[10.5px]">
          <span class="flex items-center gap-1">
            <span class="h-1.5 w-1.5 rounded-full bg-[#4ec9b0]" />
            repo
          </span>
          <span class="flex items-center gap-1">
            <span class="h-1.5 w-1.5 rounded-full bg-[#569cd6]" />
            service
          </span>
          <span class="flex items-center gap-1">
            <span class="h-1.5 w-1.5 rounded-full bg-[#89b478]" />
            ledger
          </span>
          <span class="flex items-center gap-1">
            <span class="h-1.5 w-1.5 rounded-full bg-[#d7ba7d]" />
            dep
          </span>
        </div>
      </div>

      <ServiceGraphViewport
        graphWidth={layout().width}
        graphHeight={layout().height}
        isFullscreen={false}
        title={props.serviceName}
        onRequestFullscreen={() => setFullscreen(true)}
      >
        {renderSvg("svc-inline")}
      </ServiceGraphViewport>

      <Show when={fullscreen()}>
        <ServiceGraphViewport
          graphWidth={layout().width}
          graphHeight={layout().height}
          isFullscreen={true}
          title={props.serviceName}
          onCloseFullscreen={() => setFullscreen(false)}
        >
          {renderSvg("svc-modal", true)}
        </ServiceGraphViewport>
      </Show>
    </div>
  );
}

/** Turn Rust scope bounds (`Into<FooScope> + TryInto<crate::BarScope, Error = ...>`) into compact scope names. */
function parseScopePills(raw: string): { label: string; full: string }[] {
  return raw
    .split("+")
    .map((s) => s.trim())
    .filter(Boolean)
    .map((part) => {
      const m = part.match(/^(?:Try)?Into<\s*([^,>]+)/);
      const inner = (m ? m[1] : part).trim();
      const short = inner.includes("::") ? inner.slice(inner.lastIndexOf("::") + 2) : inner;
      return { label: short || part, full: part };
    });
}

function isPlumbingStep(step: ParsedServiceStep): boolean {
  if (step.op !== " " || step.depField) return false;
  if (step.kind !== "compute") return false;
  return (
    /\bctx\.(?:try_)?scope/.test(step.text) ||
    /^[a-z0-9_]+\s*=\s*(?:false|true|[A-Za-z0-9_:]+::from\([^)]*\)|[a-z0-9_]+)$/.test(
      step.text.trim(),
    )
  );
}

function StepRow(props: {
  step: ParsedServiceStep;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const isGuard = () => props.step.kind === "reject" || props.step.kind === "fault";
  const depDotColor = () =>
    props.step.depKind ? DEP_KIND_STYLE[props.step.depKind].stroke : null;
  const plumbing = () => isPlumbingStep(props.step);

  const displayLine = () => {
    if (props.step.kind === "compute" || props.step.kind === "load") {
      return `let ${props.step.text}`;
    }
    if (props.step.kind === "return") {
      return props.step.text === "()" ? "return" : `return ${props.step.text}`;
    }
    return props.step.text;
  };

  return (
    <div
      class={`relative flex items-baseline gap-2 rounded-[2px] py-[2px] pr-2 font-mono text-[11.5px] leading-[1.55] ${
        props.step.op === "+"
          ? "bg-[#2ea043]/14"
          : props.step.op === "-"
            ? "bg-[#f85149]/14 line-through opacity-85"
            : "hover:bg-white/[0.025]"
      }`}
      style={{ "padding-left": `${10 + props.step.indent * 16}px` }}
    >
      {/* Subtle vertical indent guides for nested blocks */}
      <Show when={props.step.indent > 0}>
        <For each={Array.from({ length: props.step.indent }, (_, idx) => idx)}>
          {(lvl) => (
            <span
              class="pointer-events-none absolute top-0 bottom-0 w-px bg-white/[0.06]"
              style={{ left: `${14 + lvl * 16}px` }}
            />
          )}
        </For>
      </Show>

      {/* Left gutter indicator: +/- diff sign OR subtle colored dot for repo/service/ledger/dep boundary */}
      <span class="flex w-3 shrink-0 items-center justify-center">
        <Show
          when={props.step.op !== " "}
          fallback={
            <Show when={depDotColor()}>
              {(c) => (
                <span
                  class="inline-block h-[5px] w-[5px] rounded-full"
                  style={{ background: c() }}
                  title={`self.${props.step.depField} (${props.step.depKind})`}
                />
              )}
            </Show>
          }
        >
          <span
            class={`font-semibold ${
              props.step.op === "+" ? "text-[#3fb950]" : "text-[#f85149]"
            }`}
          >
            {props.step.op}
          </span>
        </Show>
      </span>

      {/* Only show badges for actual reject/fault guardrails */}
      <Show when={isGuard()}>
        <span
          class={`shrink-0 rounded-[2px] px-1 py-[0.5px] text-[9.5px] font-medium uppercase ${
            props.step.kind === "fault"
              ? "bg-[#f85149]/20 text-[#ffa198]"
              : "bg-[#cca700]/18 text-[#e2c08d]"
          }`}
        >
          {props.step.kind}
        </span>
      </Show>

      <span class={`min-w-0 break-words ${plumbing() ? "opacity-60" : ""}`}>
        <RustStepLine
          line={displayLine()}
          relPath={props.relPath}
          origin={props.origin}
          dimColor={
            props.step.op === "+"
              ? "#c9f5d2"
              : props.step.op === "-"
                ? "#ffb8b1"
                : plumbing()
                  ? "#9da5b4"
                  : "#d4d4d4"
          }
        />
      </span>
    </div>
  );
}

function ServiceOpBlock(props: {
  op: ParsedServiceOp;
  depMap: Map<string, ParsedServiceDep>;
  highlighted: boolean;
  onHover: (name: string | null) => void;
  onFocusInGraph?: (name: string, isQuery: boolean) => void;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const borderClass = () => {
    if (props.highlighted) return "border-[#3794ff] bg-[#3794ff]/[0.07]";
    if (props.op.status === "added") return "border-[#3fb950] bg-[#2ea043]/[0.04]";
    if (props.op.status === "removed") return "border-[#f85149] bg-[#f85149]/[0.04]";
    if (props.op.status === "modified") return "border-[#cca700]/80 bg-white/[0.015]";
    return "border-[var(--vscode-border-strong)]";
  };

  const showReturn = () =>
    (props.op.returnType && props.op.returnType !== "()") ||
    props.op.oldReturnType !== undefined;

  const scopePills = createMemo(() =>
    props.op.scope ? parseScopePills(props.op.scope) : [],
  );

  return (
    <div
      id={`svc-op-${props.op.name}`}
      onMouseEnter={() => props.onHover(props.op.name)}
      onMouseLeave={() => props.onHover(null)}
      onClick={(e) => {
        if (!props.onFocusInGraph) return;
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        if (window.getSelection()?.toString()) return;
        if ((e.target as HTMLElement | null)?.closest("button, a, input")) return;
        props.onFocusInGraph(props.op.name, props.op.kind === "query");
      }}
      class={`scroll-mt-4 border-l-2 py-2 pl-3.5 transition-colors ${
        props.onFocusInGraph ? "cursor-pointer" : ""
      } ${borderClass()}`}
    >
      {/* Operation Signature Header */}
      <div class="flex flex-wrap items-baseline justify-between gap-2 font-mono">
        <div class="flex min-w-0 flex-wrap items-baseline gap-1.5">
          {/* Only show access badge when it differs from the section's default (op=write, query=read) */}
          <Show
            when={
              (props.op.kind === "op" && props.op.accessMode !== "write") ||
              (props.op.kind === "query" && props.op.accessMode !== "read")
            }
          >
            <span
              class={`rounded px-1 text-[9.5px] font-semibold uppercase ${
                props.op.accessMode === "write"
                  ? "bg-[#569cd6]/15 text-[#79c0ff]"
                  : "bg-white/[0.07] text-[var(--vscode-fg-muted)]"
              }`}
            >
              {props.op.accessMode}
            </span>
          </Show>

          <span
            class={`text-[12.5px] font-semibold ${
              props.onFocusInGraph ? "hover:underline" : ""
            } ${
              props.op.status === "added"
                ? "text-[#7ee787]"
                : props.op.status === "removed"
                  ? "text-[#ffa198] line-through"
                  : props.op.status === "modified"
                    ? "text-[#e2c08d]"
                    : "text-[#dcdcaa]"
            }`}
            title={props.onFocusInGraph ? "Click to highlight in Service Flow graph" : undefined}
          >
            {props.op.status === "added"
              ? `+ ${props.op.name}`
              : props.op.status === "removed"
                ? `- ${props.op.name}`
                : props.op.status === "modified"
                  ? `~ ${props.op.name}`
                  : props.op.name}
          </span>

          <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
            (
            <Show
              when={props.op.oldParams !== undefined}
              fallback={
                <SymbolText
                  text={props.op.params}
                  relPath={props.relPath}
                  origin={props.origin}
                />
              }
            >
              <InlineParamDiff
                oldText={props.op.oldParams!}
                newText={props.op.params}
                relPath={props.relPath}
                origin={props.origin}
              />
            </Show>
            )
          </span>

          <Show when={showReturn()}>
            <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
              →{" "}
              <Show
                when={props.op.oldReturnType !== undefined}
                fallback={
                  <SymbolText
                    text={props.op.returnType}
                    relPath={props.relPath}
                    origin={props.origin}
                    class="text-[#4ec9b0]"
                  />
                }
              >
                <InlineParamDiff
                  oldText={props.op.oldReturnType!}
                  newText={props.op.returnType}
                  relPath={props.relPath}
                  origin={props.origin}
                />
              </Show>
            </span>
          </Show>
        </div>

        {/* Compact touched dependencies + Flow jump */}
        <div class="flex flex-wrap items-center gap-1.5 font-mono text-[10px]">
          <Show when={props.op.depCalls.length > 0}>
            <For each={props.op.depCalls}>
              {(dc) => {
                const dep = props.depMap.get(dc.depField);
                const st = DEP_KIND_STYLE[dep?.kind ?? "dep"];
                return (
                  <span
                    class="rounded px-1.5 py-[1px]"
                    style={{ background: st.badgeBg, color: st.text }}
                    title={`self.${dc.depField}: ${dc.methods.join(", ")}`}
                  >
                    {dep?.displayType ?? dc.depField}
                  </span>
                );
              }}
            </For>
          </Show>
          <FlowJumpButton
            relPath={props.relPath}
            serviceOp={props.op.name}
            compact
          />
        </div>
      </div>

      {/* Compact Metadata rows: rejects, grant, scope */}
      <Show when={props.op.scope || props.op.grant || props.op.rejects}>
        <div class="mt-1.5 space-y-1 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
          <Show when={props.op.rejects}>
            <div class="grid grid-cols-[54px_1fr] items-baseline gap-2">
              <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">rejects</span>
              <SymbolText
                text={props.op.rejects!}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[#e2c08d]"
              />
            </div>
          </Show>
          <Show when={props.op.grant}>
            <div class="grid grid-cols-[54px_1fr] items-baseline gap-2">
              <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">grant</span>
              <SymbolText
                text={props.op.grant!}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[#c586c0]"
              />
            </div>
          </Show>
          <Show when={scopePills().length > 0}>
            <div class="grid grid-cols-[54px_1fr] items-baseline gap-2">
              <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">scope</span>
              <div class="flex flex-wrap items-center gap-1">
                <For each={scopePills()}>
                  {(sp) => (
                    <span
                      class="rounded bg-white/[0.04] px-1.5 py-[0.5px] text-[10.5px] text-[var(--vscode-fg-muted)]"
                      title={sp.full}
                    >
                      <SymbolText
                        text={sp.label}
                        relPath={props.relPath}
                        origin={props.origin}
                      />
                    </span>
                  )}
                </For>
              </div>
            </div>
          </Show>
        </div>
      </Show>

      {/* Clean Orchestration Steps */}
      <Show when={props.op.steps.length > 0}>
        <div class="mt-2 rounded border border-[var(--vscode-border)]/65 bg-[#161616]/85 py-1.5 pr-2">
          <For each={props.op.steps}>
            {(step) => (
              <StepRow
                step={step}
                relPath={props.relPath}
                origin={props.origin}
              />
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

export function ServiceVisualDiff(props: ServiceVisualDiffProps) {
  const parsed = createMemo(() =>
    parseServiceSpec(props.relPath, props.content, props.mode),
  );
  const fullParsed = createMemo(() =>
    props.fullContent && props.fullContent !== props.content
      ? parseServiceSpec(props.relPath, props.fullContent, props.mode)
      : parsed(),
  );

  const locationHash = useLocation({ select: (loc) => loc.hash });
  const targetSymbol = createMemo(() => {
    const raw = locationHash() || "";
    return decodeURIComponent(raw.replace(/^#/, "")).trim();
  });

  const [hoveredOp, setHoveredOp] = createSignal<string | null>(null);
  const [selectedOp, setSelectedOp] = createSignal<string | null>(null);
  const activeOp = () => hoveredOp() ?? selectedOp();
  const [includeQueriesInGraph, setIncludeQueriesInGraph] = createSignal(false);
  const [queriesOpen, setQueriesOpen] = createSignal(false);

  const focusOpInGraph = (opName: string, isQuery: boolean) => {
    if (isQuery) setIncludeQueriesInGraph(true);
    setSelectedOp(opName);
    window.requestAnimationFrame(() => {
      const el = document.getElementById("service-flow-graph");
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
      }
    });
  };

  const isDiff = () => props.mode === "diff";
  const symbolOrigin = (): SymbolOrigin =>
    props.mode === "diff" ? "review-visual" : "atlas-visual";

  const depMap = createMemo(
    () => new Map(fullParsed().deps.map((d) => [d.field, d])),
  );

  const deltaBadges = createMemo(() => {
    if (!isDiff()) return [];
    const p = parsed();
    const all = [...p.ops, ...p.queries];
    const added = all.filter((o) => o.status === "added").length;
    const removed = all.filter((o) => o.status === "removed").length;
    const modified = all.filter((o) => o.status === "modified").length;
    const out: { text: string; color: string }[] = [];
    if (added > 0) out.push({ text: `+${added} op`, color: "#7ee787" });
    if (removed > 0) out.push({ text: `-${removed} op`, color: "#ffa198" });
    if (modified > 0) out.push({ text: `~${modified} op`, color: "#e2c08d" });
    return out;
  });

  const scrollToOp = (opName: string) => {
    setSelectedOp(opName);
    const scrollNow = () => {
      const el = document.getElementById(`svc-op-${opName}`);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
        return true;
      }
      return false;
    };

    // Expand queries section if the clicked op is a query
    if (fullParsed().queries.some((q) => q.name === opName)) {
      setQueriesOpen(true);
    }

    if (!scrollNow()) {
      if (props.onEnsureFullContext) {
        props.onEnsureFullContext();
      }
      window.requestAnimationFrame(() => {
        window.requestAnimationFrame(() => {
          scrollNow();
        });
      });
    }

    setHoveredOp(opName);
    window.setTimeout(() => {
      if (hoveredOp() === opName) setHoveredOp(null);
    }, 1800);
  };

  // Auto-scroll to `#opName` hash if present
  createEffect(() => {
    const sym = targetSymbol();
    if (!sym) return;
    if (fullParsed().ops.some((o) => o.name === sym) || fullParsed().queries.some((q) => q.name === sym)) {
      scrollToOp(sym);
    }
  });

  const displayDeps = createMemo(() =>
    parsed().deps.length > 0 ? parsed().deps : fullParsed().deps,
  );

  const showQueriesByDefault = () =>
    parsed().ops.length === 0 ||
    (isDiff() && parsed().queries.some((q) => q.status !== "unchanged"));

  return (
    <div class="mx-auto max-w-[980px] space-y-6 px-6 py-5">
      {/* Service Header */}
      <div class="flex flex-wrap items-baseline justify-between gap-3 border-b border-[var(--vscode-border)] pb-3">
        <div class="flex flex-wrap items-baseline gap-2.5 font-mono">
          <h2 class="text-[15px] font-semibold text-[var(--vscode-fg-bright)]">
            <SymbolText
              text={fullParsed().name}
              relPath={props.relPath}
              origin={symbolOrigin()}
            />
          </h2>
          <Show when={fullParsed().role}>
            {(role) => (
              <span class="rounded bg-[#569cd6]/15 px-1.5 py-[1px] text-[10.5px] text-[#79c0ff]">
                {role()}
              </span>
            )}
          </Show>
          <Show when={fullParsed().crateName}>
            {(crate) => (
              <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
                {crate()}
              </span>
            )}
          </Show>
        </div>

        <div class="flex items-center gap-2.5">
          <Show when={deltaBadges().length > 0}>
            <div class="flex items-center gap-2 font-mono text-[11px]">
              <For each={deltaBadges()}>
                {(b) => <span style={{ color: b.color }}>{b.text}</span>}
              </For>
            </div>
          </Show>
          <FlowJumpButton relPath={props.relPath} />
        </div>
      </div>

      {/* 1. Service Flow Graph (Operations -> Dependencies) */}
      <Show
        when={
          fullParsed().deps.length > 0 &&
          (fullParsed().ops.length > 0 || fullParsed().queries.length > 0)
        }
      >
        <ServiceFlowGraph
          serviceName={fullParsed().name}
          ops={fullParsed().ops}
          queries={fullParsed().queries}
          deps={fullParsed().deps}
          relPath={props.relPath}
          origin={symbolOrigin()}
          highlightedOp={activeOp()}
          selectedOp={selectedOp()}
          includeQueries={includeQueriesInGraph() || fullParsed().ops.length === 0}
          onToggleQueries={setIncludeQueriesInGraph}
          onClearSelected={() => setSelectedOp(null)}
          onHoverOp={setHoveredOp}
          onSelectOp={scrollToOp}
        />
      </Show>

      {/* 2. Dependencies */}
      <Show when={displayDeps().length > 0}>
        <section class="space-y-1.5">
          <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            Dependencies ({displayDeps().length})
          </div>
          <div class="grid gap-1.5 sm:grid-cols-2">
            <For each={displayDeps()}>
              {(dep) => {
                const st = DEP_KIND_STYLE[dep.kind];
                return (
                  <div
                    class={`flex items-baseline justify-between gap-2 rounded-[3px] border px-2.5 py-1.5 font-mono text-[11.5px] ${
                      dep.status === "added"
                        ? "border-[#3fb950]/50 bg-[#2ea043]/10"
                        : dep.status === "removed"
                          ? "border-[#f85149]/50 bg-[#f85149]/10 line-through"
                          : "border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]"
                    }`}
                  >
                    <span class="flex min-w-0 items-baseline gap-1.5 truncate">
                      <span class="text-[#9cdcfe]">{dep.field}</span>
                      <span class="text-[var(--vscode-fg-subtle)]">:</span>
                      <span class="truncate" title={dep.type}>
                        <SymbolText
                          text={dep.type}
                          relPath={props.relPath}
                          origin={symbolOrigin()}
                          class="text-[#4ec9b0]"
                        />
                      </span>
                    </span>
                    <span
                      class="shrink-0 rounded px-1.5 py-[0.5px] text-[9.5px]"
                      style={{ background: st.badgeBg, color: st.text }}
                    >
                      {st.label}
                    </span>
                  </div>
                );
              }}
            </For>
          </div>
        </section>
      </Show>

      {/* 3. Operations */}
      <Show when={parsed().ops.length > 0}>
        <section class="space-y-3">
          <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            Operations ({parsed().ops.length})
          </div>
          <div class="space-y-4">
            <For each={parsed().ops}>
              {(op) => (
                <ServiceOpBlock
                  op={op}
                  depMap={depMap()}
                  highlighted={activeOp() === op.name}
                  onHover={setHoveredOp}
                  onFocusInGraph={focusOpInGraph}
                  relPath={props.relPath}
                  origin={symbolOrigin()}
                />
              )}
            </For>
          </div>
        </section>
      </Show>

      {/* 4. Queries */}
      <Show when={parsed().queries.length > 0}>
        <section class="space-y-2.5 border-t border-[var(--vscode-border)] pt-4">
          <button
            type="button"
            onClick={() => setQueriesOpen((v) => !v)}
            class="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)] hover:text-white"
          >
            <Show
              when={queriesOpen() || showQueriesByDefault()}
              fallback={<ChevronRight class="h-3.5 w-3.5" />}
            >
              <ChevronDown class="h-3.5 w-3.5" />
            </Show>
            <span>Queries ({parsed().queries.length})</span>
          </button>

          <Show when={queriesOpen() || showQueriesByDefault()}>
            <div class="space-y-3">
              <For each={parsed().queries}>
                {(q) => (
                  <ServiceOpBlock
                    op={q}
                    depMap={depMap()}
                    highlighted={activeOp() === q.name}
                    onHover={setHoveredOp}
                    onFocusInGraph={focusOpInGraph}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                )}
              </For>
            </div>
          </Show>
        </section>
      </Show>
    </div>
  );
}
