import { createEffect, For, Show } from "solid-js";
import { createFileRoute } from "@tanstack/solid-router";
import { AlertTriangle, Info, ShieldAlert } from "@/components/icons";
import { useWorkbench } from "@/lib/workbench";

function ReviewRadarRoute() {
  const params = Route.useParams();
  const wb = useWorkbench();

  const rev = () => wb.activeReview()!;

  createEffect(() => {
    const id = params().reviewId;
    if (!id) return;
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
    wb.registerTab({
      id: `/reviews/${id}/radar`,
      label: "omission-radar",
      kind: "review-radar",
    });
  });

  return (
    <div class="h-full overflow-y-auto bg-[var(--vscode-bg)] p-4">
      <Show
        when={rev().bundle.radar.length > 0}
        fallback={
          <div class="font-mono text-[12px] text-[#3fb950]">0 alerts.</div>
        }
      >
        <div class="space-y-2">
          <For each={rev().bundle.radar}>
            {(alert) => (
              <div
                class={`flex items-start gap-3 rounded border p-3 font-mono text-[12px] ${
                  alert.severity === "high"
                    ? "border-[#f14c4c]/40 bg-[#f14c4c]/10 text-[#ffd6d6]"
                    : alert.severity === "warn"
                      ? "border-[#cca700]/40 bg-[#cca700]/10 text-[#fff0b8]"
                      : "border-[#569cd6]/30 bg-[#569cd6]/10 text-[#cde7ff]"
                }`}
              >
                <Show
                  when={alert.severity === "high"}
                  fallback={
                    <Show
                      when={alert.severity === "warn"}
                      fallback={<Info class="mt-0.5 h-4 w-4 shrink-0 text-[#569cd6]" />}
                    >
                      <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0 text-[#cca700]" />
                    </Show>
                  }
                >
                  <ShieldAlert class="mt-0.5 h-4 w-4 shrink-0 text-[#f14c4c]" />
                </Show>
                <div class="min-w-0 space-y-1">
                  <div class="font-semibold uppercase tracking-wide">
                    {alert.code}
                  </div>
                  <p class="break-words leading-relaxed opacity-90">{alert.message}</p>
                </div>
              </div>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

export const Route = createFileRoute("/reviews/$reviewId/radar/")({
  component: ReviewRadarRoute,
});
