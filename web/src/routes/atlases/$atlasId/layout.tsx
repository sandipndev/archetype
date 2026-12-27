import { createEffect, Show } from "solid-js";
import { createFileRoute, Outlet } from "@tanstack/solid-router";
import { Loader2 } from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

function AtlasLayout() {
  const params = Route.useParams();
  const wb = useWorkbench();

  createEffect(() => {
    const id = params().atlasId;
    if (id) {
      wb.setWorkspaceMode("atlas");
      wb.setActiveDiffPath(null);
      wb.setActiveAtlasId(id);
      void wb.ensureAtlasLoaded(id);
    }
  });

  return (
    <Show
      when={wb.activeAtlas() && wb.activeAtlas()!.meta.id === params().atlasId}
      fallback={
        <Show
          when={wb.atlasError()}
          fallback={
            <div class="flex h-full items-center justify-center gap-2 text-[12.5px] text-[var(--vscode-fg-muted)]">
              <Loader2 class="h-4 w-4 animate-spin text-[var(--vscode-accent)]" />
              <span>Loading repo...</span>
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

export const Route = createFileRoute("/atlases/$atlasId")({
  component: AtlasLayout,
});
