import { createEffect, createMemo, Show } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { Loader2, Workflow } from "@/components/icons";
import { FlowCanvas } from "@/components/FlowCanvas";
import type { FlowNode } from "@/lib/api";
import { useWorkbench } from "@/lib/workbench";

interface FlowSearch {
  node?: string;
  select?: string;
}

function openNodeInFileExplorer(
  atlasId: string,
  node: FlowNode,
  navigate: ReturnType<typeof useNavigate>,
  wb: ReturnType<typeof useWorkbench>,
) {
  if (!node.spec_path) return;
  const rel = node.spec_path;
  const supportsVisual =
    rel.startsWith("entities/") ||
    rel.startsWith("services/") ||
    rel.startsWith("effects/") ||
    rel === "crates.spec";

  wb.setActiveView("explorer");
  wb.setSidebarOpen(true);

  if (supportsVisual && node.kind !== "gql_mutation" && node.kind !== "gql_query" && node.kind !== "gql_subscription" && node.kind !== "http_route") {
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId, _splat: rel },
      search: { view: "visual", line: undefined },
      hash: node.spec_hash,
    });
  } else {
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId, _splat: rel },
      search: { view: "spec", line: node.spec_line ?? 1 },
    });
  }
}

function AtlasFlowsPage() {
  const params = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();
  const wb = useWorkbench();

  const atlasId = () => params().atlasId;
  const nodeId = () => search().node ?? null;
  const selectId = () => search().select ?? null;

  createEffect(() => {
    const id = atlasId();
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    void wb.ensureAtlasFlowsLoaded(id);
  });

  const flowIndex = createMemo(() => wb.activeFlowIndex());

  const resolvedNodeId = createMemo(() => {
    const idx = flowIndex();
    if (!idx) return null;
    const requested = nodeId();
    if (requested && idx.nodeById.has(requested)) return requested;
    // Default to EodPlan if present, else first mutation
    if (idx.graph.plans.length > 0) return idx.graph.plans[0].id;
    const firstMut = idx.graph.nodes.find((n) => n.kind === "gql_mutation");
    return firstMut?.id ?? idx.graph.nodes[0]?.id ?? null;
  });

  createEffect(() => {
    const id = atlasId();
    const rid = resolvedNodeId();
    const idx = flowIndex();
    if (!id || !rid || !idx) return;
    const node = idx.nodeById.get(rid);
    if (!node) return;
    wb.registerTab({
      id: `/atlases/${id}/flows?node=${encodeURIComponent(rid)}`,
      label: node.label,
      sublabel: node.subkind ?? node.crate_name,
      kind: "flow",
    });
  });

  const handleFocusNode = (targetId: string) => {
    void navigate({
      to: "/atlases/$atlasId/flows",
      params: { atlasId: atlasId() },
      search: { node: targetId },
    });
  };

  return (
    <Show
      when={flowIndex()}
      fallback={
        <div class="flex h-full items-center justify-center gap-2 text-[12.5px] text-[var(--vscode-fg-muted)]">
          <Show
            when={wb.flowError()}
            fallback={
              <>
                <Loader2 class="h-4 w-4 animate-spin text-[var(--vscode-accent)]" />
                <span>Building end-to-end flow graph...</span>
              </>
            }
          >
            {(err) => (
              <span class="font-mono text-[#f48771]">{err()}</span>
            )}
          </Show>
        </div>
      }
    >
      {(idx) => (
        <Show
          when={resolvedNodeId()}
          fallback={
            <div class="flex h-full flex-col items-center justify-center gap-2 text-[12.5px] text-[var(--vscode-fg-muted)]">
              <Workflow class="h-7 w-7 opacity-40" />
              <span>Select a flow from the Flow Explorer sidebar.</span>
            </div>
          }
        >
          {(rid) => (
            <FlowCanvas
              index={idx()}
              rootId={rid()}
              initialSelectedId={selectId()}
              onFocusNode={handleFocusNode}
              onOpenSpec={(node) =>
                openNodeInFileExplorer(atlasId(), node, navigate, wb)
              }
            />
          )}
        </Show>
      )}
    </Show>
  );
}

export const Route = createFileRoute("/atlases/$atlasId/flows/")({
  validateSearch: (search: Record<string, unknown>): FlowSearch => ({
    node: typeof search.node === "string" && search.node ? search.node : undefined,
    select:
      typeof search.select === "string" && search.select
        ? search.select
        : undefined,
  }),
  component: AtlasFlowsPage,
});
