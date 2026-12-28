import {
  createEffect,
  createMemo,
  createResource,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import {
  ArrowDown,
  ExternalLink,
  Maximize2,
  Minimize2,
  Workflow,
  X,
} from "@/components/icons";
import { DomainSymbol } from "@/components/DomainSymbol";
import { api, type FlowEdge, type FlowNode } from "@/lib/api";
import type { FlowDiffViewMode, FlowIndex } from "@/lib/flow-slicer";
import {
  collectAsyncContinuation,
  extractEdgeSteps,
  type AsyncContinuationHop,
  type EdgeStepDetail,
  type FlowPath,
  type MultiPathResult,
} from "@/lib/flow-trace";
import { useWorkbench } from "@/lib/workbench";

export interface FlowTracePaneProps {
  index: FlowIndex;
  diffViewMode?: FlowDiffViewMode;
  selectedEdge: FlowEdge | null;
  fromNode: FlowNode | null;
  toNode: FlowNode | null;
  multiPath: MultiPathResult | null;
  activePathIdx: number;
  canReturnToPaths?: boolean;
  onReturnToPaths?: () => void;
  onSelectPathIdx: (idx: number) => void;
  onFocusNode: (nodeId: string) => void;
  onOpenSpec: (node: FlowNode) => void;
  onSelectEdge: (edge: FlowEdge) => void;
  onClear: () => void;
}

const specTextCache = new Map<string, string>();

async function fetchSpecCached(
  mode: "atlas" | "review",
  workspaceId: string,
  relPath: string,
): Promise<string | null> {
  const key = `${mode}:${workspaceId}:${relPath}`;
  const hit = specTextCache.get(key);
  if (hit !== undefined) return hit;
  try {
    const txt =
      mode === "review"
        ? await api.getReviewBaseFile(workspaceId, relPath)
        : await api.getAtlasFile(workspaceId, relPath);
    specTextCache.set(key, txt);
    return txt;
  } catch {
    return null;
  }
}

interface LayerStyle {
  label: string;
  color: string;
  bg: string;
}

function layerStyle(layer: string | undefined, isLight: boolean): LayerStyle | null {
  if (!layer) return null;
  const k = layer.toLowerCase();
  if (k === "ingress") {
    return isLight
      ? { label: "INGRESS", color: "#6639ba", bg: "#f3ecff" }
      : { label: "INGRESS", color: "#d2a8ff", bg: "#2b2038" };
  }
  if (k === "app") {
    return isLight
      ? { label: "APP", color: "#9a6700", bg: "#fff5d6" }
      : { label: "APP", color: "#e3b341", bg: "#302815" };
  }
  if (k === "domain") {
    return isLight
      ? { label: "DOMAIN", color: "#0e7a6d", bg: "#e6f7f4" }
      : { label: "DOMAIN", color: "#4ec9b0", bg: "#172d2a" };
  }
  if (k === "adapter") {
    return isLight
      ? { label: "ADAPTER", color: "#0550ae", bg: "#e8f2ff" }
      : { label: "ADAPTER", color: "#79c0ff", bg: "#172638" };
  }
  if (k === "lib") {
    return isLight
      ? { label: "LIB", color: "#57606a", bg: "#eef1f4" }
      : { label: "LIB", color: "#a5b0bd", bg: "#26292e" };
  }
  return isLight
    ? { label: k.toUpperCase(), color: "#57606a", bg: "#eef1f4" }
    : { label: k.toUpperCase(), color: "#a5b0bd", bg: "#26292e" };
}

function nodeAccent(kind: FlowNode["kind"], isLight: boolean): string {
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

function edgeBadgeColor(edge: FlowEdge, isLight: boolean): string {
  if (edge.diff === "added") return isLight ? "#1a7f37" : "#73c991";
  if (edge.diff === "removed") return isLight ? "#cf222e" : "#f14c4c";
  if (edge.kind === "emits" || edge.kind === "consumes") {
    return isLight ? "#bc4c00" : "#ce9178";
  }
  if (edge.kind === "spawns") return isLight ? "#7c3aed" : "#b180d7";
  if (edge.kind === "mutates") return isLight ? "#0e7a6d" : "#4ec9b0";
  if (edge.kind === "posts_ledger") return isLight ? "#1a7f37" : "#6a9955";
  return isLight ? "#0969da" : "#569cd6";
}

function kindLabel(node: FlowNode): string {
  switch (node.kind) {
    case "gql_mutation":
      return `${node.subkind ?? "gql"} · mutation`;
    case "gql_query":
      return `${node.subkind ?? "gql"} · query`;
    case "gql_subscription":
      return `${node.subkind ?? "gql"} · subscription`;
    case "http_route":
      return "http route";
    case "effect":
      return node.detail ? `effect · ${node.detail}` : "effect";
    case "service_op":
      return `service · ${node.crate_name}`;
    case "entity":
      return `entity · ${node.crate_name}`;
    case "public_event":
      return node.subkind ?? "public event";
    case "job":
      return `${node.subkind ?? "job"} · ${node.crate_name}`;
    case "ledger":
      return `ledger · ${node.crate_name}`;
    case "io":
      return `io · ${node.crate_name}`;
    case "plan":
      return `plan · ${node.crate_name}`;
  }
}

function LayerPill(props: { layer?: string; isLight: boolean }) {
  const st = () => layerStyle(props.layer, props.isLight);
  return (
    <Show when={st()}>
      {(s) => (
        <span
          class="shrink-0 rounded px-1.5 py-[1px] font-mono text-[9px] font-semibold tracking-wider"
          style={{ color: s().color, background: s().bg }}
          title={`Architectural layer: ${s().label}`}
        >
          {s().label}
        </span>
      )}
    </Show>
  );
}

function StepNodeCard(props: {
  node: FlowNode;
  stepNum?: number;
  isLight: boolean;
  compact?: boolean;
  onFocus: () => void;
  onOpen: () => void;
}) {
  const accent = () => nodeAccent(props.node.kind, props.isLight);
  const diffColor = () =>
    props.node.diff === "added"
      ? props.isLight
        ? "#1a7f37"
        : "#73c991"
      : props.node.diff === "removed"
        ? props.isLight
          ? "#cf222e"
          : "#f14c4c"
        : props.node.diff === "modified"
          ? props.isLight
            ? "#9a6700"
            : "#e2c08d"
          : null;

  const titleParts = createMemo(() => {
    if (props.node.kind === "service_op") {
      const idx = props.node.label.indexOf("::");
      if (idx !== -1) {
        return {
          sub: props.node.label.slice(0, idx),
          main: props.node.label.slice(idx + 2),
        };
      }
    }
    return { sub: null, main: props.node.label };
  });

  return (
    <div
      class={`group relative rounded-md border bg-[var(--vscode-bg)] transition hover:border-[var(--vscode-accent)] ${
        props.compact ? "px-2 py-1.5" : "px-2.5 py-2"
      }`}
      style={{
        "border-color": diffColor() ?? "var(--vscode-border-strong)",
        "border-left": `3px solid ${diffColor() ?? accent()}`,
        "border-style": props.node.diff === "removed" ? "dashed" : undefined,
      }}
    >
      <div class="flex items-center justify-between gap-1.5">
        <div class="flex min-w-0 items-center gap-1.5">
          <Show when={props.stepNum !== undefined}>
            <span
              class="inline-flex h-4 min-w-[16px] shrink-0 items-center justify-center rounded-full px-1 font-mono text-[9.5px] font-bold text-white"
              style={{ background: accent() }}
            >
              {props.stepNum}
            </span>
          </Show>
          <DomainSymbol kind={props.node.kind} color={accent()} size={13} />
          <span
            class="truncate font-mono text-[10px] font-medium"
            style={{ color: accent() }}
          >
            {kindLabel(props.node)}
          </span>
        </div>

        <div class="flex shrink-0 items-center gap-1">
          <LayerPill layer={props.node.layer} isLight={props.isLight} />
          <Show when={props.node.diff}>
            {(d) => (
              <span
                class="rounded px-1 font-mono text-[9.5px] font-semibold uppercase"
                style={{
                  color: diffColor()!,
                  background: `${diffColor()}20`,
                }}
              >
                {d() === "added" ? "+" : d() === "removed" ? "−" : "~"}
              </span>
            )}
          </Show>
          <Show when={props.node.spec_path}>
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                props.onOpen();
              }}
              class="rounded p-0.5 text-[var(--vscode-fg-muted)] opacity-70 transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)] hover:opacity-100"
              title="Open in File Explorer"
            >
              <ExternalLink class="h-3 w-3" />
            </button>
          </Show>
        </div>
      </div>

      <button
        type="button"
        onClick={props.onFocus}
        class="mt-0.5 block w-full text-left font-mono"
        title={`Focus flow on ${props.node.label}`}
      >
        <Show when={titleParts().sub}>
          <div class="truncate text-[10px] text-[var(--vscode-fg-muted)]">
            {titleParts().sub}
          </div>
        </Show>
        <div
          class={`break-words text-[12px] font-semibold text-[var(--vscode-fg-bright)] group-hover:text-[var(--vscode-accent)] ${
            props.node.diff === "removed" ? "line-through opacity-80" : ""
          }`}
        >
          {titleParts().main}
        </div>
      </button>
    </div>
  );
}

