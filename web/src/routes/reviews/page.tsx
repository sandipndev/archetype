import { createEffect, For, Show } from "solid-js";
import { createFileRoute, Link } from "@tanstack/solid-router";
import { ArrowRight, Plus } from "@/components/icons";
import { formatDuration } from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";

function ReviewsIndexPage() {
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
            Reviews ({wb.history().reviews.length})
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
          when={wb.history().reviews.length > 0}
          fallback={
            <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-4 text-[12px] text-[var(--vscode-fg-muted)]">
              No compiled reviews.
            </div>
          }
        >
          <div class="divide-y divide-[var(--vscode-border)] overflow-hidden rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
            <For each={wb.history().reviews}>
              {(r) => (
                <Link
                  to="/reviews/$reviewId"
                  params={{ reviewId: r.id }}
                  class="flex items-center justify-between gap-3 px-4 py-3 transition hover:bg-[var(--vscode-hover)]"
                >
                  <div class="min-w-0 flex-1">
                    <div class="truncate text-[13px] font-medium text-[var(--vscode-fg-bright)]">
                      {r.title || r.id}
                    </div>
                    <div class="mt-0.5 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                      {r.owner}/{r.repo}
                      {r.pr_number ? `#${r.pr_number}` : ""} · {r.base_sha.slice(0, 7)}..
                      {r.head_sha.slice(0, 7)} · {r.summary.spec_files_total} diffs ·{" "}
                      {formatDuration(r.compile_ms)}
                    </div>
                  </div>
                  <div class="flex shrink-0 items-center gap-1.5 font-mono text-[11px]">
                    <Show when={r.summary.high_alerts > 0}>
                      <span class="rounded bg-[#f14c4c]/20 px-1.5 py-0.5 text-[#f14c4c]">
                        {r.summary.high_alerts}H
                      </span>
                    </Show>
                    <Show when={r.summary.warn_alerts > 0}>
                      <span class="rounded bg-[#cca700]/20 px-1.5 py-0.5 text-[#cca700]">
                        {r.summary.warn_alerts}W
                      </span>
                    </Show>
                    <ArrowRight class="h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
                  </div>
                </Link>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/reviews/")({
  component: ReviewsIndexPage,
});
