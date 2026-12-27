import { createEffect, createMemo, For, Show } from "solid-js";
import { createFileRoute } from "@tanstack/solid-router";
import { EntityVisualDiff } from "@/components/EntityVisualDiff";
import { useWorkbench } from "@/lib/workbench";

function ReviewEntitiesRoute() {
  const params = Route.useParams();
  const wb = useWorkbench();

  const rev = () => wb.activeReview()!;

  const entityDiffs = createMemo(() =>
    rev()
      .bundle.spec_diffs.filter((d) => d.pillar === "entities")
      .sort((a, b) => {
        const aVal = a.rel_path.endsWith("_values.spec") ? 1 : 0;
        const bVal = b.rel_path.endsWith("_values.spec") ? 1 : 0;
        if (aVal !== bVal) return aVal - bVal;
        return a.rel_path.localeCompare(b.rel_path);
      }),
  );

  createEffect(() => {
    const id = params().reviewId;
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    wb.registerTab({
      id: `/reviews/${id}/entities`,
      label: "entity-changes",
      kind: "review-entities",
    });
  });

  return (
    <div class="h-full overflow-y-auto bg-[var(--vscode-bg)]">
      <Show
        when={entityDiffs().length > 0}
        fallback={
          <div class="p-6 font-mono text-[12px] text-[var(--vscode-fg-muted)]">
            No entity changes.
          </div>
        }
      >
        <div class="divide-y divide-[var(--vscode-border)]">
          <For each={entityDiffs()}>
            {(d) => <EntityVisualDiff relPath={d.rel_path} content={d.diff_body} mode="diff" />}
          </For>
        </div>
      </Show>
    </div>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/entities/")({
  component: ReviewEntitiesRoute,
});