function StepEdgeConnector(props: {
  edge: FlowEdge;
  fromLayer?: string;
  toLayer?: string;
  isLight: boolean;
  expandedDialog: boolean;
  details?: EdgeStepDetail[];
  compact?: boolean;
  onClick?: () => void;
}) {
  const color = () => edgeBadgeColor(props.edge, props.isLight);
  const layerCrossed = () =>
    !!props.fromLayer &&
    !!props.toLayer &&
    props.fromLayer.toLowerCase() !== props.toLayer.toLowerCase();

  return (
    <div class="relative flex flex-col items-center py-1">
      {/* Upper stem */}
      <div
        class="h-2.5 w-[1.5px]"
        style={{
          background: props.edge.async_edge ? "transparent" : color(),
          "border-left": props.edge.async_edge
            ? `1.5px dashed ${color()}`
            : undefined,
        }}
      />

      {/* Layer boundary crossing indicator when execution crosses layers */}
      <Show when={layerCrossed()}>
        <div class="mb-1 flex w-full items-center gap-2 px-1">
          <div class="h-[1px] flex-1 border-t border-dashed border-[var(--vscode-border-strong)]" />
          <span class="shrink-0 font-mono text-[9px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            {props.fromLayer} {props.edge.async_edge ? "┈▶" : "→"}{" "}
            {props.toLayer}
          </span>
          <div class="h-[1px] flex-1 border-t border-dashed border-[var(--vscode-border-strong)]" />
        </div>
      </Show>

      {/* Edge Pill */}
      <button
        type="button"
        onClick={props.onClick}
        class={`flex max-w-full flex-wrap items-center justify-center gap-1.5 rounded border px-2 py-0.5 font-mono text-[10.5px] transition ${
          props.onClick ? "cursor-pointer hover:brightness-110" : "cursor-default"
        }`}
        style={{
          "border-color": `${color()}66`,
          background: `${color()}14`,
          color: color(),
        }}
        title={
          props.onClick
            ? "Click to inspect step details for this edge"
            : props.edge.label ?? props.edge.kind
        }
      >
        <Show when={props.edge.diff}>
          {(d) => (
            <span class="font-bold">
              {d() === "added" ? "+" : d() === "removed" ? "−" : "~"}
            </span>
          )}
        </Show>
        <span class="text-[9.5px] font-semibold uppercase tracking-wide opacity-90">
          {props.edge.kind.replace("_", " ")}
        </span>
        <Show when={props.edge.async_edge}>
          <span class="rounded bg-black/15 px-1 text-[9px] uppercase">
            async
          </span>
        </Show>
        <Show when={props.edge.label}>
          {(lbl) => (
            <span class="break-words text-left text-[var(--vscode-fg-bright)]">
              {lbl()}
            </span>
          )}
        </Show>
      </button>

      {/* Step-by-step `.spec` snippet lines for single-edge inspection */}
      <Show when={!props.compact && props.details && props.details.length > 0}>
        <div class="mt-1.5 w-full space-y-1.5">
          <For each={props.details}>
            {(sec) => (
              <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] px-2.5 py-2 font-mono text-[10.5px]">
                <div class="mb-1 text-[9.5px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                  {sec.title}
                </div>
                <div class="space-y-0.5 overflow-x-auto">
                  <For each={sec.lines}>
                    {(line) => (
                      <div
                        class={
                          props.expandedDialog
                            ? "whitespace-pre text-[11px] leading-[1.5] text-[var(--vscode-fg)]"
                            : "whitespace-pre-wrap break-words text-[10.5px] leading-[1.45] text-[var(--vscode-fg)]"
                        }
                      >
                        {line}
                      </div>
                    )}
                  </For>
                </div>
              </div>
            )}
          </For>
        </div>
      </Show>

      {/* Lower stem + arrowhead */}
      <div
        class="h-2.5 w-[1.5px]"
        style={{
          background: props.edge.async_edge ? "transparent" : color(),
          "border-left": props.edge.async_edge
            ? `1.5px dashed ${color()}`
            : undefined,
        }}
      />
      <ArrowDown class="-mt-1 h-3 w-3" style={{ color: color() }} />
    </div>
  );
}

