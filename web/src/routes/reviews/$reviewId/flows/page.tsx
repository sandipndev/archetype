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

function ReviewFlowsPage() {
  const params = Route.useParams();
  const search = Route.useSearch();
  const navigate = useNavigate();
  const wb = useWorkbench();

  const reviewId = () => params().reviewId;
  const nodeId = () => search().node ?? null;
  const selectId = () => search().select ?? null;

  createEffect(() => {
    const id = reviewId();
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    const rev = wb.activeReview();
    if (rev?.meta.has_base) {
      void wb.ensureReviewFlowsLoaded(id);
    }
  });

  const flowIndex = createMemo(() => wb.activeFlowIndex());

  const changedSpecPaths = createMemo(() => {
    const rev = wb.activeReview();
    if (!rev) return null;
    return new Set(rev.bundle.spec_diffs.map((d) => d.rel_path));
  });

  const resolvedNodeId = createMemo(() => {
    const idx = flowIndex();
    if (!idx) return null;
    const requested = nodeId();
    if (requested && idx.nodeById.has(requested)) return requested;
    // In PR Review mode, land directly on the first impacted mutation / effect / event!
    const summary = idx.graph.diff_summary;
    if (summary && summary.affected_root_ids.length > 0) {
      const preferredOrder = [
        "gql_mutation",
        "http_route",
        "effect",
        "public_event",
        "job",
        "service_op",
        "entity",
        "plan",
      ];
      for (const kind of preferredOrder) {
        const hit = summary.affected_root_ids.find(
          (id) => idx.nodeById.get(id)?.kind === kind,
        );
        if (hit) return hit;
      }
      return summary.affected_root_ids[0];
    }
    if (idx.graph.plans.length > 0) return idx.graph.plans[0].id;
    const firstMut = idx.graph.nodes.find((n) => n.kind === "gql_mutation");
    return firstMut?.id ?? idx.graph.nodes[0]?.id ?? null;
  });

  createEffect(() => {
    const id = reviewId();
    const rid = resolvedNodeId();
    const idx = flowIndex();
    if (!id || !rid || !idx) return;
    const node = idx.nodeById.get(rid);
    if (!node) return;
    wb.registerTab({
      id: `/reviews/${id}/flows?node=${encodeURIComponent(rid)}`,
      label: node.label,
      sublabel: node.subkind ?? node.crate_name,
      kind: "flow",
    });
  });

  const handleFocusNode = (targetId: string) => {
    void navigate({
      to: "/reviews/$reviewId/flows",
      params: { reviewId: reviewId() },
      search: { node: targetId },
    });
  };

  const handleOpenSpec = (node: FlowNode) => {
    if (!node.spec_path) return;
    const rel = node.spec_path;
    const changed = changedSpecPaths();
    const supportsVisual =
      rel.startsWith("entities/") ||
      rel.startsWith("services/") ||
      rel.startsWith("effects/") ||
      rel === "crates.spec";

    wb.setActiveView("explorer");
    wb.setSidebarOpen(true);

    if (changed?.has(rel)) {
      void navigate({
        to: "/reviews/$reviewId/diff/$",
        params: { reviewId: reviewId(), _splat: rel },
        search: { view: supportsVisual ? "visual" : "diff" },
        hash: supportsVisual ? node.spec_hash : undefined,
      });
    } else if (wb.activeReview()?.meta.has_base) {
      void navigate({
        to: "/reviews/$reviewId/base/$",
        params: { reviewId: reviewId(), _splat: rel },
        search: supportsVisual
          ? { view: "visual", line: undefined }
          : { view: "spec", line: node.spec_line ?? 1 },
        hash: supportsVisual ? node.spec_hash : undefined,
      });
    }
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
            {(err) => <span class="font-mono text-[#f48771]">{err()}</span>}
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
              changedSpecPaths={changedSpecPaths()}
              onFocusNode={handleFocusNode}
              onOpenSpec={handleOpenSpec}
            />
          )}
        </Show>
      )}
    </Show>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/flows/")({
  validateSearch: (search: Record<string, unknown>): FlowSearch => ({
    node: typeof search.node === "string" && search.node ? search.node : undefined,
    select:
      typeof search.select === "string" && search.select
        ? search.select
        : undefined,
  }),
  component: ReviewFlowsPage,
});
