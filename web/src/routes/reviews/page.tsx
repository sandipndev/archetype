import { createEffect } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { CompileForm } from "@/components/CompileForm";
import { useWorkbench } from "@/lib/workbench";

function ReviewsIndexPage() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  createEffect(() => {
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
  });

  return (
    <div class="flex h-full items-center justify-center overflow-y-auto p-6">
      <div class="w-full max-w-[640px]">
        <div class="rounded-md border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-4">
          <CompileForm
            onCompiled={(kind, id) => {
              wb.setActiveView("explorer");
              if (kind === "atlas") {
                wb.setWorkspaceMode("atlas");
                wb.setActiveAtlasId(id);
                void navigate({
                  to: "/atlases/$atlasId",
                  params: { atlasId: id },
                });
              } else {
                wb.setWorkspaceMode("review");
                wb.setActiveReviewId(id);
                void navigate({
                  to: "/reviews/$reviewId",
                  params: { reviewId: id },
                });
              }
            }}
          />
        </div>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/reviews/")({
  component: ReviewsIndexPage,
});
