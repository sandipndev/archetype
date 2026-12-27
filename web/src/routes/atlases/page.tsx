import { createEffect, For, Show } from "solid-js";
import { createFileRoute, Link } from "@tanstack/solid-router";
import { ArrowRight, ExternalLink, Network, Plus } from "@/components/icons";
import { formatBytes, formatDuration } from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";

function AtlasesIndexPage() {
  const wb = useWorkbench();

  createEffect(() => {
    wb.setActiveSpec(null);
    wb.setActiveReview(null);
  });

  return (
    <div class="h-full overflow-y-auto p-5">
      <div class="mx-auto max-w-[960px] space-y-3">
        <div class="flex items-center justify-between">
          <h1 class="text-[12px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            Repos ({wb.history().atlases.length})
          </h1>
          <Link
            to="/compile"
            class="inline-flex items-center gap-1 rounded bg-[var(--vscode-accent)] px-2.5 py-1 text-[11.5px] font-medium text-white hover:bg-[var(--vscode-accent-hover)]"
          >
            <Plus class="h-3 w-3" />
            Compile
          </Link>
        </div>

        <Show
          when={wb.history().atlases.length > 0}
          fallback={
            <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-4 text-[12px] text-[var(--vscode-fg-muted)]">
              No cached atlases.
            </div>
          }
        >
          <div class="divide-y divide-[var(--vscode-border)] overflow-hidden rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
            <For each={wb.history().atlases}>
              {(a) => (
                <div class="flex flex-wrap items-center justify-between gap-3 px-4 py-3 transition hover:bg-[var(--vscode-hover)]">
                  <div class="min-w-0">
                    <div class="flex items-center gap-2 font-mono text-[13px]">
                      <Link
                        to="/atlases/$atlasId"
                        params={{ atlasId: a.id }}
                        class="font-medium text-[#4ec9b0] hover:underline"
                      >
                        {a.owner}/{a.repo}
                      </Link>
                      <span class="text-[11px] text-[var(--vscode-fg-muted)]">
                        {a.git_ref} ({a.sha.slice(0, 7)})
                      </span>
                    </div>
                    <div class="mt-0.5 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                      {a.stats.total_files} specs · {formatBytes(a.stats.total_bytes)} ·{" "}
                      {formatDuration(a.compile_ms)}
                    </div>
                  </div>

                  <div class="flex items-center gap-1.5">
                    <Show when={a.github_url}>
                      {(url) => (
                        <a
                          href={url()}
                          target="_blank"
                          rel="noreferrer"
                          class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] px-2 py-1 text-[11.5px] text-[var(--vscode-fg)] hover:text-white"
                        >
                          <ExternalLink class="h-3 w-3" />
                          GitHub
                        </a>
                      )}
                    </Show>
                    <Link
                      to="/atlases/$atlasId/crates"
                      params={{ atlasId: a.id }}
                      class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] px-2 py-1 text-[11.5px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
                    >
                      <Network class="h-3 w-3 text-[#d7ba7d]" />
                      Crates
                    </Link>
                    <Link
                      to="/atlases/$atlasId"
                      params={{ atlasId: a.id }}
                      class="inline-flex items-center gap-1 rounded bg-[var(--vscode-accent)] px-2.5 py-1 text-[11.5px] font-medium text-white hover:bg-[var(--vscode-accent-hover)]"
                    >
                      Open
                      <ArrowRight class="h-3 w-3" />
                    </Link>
                  </div>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/atlases/")({
  component: AtlasesIndexPage,
});
