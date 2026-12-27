import { createEffect, For, Show } from "solid-js";
import { createFileRoute, Link } from "@tanstack/solid-router";
import { FileCode2 } from "@/components/icons";
import { getFileBaseName, PILLAR_META, PILLAR_ORDER } from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";

function AtlasOverviewPage() {
  const wb = useWorkbench();
  const atlas = () => wb.activeAtlas()!;

  createEffect(() => {
    const a = wb.activeAtlas();
    if (!a) return;
    wb.setActiveSpec(null);
    wb.setActiveReview(null);
    wb.registerTab({
      id: `/atlases/${a.meta.id}`,
      label: a.meta.repo,
      sublabel: a.meta.sha.slice(0, 7),
      kind: "atlas-overview",
    });
  });

  return (
    <div class="h-full overflow-y-auto p-4">
      <div class="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        <For each={PILLAR_ORDER}>
          {(pillar) => {
            const pm = PILLAR_META[pillar];
            const files = () => atlas().index.files[pillar] ?? [];
            return (
              <Show when={files().length > 0}>
                <div class="flex flex-col rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
                  <div class="flex items-center justify-between border-b border-[var(--vscode-border)] px-3 py-2">
                    <div class="flex items-center gap-2">
                      <span
                        class="h-2 w-2 rounded-full"
                        style={{ background: pm.color }}
                      />
                      <span class="text-[12.5px] font-medium text-[var(--vscode-fg-bright)]">
                        {pm.label}
                      </span>
                    </div>
                    <span class="font-mono text-[11px] text-[var(--vscode-fg-muted)] tabular-nums">
                      {files().length}
                    </span>
                  </div>

                  <div class="flex-1 divide-y divide-[var(--vscode-border)]/40 py-0.5">
                    <For each={files().slice(0, 8)}>
                      {(relPath) => (
                        <Link
                          to="/atlases/$atlasId/spec/$"
                          params={{ atlasId: atlas().meta.id, _splat: relPath }}
                          class="flex items-center justify-between gap-2 px-3 py-1 font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
                        >
                          <span class="flex min-w-0 items-center gap-1.5 truncate">
                            <FileCode2
                              class="h-3 w-3 shrink-0"
                              style={{ color: pm.color }}
                            />
                            <span class="truncate">{getFileBaseName(relPath)}</span>
                          </span>
                          <span class="shrink-0 truncate text-[10.5px] text-[var(--vscode-fg-muted)]">
                            {relPath.split("/").length >= 3
                              ? relPath.split("/")[1]
                              : ""}
                          </span>
                        </Link>
                      )}
                    </For>
                  </div>

                  <Show when={files().length > 8}>
                    <button
                      type="button"
                      onClick={() => wb.openCommandPalette(`${pillar}/`)}
                      class="border-t border-[var(--vscode-border)] px-3 py-1.5 text-left font-mono text-[11px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
                    >
                      +{files().length - 8} more →
                    </button>
                  </Show>
                </div>
              </Show>
            );
          }}
        </For>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/atlases/$atlasId/")({
  component: AtlasOverviewPage,
});
