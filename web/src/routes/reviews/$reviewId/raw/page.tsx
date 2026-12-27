import { createEffect, createSignal, For, Show } from "solid-js";
import { createFileRoute } from "@tanstack/solid-router";
import { Check, Copy } from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

function ReviewRawRoute() {
  const params = Route.useParams();
  const wb = useWorkbench();
  const [copied, setCopied] = createSignal(false);

  const rev = () => wb.activeReview()!;

  createEffect(() => {
    const id = params().reviewId;
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    wb.registerTab({
      id: `/reviews/${id}/raw`,
      label: "review.spec",
      kind: "review-raw",
    });
  });

  const copyRaw = () => {
    void navigator.clipboard.writeText(rev().rawSpec);
    setCopied(true);
    wb.flashStatus("Copied review.spec");
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div class="flex h-full flex-col overflow-hidden bg-[var(--vscode-bg)]">
      <div class="flex h-[28px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-3 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
        <span>{rev().rawSpec.split("\n").length} lines</span>
        <button
          type="button"
          onClick={copyRaw}
          class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
        >
          <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
            <Check class="h-3 w-3 text-[#3fb950]" />
          </Show>
          <span>{copied() ? "Copied" : "Copy"}</span>
        </button>
      </div>

      <div class="min-h-0 flex-1 overflow-auto py-2 font-mono text-[12.5px] leading-[1.55]">
        <div class="min-w-max">
          <For each={rev().rawSpec.split("\n")}>
            {(line, idx) => (
              <div class="flex whitespace-pre pr-4 hover:bg-white/[0.03]">
                <span class="w-[54px] shrink-0 select-none pr-3 text-right text-[11.5px] text-[#6e7681] tabular-nums">
                  {idx() + 1}
                </span>
                <span class="text-[var(--vscode-fg)]">{line || " "}</span>
              </div>
            )}
          </For>
        </div>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/raw/")({
  component: ReviewRawRoute,
});
