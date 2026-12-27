import { createEffect, Show } from "solid-js";
import { createFileRoute, Outlet } from "@tanstack/solid-router";
import { Loader2 } from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

function ReviewLayout() {
  const params = Route.useParams();
  const wb = useWorkbench();

  createEffect(() => {
    const id = params().reviewId;
    if (id) {
      wb.setWorkspaceMode("review");
      wb.setActiveSpec(null);
      wb.setActiveReviewId(id);
      void wb.ensureReviewLoaded(id);
    }
  });

  return (
    <Show
      when={wb.activeReview() && wb.activeReview()!.meta.id === params().reviewId}
      fallback={
        <Show
          when={wb.reviewError()}
          fallback={
            <div class="flex h-full items-center justify-center gap-2 text-[12.5px] text-[var(--vscode-fg-muted)]">
              <Loader2 class="h-4 w-4 animate-spin text-[var(--vscode-accent)]" />
              <span>Loading review...</span>
            </div>
          }
        >
          {(err) => (
            <div class="p-6">
              <div class="rounded border border-[#f14c4c]/40 bg-[#f14c4c]/10 p-4 font-mono text-[12px] text-[#f8a1a1]">
                {err()}
              </div>
            </div>
          )}
        </Show>
      }
    >
      <Outlet />
    </Show>
  );
}

export const Route = createFileRoute("/reviews/$reviewId")({
  component: ReviewLayout,
});
