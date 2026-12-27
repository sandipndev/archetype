import { createEffect, createSignal, For, onMount, Show } from "solid-js";
import { createFileRoute, Link, useNavigate } from "@tanstack/solid-router";
import {
  CheckCircle2,
  Clock,
  Loader2,
  RefreshCw,
  XCircle,
} from "@/components/icons";
import { api, type JobRecord } from "@/lib/api";
import { CompileForm } from "@/components/CompileForm";
import { useWorkbench } from "@/lib/workbench";

function CompilePage() {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const [jobs, setJobs] = createSignal<JobRecord[]>([]);
  const [loadingJobs, setLoadingJobs] = createSignal(false);

  const loadJobs = async () => {
    setLoadingJobs(true);
    try {
      setJobs(await api.listJobs());
    } catch {
      // ignore transient error
    } finally {
      setLoadingJobs(false);
    }
  };

  onMount(() => {
    void loadJobs();
  });

  createEffect(() => {
    wb.setActiveSpec(null);
    wb.setActiveReview(null);
  });

  return (
    <div class="h-full overflow-y-auto p-5">
      <div class="mx-auto max-w-[920px] space-y-5">
        <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] p-4">
          <CompileForm
            onJobChange={() => void loadJobs()}
            onCompiled={(kind, id) => {
              void wb.refreshHistory();
              void loadJobs();
              if (kind === "atlas") {
                wb.setActiveAtlasId(id);
                void navigate({ to: "/atlases/$atlasId", params: { atlasId: id } });
              } else {
                void navigate({ to: "/reviews/$reviewId", params: { reviewId: id } });
              }
            }}
          />
        </div>

        <section>
          <div class="mb-2 flex items-center justify-between">
            <h2 class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Jobs ({jobs().length})
            </h2>
            <button
              type="button"
              onClick={() => void loadJobs()}
              class="inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
            >
              <RefreshCw class={`h-3 w-3 ${loadingJobs() ? "animate-spin" : ""}`} />
              Refresh
            </button>
          </div>

          <Show
            when={jobs().length > 0}
            fallback={
              <div class="rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] px-3 py-2.5 text-[12px] text-[var(--vscode-fg-muted)]">
                No jobs.
              </div>
            }
          >
            <div class="overflow-hidden rounded border border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
              <table class="w-full text-left font-mono text-[11.5px]">
                <thead class="border-b border-[var(--vscode-border)] bg-[#1f1f1f] text-[10.5px] uppercase text-[var(--vscode-fg-muted)]">
                  <tr>
                    <th class="px-3 py-1.5">Status</th>
                    <th class="px-3 py-1.5">Kind</th>
                    <th class="px-3 py-1.5">Input</th>
                    <th class="px-3 py-1.5">Result</th>
                  </tr>
                </thead>
                <tbody class="divide-y divide-[var(--vscode-border)]">
                  <For each={jobs()}>
                    {(j) => (
                      <tr class="hover:bg-[var(--vscode-hover)]">
                        <td class="px-3 py-1.5">
                          <span class="inline-flex items-center gap-1.5">
                            <Show when={j.status === "ready"}>
                              <CheckCircle2 class="h-3.5 w-3.5 text-[#3fb950]" />
                            </Show>
                            <Show when={j.status === "failed"}>
                              <XCircle class="h-3.5 w-3.5 text-[#f14c4c]" />
                            </Show>
                            <Show when={j.status === "queued"}>
                              <Clock class="h-3.5 w-3.5 text-[#cca700]" />
                            </Show>
                            <Show
                              when={j.status === "fetching" || j.status === "compiling"}
                            >
                              <Loader2 class="h-3.5 w-3.5 animate-spin text-[var(--vscode-accent)]" />
                            </Show>
                            <span>{j.status}</span>
                          </span>
                        </td>
                        <td class="px-3 py-1.5 uppercase text-[var(--vscode-fg-muted)]">
                          {j.kind}
                        </td>
                        <td class="max-w-[260px] truncate px-3 py-1.5 text-[var(--vscode-fg)]">
                          {j.input}
                        </td>
                        <td class="px-3 py-1.5">
                          <Show
                            when={j.result_id}
                            fallback={
                              <span class="text-[#f14c4c]">{j.error ?? "—"}</span>
                            }
                          >
                            {(rid) =>
                              j.kind === "atlas" ? (
                                <Link
                                  to="/atlases/$atlasId"
                                  params={{ atlasId: rid() }}
                                  class="text-[#4ec9b0] hover:underline"
                                >
                                  {rid()}
                                </Link>
                              ) : (
                                <Link
                                  to="/reviews/$reviewId"
                                  params={{ reviewId: rid() }}
                                  class="text-[#c586c0] hover:underline"
                                >
                                  {rid()}
                                </Link>
                              )
                            }
                          </Show>
                        </td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </div>
          </Show>
        </section>
      </div>
    </div>
  );
}

export const Route = createFileRoute("/compile/")({
  component: CompilePage,
});
