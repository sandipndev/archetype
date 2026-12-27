import { createSignal, For, Match, Show, Switch } from "solid-js";
import {
  AlertTriangle,
  Check,
  Copy,
  ExternalLink,
  Info,
  ShieldAlert,
  X,
} from "@/components/icons";
import { useWorkbench, type BottomPanelTab } from "@/lib/workbench";

export function BottomPanel() {
  const wb = useWorkbench();
  const [copied, setCopied] = createSignal(false);

  const mcpUrl = () =>
    typeof window !== "undefined" ? `${window.location.origin}/mcp` : "/mcp";

  const mcpSnippet = () =>
    JSON.stringify(
      {
        mcpServers: {
          archetype: {
            url: mcpUrl(),
          },
        },
      },
      null,
      2,
    );

  const copySnippet = () => {
    void navigator.clipboard.writeText(mcpSnippet());
    setCopied(true);
    wb.flashStatus("Copied MCP JSON configuration");
    window.setTimeout(() => setCopied(false), 1600);
  };

  const tabClass = (tab: BottomPanelTab) =>
    `relative flex h-full items-center gap-1.5 px-3 text-[11px] font-medium uppercase tracking-[0.05em] transition ${
      wb.bottomTab() === tab
        ? "text-[var(--vscode-fg-bright)]"
        : "text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg)]"
    }`;

  const problemCount = () => wb.activeReview()?.bundle.radar.length ?? 0;
  const sourceCount = () => wb.activeSpec()?.sourceMatches.length ?? 0;

  return (
    <section
      style={{ height: `${wb.bottomPanelHeight()}px` }}
      class="flex shrink-0 flex-col border-t border-[var(--vscode-border)] bg-[var(--vscode-panel)]"
    >
      {/* Panel Header Tabs */}
      <div class="flex h-[32px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] px-2">
        <div class="flex h-full items-center gap-1">
          <button
            type="button"
            onClick={() => wb.setBottomTab("sourcemap")}
            class={tabClass("sourcemap")}
          >
            <span>Source Map</span>
            <Show when={sourceCount() > 0}>
              <span class="rounded-full bg-[var(--vscode-active)] px-1.5 font-mono text-[10px] text-[var(--vscode-fg)]">
                {sourceCount()}
              </span>
            </Show>
            <Show when={wb.bottomTab() === "sourcemap"}>
              <span class="absolute inset-x-2 bottom-0 h-[1.5px] bg-[var(--vscode-accent)]" />
            </Show>
          </button>

          <button
            type="button"
            onClick={() => wb.setBottomTab("problems")}
            class={tabClass("problems")}
          >
            <span>Omission Radar</span>
            <Show when={problemCount() > 0}>
              <span class="rounded-full bg-[#f14c4c]/25 px-1.5 font-mono text-[10px] text-[#f14c4c]">
                {problemCount()}
              </span>
            </Show>
            <Show when={wb.bottomTab() === "problems"}>
              <span class="absolute inset-x-2 bottom-0 h-[1.5px] bg-[var(--vscode-accent)]" />
            </Show>
          </button>

          <button
            type="button"
            onClick={() => wb.setBottomTab("mcp")}
            class={tabClass("mcp")}
          >
            <span>MCP & REST</span>
            <Show when={wb.bottomTab() === "mcp"}>
              <span class="absolute inset-x-2 bottom-0 h-[1.5px] bg-[var(--vscode-accent)]" />
            </Show>
          </button>
        </div>

        <button
          type="button"
          onClick={() => wb.setBottomPanelOpen(false)}
          class="rounded p-1 text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
          title="Close Panel (⌘J)"
        >
          <X class="h-3.5 w-3.5" />
        </button>
      </div>

      {/* Panel Body */}
      <div class="min-h-0 flex-1 overflow-y-auto p-3 font-mono text-[12px]">
        <Switch>
          <Match when={wb.bottomTab() === "sourcemap"}>
            <Show
              when={wb.activeSpec()}
              fallback={
                <div class="text-[var(--vscode-fg-muted)]">No active spec.</div>
              }
            >
              {(spec) => (
                <Show
                  when={spec().sourceMatches.length > 0}
                  fallback={
                    <div class="text-[var(--vscode-fg-muted)]">
                      {spec().loadingSourceMatches
                        ? "Resolving Rust source spans..."
                        : `No sourcemap entries matched ${spec().relPath}`}
                    </div>
                  }
                >
                  <div class="space-y-1">
                    <For each={spec().sourceMatches}>
                      {(m) => {
                        const specLine = () => {
                          if (!m.spec) return null;
                          const idx = m.spec.lastIndexOf(":");
                          const n = idx > 0 ? Number(m.spec.slice(idx + 1)) : NaN;
                          return Number.isNaN(n) ? null : n;
                        };
                        return (
                          <div class="flex items-center justify-between gap-3 rounded px-2 py-1 hover:bg-[var(--vscode-hover)]">
                            <button
                              type="button"
                              onClick={() => {
                                const ln = specLine();
                                if (ln) wb.requestJumpToLine(ln);
                              }}
                              class="flex min-w-0 flex-1 items-center gap-3 text-left"
                            >
                              <Show when={specLine()}>
                                {(ln) => (
                                  <span class="w-12 shrink-0 text-[11px] text-[var(--vscode-fg-muted)] tabular-nums">
                                    L{ln()}
                                  </span>
                                )}
                              </Show>
                              <span class="truncate text-[#4ec9b0]">{m.node_id}</span>
                              <span class="truncate text-[var(--vscode-fg-muted)]">
                                → {m.file}:{m.start_line}-{m.end_line}
                              </span>
                            </button>
                            <Show when={m.github_permalink}>
                              {(url) => (
                                <a
                                  href={url()}
                                  target="_blank"
                                  rel="noreferrer"
                                  class="inline-flex shrink-0 items-center gap-1 rounded border border-[var(--vscode-border-strong)] px-1.5 py-0.5 text-[11px] text-[var(--vscode-fg)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                                >
                                  <ExternalLink class="h-3 w-3" />
                                  GitHub
                                </a>
                              )}
                            </Show>
                          </div>
                        );
                      }}
                    </For>
                  </div>
                </Show>
              )}
            </Show>
          </Match>

          <Match when={wb.bottomTab() === "problems"}>
            <Show
              when={wb.activeReview()}
              fallback={
                <div class="text-[var(--vscode-fg-muted)]">No active review.</div>
              }
            >
              {(rev) => (
                <Show
                  when={rev().bundle.radar.length > 0}
                  fallback={
                    <div class="text-[#3fb950]">
                      0 problems detected in {rev().meta.id}.
                    </div>
                  }
                >
                  <div class="space-y-1">
                    <For each={rev().bundle.radar}>
                      {(alert) => (
                        <div class="flex items-start gap-2 rounded px-2 py-1 hover:bg-[var(--vscode-hover)]">
                          <Show
                            when={alert.severity === "high"}
                            fallback={
                              <Show
                                when={alert.severity === "warn"}
                                fallback={<Info class="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#569cd6]" />}
                              >
                                <AlertTriangle class="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#cca700]" />
                              </Show>
                            }
                          >
                            <ShieldAlert class="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#f14c4c]" />
                          </Show>
                          <span class="shrink-0 font-semibold uppercase text-[var(--vscode-fg-bright)]">
                            {alert.code}
                          </span>
                          <span class="text-[var(--vscode-fg)]">{alert.message}</span>
                        </div>
                      )}
                    </For>
                  </div>
                </Show>
              )}
            </Show>
          </Match>

          <Match when={wb.bottomTab() === "mcp"}>
            <div class="grid gap-4 md:grid-cols-2">
              <div>
                <div class="mb-1.5 flex items-center justify-between text-[11px] text-[var(--vscode-fg-muted)]">
                  <span>Streamable HTTP MCP Config</span>
                  <button
                    type="button"
                    onClick={copySnippet}
                    class="inline-flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] px-2 py-0.5 text-[11px] text-[var(--vscode-fg)] hover:border-[var(--vscode-accent)] hover:text-white"
                  >
                    <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
                      <Check class="h-3 w-3 text-[#3fb950]" />
                    </Show>
                    {copied() ? "Copied" : "Copy JSON"}
                  </button>
                </div>
                <pre class="overflow-x-auto rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] p-2.5 text-[11.5px] text-[#9cdcfe]">
                  {mcpSnippet()}
                </pre>
              </div>
              <div class="space-y-1 text-[11.5px] text-[var(--vscode-fg-muted)]">
                <div class="mb-1 text-[11px] uppercase tracking-wider text-[var(--vscode-fg)]">
                  Live REST Endpoints
                </div>
                <div>
                  <span class="text-[#4ec9b0]">GET </span> /api/history
                </div>
                <div>
                  <span class="text-[#4ec9b0]">GET </span> /api/atlas/:id · /files · /file/*path
                </div>
                <div>
                  <span class="text-[#4ec9b0]">GET </span> /api/source/:kind/:id?q=...
                </div>
                <div>
                  <span class="text-[#c586c0]">POST</span> /api/compile/atlas · /api/compile/review
                </div>
                <div>
                  <span class="text-[#dcdcaa]">POST</span> /mcp (JSON-RPC 2.0 Streamable HTTP)
                </div>
              </div>
            </div>
          </Match>
        </Switch>
      </div>
    </section>
  );
}