function AsyncContinuationSection(props: {
  hops: AsyncContinuationHop[];
  parentLayer?: string;
  isLight: boolean;
  onFocusNode: (id: string) => void;
  onOpenSpec: (n: FlowNode) => void;
  onSelectEdge: (e: FlowEdge) => void;
}) {
  return (
    <Show when={props.hops.length > 0}>
      <div class="mt-3 border-t border-dashed border-[var(--vscode-border-strong)] pt-3">
        <div class="mb-2 flex items-center justify-between font-mono text-[10px] font-semibold uppercase tracking-wider text-[#ce9178]">
          <span>Async Flow Continuation ({props.hops.length})</span>
          <span class="font-normal text-[var(--vscode-fg-muted)]">
            click arrow to inspect
          </span>
        </div>

        <div class="space-y-3">
          <For each={props.hops}>
            {(hop) => (
              <div class="rounded-md border border-[var(--vscode-border)] bg-[var(--vscode-elevated)]/40 p-2">
                <StepEdgeConnector
                  edge={hop.edge}
                  fromLayer={props.parentLayer}
                  toLayer={hop.target.layer}
                  isLight={props.isLight}
                  expandedDialog={false}
                  compact
                  onClick={() => props.onSelectEdge(hop.edge)}
                />

                <StepNodeCard
                  node={hop.target}
                  isLight={props.isLight}
                  compact
                  onFocus={() => props.onFocusNode(hop.target.id)}
                  onOpen={() => props.onOpenSpec(hop.target)}
                />

                {/* Downstream worker calls (Services / Entities / Adapters / Spawned child Jobs) */}
                <Show when={hop.downstream.length > 0}>
                  <div class="mt-2 ml-3 space-y-1.5 border-l border-dashed border-[var(--vscode-border-strong)] pl-2.5">
                    <For each={hop.downstream}>
                      {(sub) => (
                        <div class="flex flex-col gap-1">
                          <button
                            type="button"
                            onClick={() => props.onSelectEdge(sub.edge)}
                            class="inline-flex w-fit items-center gap-1 rounded px-1 py-0.5 font-mono text-[9.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
                            title="Inspect this downstream edge"
                          >
                            <span>{sub.edge.async_edge ? "┈▶" : "→"}</span>
                            <span class="uppercase">{sub.edge.kind.replace("_", " ")}</span>
                            <Show when={sub.edge.label}>
                              <span class="text-[var(--vscode-fg)]">
                                {sub.edge.label}
                              </span>
                            </Show>
                          </button>
                          <StepNodeCard
                            node={sub.target}
                            isLight={props.isLight}
                            compact
                            onFocus={() => props.onFocusNode(sub.target.id)}
                            onOpen={() => props.onOpenSpec(sub.target)}
                          />
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
            )}
          </For>
        </div>
      </div>
    </Show>
  );
}

export function FlowTracePane(props: FlowTracePaneProps) {
  const wb = useWorkbench();
  const isLight = () => wb.theme() === "light";

  const [panelWidth, setPanelWidth] = createSignal(390);
  const [draggingSash, setDraggingSash] = createSignal(false);
  const [expandedDialog, setExpandedDialog] = createSignal(false);

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && expandedDialog()) {
        e.stopPropagation();
        setExpandedDialog(false);
      }
    };
    window.addEventListener("keydown", onKey, true);
    onCleanup(() => window.removeEventListener("keydown", onKey, true));
  });

  const startResize = (e: MouseEvent) => {
    e.preventDefault();
    setDraggingSash(true);
    const startX = e.clientX;
    const startW = panelWidth();
    const onMove = (ev: MouseEvent) => {
      const next = Math.max(300, Math.min(820, startW + (startX - ev.clientX)));
      setPanelWidth(next);
    };
    const onUp = () => {
      setDraggingSash(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  // Lazily load `.spec` context for single-edge inspection
  const edgeFetchKey = createMemo(() => {
    const e = props.selectedEdge;
    const f = props.fromNode;
    const t = props.toNode;
    if (!e || !f || !t) return null;
    const mode = wb.workspaceMode();
    const wid = mode === "review" ? wb.activeReviewId() : wb.activeAtlasId();
    if (!wid) return null;
    return { mode, wid, edge: e, fromNode: f, toNode: t };
  });

  const [edgeDetails] = createResource(edgeFetchKey, async (req) => {
    const [fromSpec, toSpec] = await Promise.all([
      req.fromNode.spec_path
        ? fetchSpecCached(req.mode, req.wid, req.fromNode.spec_path)
        : Promise.resolve(null),
      req.toNode.spec_path
        ? fetchSpecCached(req.mode, req.wid, req.toNode.spec_path)
        : Promise.resolve(null),
    ]);
    return extractEdgeSteps(
      req.edge,
      req.fromNode,
      req.toNode,
      fromSpec,
      toSpec,
    );
  });

  const asyncContinuation = createMemo<AsyncContinuationHop[]>(() => {
    if (!props.selectedEdge || !props.toNode) return [];
    return collectAsyncContinuation(
      props.index,
      props.selectedEdge,
      props.toNode,
      props.diffViewMode,
    );
  });

  const activePath = createMemo<FlowPath | null>(() => {
    const mp = props.multiPath;
    if (!mp || mp.paths.length === 0) return null;
    const idx = Math.min(props.activePathIdx, mp.paths.length - 1);
    return mp.paths[Math.max(0, idx)] ?? null;
  });

  // Deduplicated consecutive architectural layers along the active path (e.g. INGRESS → APP → DOMAIN ┈▶ APP → ADAPTER)
  const layerJourney = createMemo<
    Array<{ layer: string; asyncFromPrev: boolean }>
  >(() => {
    const p = activePath();
    if (!p) return [];
    const out: Array<{ layer: string; asyncFromPrev: boolean }> = [];
    for (let i = 0; i < p.nodes.length; i++) {
      const l = p.nodes[i].layer;
      if (!l) continue;
      const asyncFromPrev = i > 0 ? p.edges[i - 1]?.async_edge ?? false : false;
      const last = out[out.length - 1];
      if (!last || last.layer !== l || asyncFromPrev) {
        out.push({ layer: l, asyncFromPrev });
      }
    }
    return out;
  });

  // Also show async continuation at the end of a Path Trace if the final node is a PublicEvent or Job
  const pathTailAsyncHops = createMemo<AsyncContinuationHop[]>(() => {
    const p = activePath();
    if (!p || p.edges.length === 0) return [];
    const lastEdge = p.edges[p.edges.length - 1];
    const lastNode = p.nodes[p.nodes.length - 1];
    if (!lastEdge.async_edge && lastNode.kind !== "public_event" && lastNode.kind !== "job") {
      return [];
    }
    return collectAsyncContinuation(
      props.index,
      { ...lastEdge, async_edge: true },
      lastNode,
      props.diffViewMode,
    );
  });

  const isMultiMode = () =>
    !!props.multiPath && props.multiPath.waypoints.length >= 2;

  createEffect(() => {
    if (!props.selectedEdge && !isMultiMode()) {
      setExpandedDialog(false);
    }
  });

  const panelBody = () => (
    <>
      {/* Header */}
      <div class="flex h-[38px] shrink-0 select-none items-center justify-between gap-2 border-b border-[var(--vscode-border)] px-3">
        <div class="flex min-w-0 items-center gap-1.5 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
          <Workflow class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />
          <span class="truncate">
            {isMultiMode()
              ? `Path Trace (${props.multiPath!.paths.length}${props.multiPath!.truncated ? "+" : ""})`
              : "Edge Flow"}
          </span>
        </div>

        <div class="flex shrink-0 items-center gap-1">
          <Show when={!isMultiMode() && props.canReturnToPaths && props.onReturnToPaths}>
            <button
              type="button"
              onClick={() => props.onReturnToPaths?.()}
              class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)]"
              title="Back to multi-node Path Trace"
            >
              ← Paths
            </button>
          </Show>

          <button
            type="button"
            onClick={() => setExpandedDialog((v) => !v)}
            class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
            title={
              expandedDialog()
                ? "Dock side panel (Esc)"
                : "Expand into wide dialog"
            }
          >
            <Show
              when={expandedDialog()}
              fallback={<Maximize2 class="h-3.5 w-3.5" />}
            >
              <Minimize2 class="h-3.5 w-3.5" />
            </Show>
          </button>

          <button
            type="button"
            onClick={() => {
              setExpandedDialog(false);
              props.onClear();
            }}
            class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
            title="Close Trace Panel (Esc)"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Scrollable Vertical Graphical Trace */}
      <div class="min-h-0 flex-1 overflow-y-auto p-3.5">
        {/* MODE 1: Multi-node Shift+Click All Paths View */}
        <Show when={isMultiMode() ? props.multiPath : null}>
          {(mp) => (
            <div>
              {/* Waypoints + Layer Journey Ribbon */}
              <div class="mb-3 space-y-2 rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] p-2.5 font-mono text-[10.5px]">
                <div class="flex items-center justify-between text-[9.5px] uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                  <span>
                    Waypoints {mp().reversed ? "(auto-reversed)" : ""}
                  </span>
                  <button
                    type="button"
                    onClick={props.onClear}
                    class="text-[var(--vscode-accent)] hover:underline"
                  >
                    Clear
                  </button>
                </div>
                <div class="flex flex-wrap items-center gap-1">
                  <For each={mp().waypoints}>
                    {(wp, i) => (
                      <>
                        <Show when={i() > 0}>
                          <span class="text-[var(--vscode-fg-muted)]">→</span>
                        </Show>
                        <span class="inline-flex items-center gap-1 rounded bg-[var(--vscode-elevated)] px-1.5 py-0.5 text-[var(--vscode-fg-bright)]">
                          <span class="text-[9.5px] font-bold text-[var(--vscode-accent)]">
                            {i() + 1}
                          </span>
                          <span class="max-w-[160px] truncate">
                            {wp.label.split("::").pop()}
                          </span>
                        </span>
                      </>
                    )}
                  </For>
                </div>

                {/* Layer Journey Ribbon */}
                <Show when={layerJourney().length > 0}>
                  <div class="flex flex-wrap items-center gap-1 border-t border-[var(--vscode-border)] pt-2">
                    <span class="mr-1 text-[9px] uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                      Layers:
                    </span>
                    <For each={layerJourney()}>
                      {(item, i) => (
                        <>
                          <Show when={i() > 0}>
                            <span class="text-[10px] text-[var(--vscode-fg-muted)]">
                              {item.asyncFromPrev ? "┈▶" : "→"}
                            </span>
                          </Show>
                          <LayerPill layer={item.layer} isLight={isLight()} />
                        </>
                      )}
                    </For>
                  </div>
                </Show>
              </div>

              {/* Path Selector Pills */}
              <Show
                when={mp().paths.length > 0}
                fallback={
                  <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] p-3 font-mono text-[11.5px] text-[var(--vscode-fg-muted)]">
                    No directed path found between the selected nodes.
                    <div class="mt-1 text-[10.5px] opacity-75">
                      Shift+Click another node to change endpoints.
                    </div>
                  </div>
                }
              >
                <Show when={mp().paths.length > 1}>
                  <div class="mb-3 flex flex-wrap gap-1">
                    <For each={mp().paths}>
                      {(p, i) => {
                        const active = () => props.activePathIdx === i();
                        return (
                          <button
                            type="button"
                            onClick={() => props.onSelectPathIdx(i())}
                            class={`inline-flex items-center gap-1 rounded border px-2 py-0.5 font-mono text-[10.5px] transition ${
                              active()
                                ? "border-[var(--vscode-accent)] bg-[var(--vscode-selection)] font-semibold text-[var(--vscode-fg-bright)]"
                                : "border-[var(--vscode-border-strong)] bg-[var(--vscode-bg)] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg-bright)]"
                            }`}
                          >
                            <span>Path {i() + 1}</span>
                            <span class="opacity-70">· {p.edges.length}h</span>
                            <Show when={p.hasAsync}>
                              <span class="text-[9px] text-[#ce9178]">
                                async
                              </span>
                            </Show>
                            <Show when={p.diffStatuses.includes("added")}>
                              <span class="text-[#73c991]">+</span>
                            </Show>
                            <Show when={p.diffStatuses.includes("removed")}>
                              <span class="text-[#f14c4c]">−</span>
                            </Show>
                          </button>
                        );
                      }}
                    </For>
                  </div>
                </Show>

                {/* Vertical Graphical Step-by-Step Path */}
                <Show when={activePath()}>
                  {(path) => (
                    <div class="flex flex-col">
                      <For each={path().nodes}>
                        {(node, idx) => (
                          <>
                            <StepNodeCard
                              node={node}
                              stepNum={idx() + 1}
                              isLight={isLight()}
                              onFocus={() => props.onFocusNode(node.id)}
                              onOpen={() => props.onOpenSpec(node)}
                            />
                            <Show when={idx() < path().edges.length}>
                              <StepEdgeConnector
                                edge={path().edges[idx()]}
                                fromLayer={node.layer}
                                toLayer={path().nodes[idx() + 1]?.layer}
                                isLight={isLight()}
                                expandedDialog={expandedDialog()}
                                compact
                                onClick={() =>
                                  props.onSelectEdge(path().edges[idx()])
                                }
                              />
                            </Show>
                          </>
                        )}
                      </For>

                      <AsyncContinuationSection
                        hops={pathTailAsyncHops()}
                        parentLayer={path().nodes[path().nodes.length - 1]?.layer}
                        isLight={isLight()}
                        onFocusNode={props.onFocusNode}
                        onOpenSpec={props.onOpenSpec}
                        onSelectEdge={props.onSelectEdge}
                      />
                    </div>
                  )}
                </Show>
              </Show>
            </div>
          )}
        </Show>

        {/* MODE 2: Single Edge Step-by-Step Flow View */}
        <Show
          when={
            !isMultiMode() &&
            props.selectedEdge &&
            props.fromNode &&
            props.toNode
          }
        >
          <div class="flex flex-col">
            <div class="mb-2.5 flex items-center justify-between font-mono text-[10px] uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              <span>Single Edge Step</span>
              <span
                class={
                  props.selectedEdge!.async_edge
                    ? "font-semibold text-[#ce9178]"
                    : ""
                }
              >
                {props.selectedEdge!.async_edge
                  ? "Async Boundary"
                  : "Sync Call"}
              </span>
            </div>

            <StepNodeCard
              node={props.fromNode!}
              stepNum={1}
              isLight={isLight()}
              onFocus={() => props.onFocusNode(props.fromNode!.id)}
              onOpen={() => props.onOpenSpec(props.fromNode!)}
            />

            <StepEdgeConnector
              edge={props.selectedEdge!}
              fromLayer={props.fromNode!.layer}
              toLayer={props.toNode!.layer}
              isLight={isLight()}
              expandedDialog={expandedDialog()}
              details={edgeDetails() ?? []}
            />

            <StepNodeCard
              node={props.toNode!}
              stepNum={2}
              isLight={isLight()}
              onFocus={() => props.onFocusNode(props.toNode!.id)}
              onOpen={() => props.onOpenSpec(props.toNode!)}
            />

            {/* Show downstream Job / Subscription / Worker continuation whenever the edge is async */}
            <AsyncContinuationSection
              hops={asyncContinuation()}
              parentLayer={props.toNode!.layer}
              isLight={isLight()}
              onFocusNode={props.onFocusNode}
              onOpenSpec={props.onOpenSpec}
              onSelectEdge={props.onSelectEdge}
            />

            <div class="mt-3 rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] px-2.5 py-2 font-mono text-[10.5px] text-[var(--vscode-fg-muted)]">
              Tip: <span class="text-[var(--vscode-fg)]">Shift+Click</span> two
              or more nodes on the graph to trace all end-to-end paths across
              layers.
            </div>
          </div>
        </Show>
      </div>
    </>
  );

  return (
    <Show
      when={expandedDialog()}
      fallback={
        <div class="flex h-full shrink-0">
          {/* Drag-to-resize VS Code sash */}
          <div
            data-dragging={draggingSash()}
            onMouseDown={startResize}
            class="vscode-sash-v w-[3px] shrink-0 bg-transparent"
            title="Drag to resize trace panel"
          />
          <aside
            style={{ width: `${panelWidth()}px` }}
            class="flex h-full shrink-0 flex-col border-l border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]"
          >
            {panelBody()}
          </aside>
        </div>
      }
    >
      {/* Expanded Wide Dialog Overlay */}
      <div
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-6 backdrop-blur-[2px]"
        onClick={() => setExpandedDialog(false)}
      >
        <div
          class="flex h-full max-h-[860px] w-full max-w-[880px] flex-col overflow-hidden rounded-lg border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] shadow-2xl"
          onClick={(e) => e.stopPropagation()}
        >
          {panelBody()}
        </div>
      </div>
    </Show>
  );
}
