import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import {
  FileCode2,
  Hash,
  Layers,
  Loader2,
  Search,
  Terminal,
} from "@/components/icons";
import { api, type SourceMatch } from "@/lib/api";
import { getFileBaseName, inferPillarFromPath, PILLAR_META } from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";

interface PaletteItem {
  id: string;
  label: string;
  detail?: string;
  badge?: string;
  badgeColor?: string;
  kind: "file" | "command" | "symbol" | "source";
  run: () => void;
}

export function CommandPalette() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const [input, setInput] = createSignal("");
  const [selectedIndex, setSelectedIndex] = createSignal(0);
  const [sourceMatches, setSourceMatches] = createSignal<SourceMatch[]>([]);
  const [loadingSource, setLoadingSource] = createSignal(false);

  let inputRef: HTMLInputElement | undefined;
  let debounceTimer: number | undefined;

  createEffect(() => {
    if (wb.commandPaletteOpen()) {
      setInput(wb.commandPalettePrefix());
      setSelectedIndex(0);
      window.setTimeout(() => {
        inputRef?.focus();
        const len = inputRef?.value.length ?? 0;
        inputRef?.setSelectionRange(len, len);
      }, 0);
    }
  });

  const mode = createMemo<"command" | "symbol" | "source" | "file">(() => {
    const val = input();
    if (val.startsWith(">")) return "command";
    if (val.startsWith("@")) return "symbol";
    if (val.startsWith("#")) return "source";
    return "file";
  });

  const cleanQuery = createMemo(() => {
    const val = input();
    if (val.startsWith(">") || val.startsWith("@") || val.startsWith("#")) {
      return val.slice(1).trim().toLowerCase();
    }
    return val.trim().toLowerCase();
  });

  createEffect(() => {
    if (!wb.commandPaletteOpen() || mode() !== "source") {
      setSourceMatches([]);
      setLoadingSource(false);
      return;
    }
    const q = cleanQuery();
    const atlasId = wb.activeAtlasId();
    if (debounceTimer) window.clearTimeout(debounceTimer);
    if (!atlasId || q.length < 2) {
      setSourceMatches([]);
      setLoadingSource(false);
      return;
    }
    setLoadingSource(true);
    debounceTimer = window.setTimeout(() => {
      api
        .lookupSource("atlas", atlasId, q, 40)
        .then((res) => setSourceMatches(res))
        .catch(() => setSourceMatches([]))
        .finally(() => setLoadingSource(false));
    }, 150);
  });

  const items = createMemo<PaletteItem[]>(() => {
    const m = mode();
    const q = cleanQuery();
    const atlas = wb.activeAtlas();
    const rev = wb.activeReview();

    if (m === "command") {
      const cmds: PaletteItem[] = [
        {
          id: "cmd-compile",
          label: "Compile PR, Commit, or Repo",
          detail: "/compile",
          kind: "command",
          run: () => void navigate({ to: "/compile" }),
        },
        {
          id: "cmd-atlases",
          label: "Open Repos",
          detail: "/atlases",
          kind: "command",
          run: () => void navigate({ to: "/atlases" }),
        },
        {
          id: "cmd-reviews",
          label: "Open Reviews",
          detail: "/reviews",
          kind: "command",
          run: () => void navigate({ to: "/reviews" }),
        },
        {
          id: "cmd-crates",
          label: "Open Crate Graph",
          detail: atlas ? `/atlases/${atlas.meta.id}/crates` : undefined,
          kind: "command",
          run: () => {
            if (atlas) {
              void navigate({
                to: "/atlases/$atlasId/crates",
                params: { atlasId: atlas.meta.id },
              });
            }
          },
        },
        {
          id: "cmd-sidebar",
          label: "View: Toggle Side Bar",
          detail: "⌘B",
          kind: "command",
          run: () => wb.setSidebarOpen(!wb.sidebarOpen()),
        },
        {
          id: "cmd-panel",
          label: "View: Toggle Bottom Panel",
          detail: "⌘J",
          kind: "command",
          run: () => wb.setBottomPanelOpen(!wb.bottomPanelOpen()),
        },
        {
          id: "cmd-inspector",
          label: "View: Toggle Inspector",
          kind: "command",
          run: () => wb.setInspectorOpen(!wb.inspectorOpen()),
        },
        {
          id: "cmd-mcp",
          label: "Copy MCP Endpoint URL",
          detail: `${window.location.origin}/mcp`,
          kind: "command",
          run: () => {
            void navigator.clipboard.writeText(`${window.location.origin}/mcp`);
            wb.flashStatus("Copied MCP URL");
          },
        },
      ];
      return q
        ? cmds.filter(
            (c) =>
              c.label.toLowerCase().includes(q) ||
              (c.detail?.toLowerCase().includes(q) ?? false),
          )
        : cmds;
    }

    if (m === "symbol") {
      const spec = wb.activeSpec();
      if (!spec) return [];
      return spec.outline
        .filter((o) => !q || o.label.toLowerCase().includes(q))
        .slice(0, 60)
        .map((o) => ({
          id: `sym-${o.line}-${o.label}`,
          label: o.label,
          detail: `:${o.line}`,
          badge: o.kind,
          badgeColor: "#4ec9b0",
          kind: "symbol" as const,
          run: () => wb.requestJumpToLine(o.line),
        }));
    }

    if (m === "source") {
      const atlasId = wb.activeAtlasId();
      if (!atlasId) return [];
      return sourceMatches().map((sm) => ({
        id: `src-${sm.node_id}-${sm.file}-${sm.start_line}`,
        label: sm.node_id,
        detail: `${sm.file}:${sm.start_line}-${sm.end_line}`,
        badge: sm.spec ? sm.spec.split(":")[0].split("/")[0] : "src",
        badgeColor: "#c586c0",
        kind: "source" as const,
        run: () => {
          if (!sm.spec) return;
          const idx = sm.spec.lastIndexOf(":");
          const relPath = idx > 0 ? sm.spec.slice(0, idx) : sm.spec;
          const line = idx > 0 ? Number(sm.spec.slice(idx + 1)) : undefined;
          void navigate({
            to: "/atlases/$atlasId/spec/$",
            params: { atlasId, _splat: relPath },
            search: line && !Number.isNaN(line) ? { line } : {},
          });
        },
      }));
    }

    // Default Quick Open: if in Review workspace, search Review files first
    if (wb.workspaceMode() === "review" && rev) {
      const revId = rev.meta.id;
      const reviewFiles: PaletteItem[] = [
        {
          id: "rev-entities",
          label: "entity-changes",
          detail: "Visual entity & value diffs",
          badge: "VISUAL",
          badgeColor: "#4ec9b0",
          kind: "file",
          run: () =>
            void navigate({ to: "/reviews/$reviewId/entities", params: { reviewId: revId } }),
        },
        ...rev.bundle.spec_diffs.map((d) => {
          const pm = PILLAR_META[inferPillarFromPath(d.rel_path)];
          return {
            id: `diff-${d.rel_path}`,
            label: getFileBaseName(d.rel_path),
            detail: d.rel_path,
            badge: d.change === "new" ? "A" : d.change === "removed" ? "D" : "M",
            badgeColor:
              d.change === "new"
                ? "#73c991"
                : d.change === "removed"
                  ? "#c74e39"
                  : "#e2c08d",
            kind: "file" as const,
            run: () =>
              void navigate({
                to: "/reviews/$reviewId/diff/$",
                params: { reviewId: revId, _splat: d.rel_path },
              }),
          };
        }),
        {
          id: "rev-radar",
          label: "omission-radar",
          detail: `${rev.bundle.radar.length} alerts`,
          badge: "RADAR",
          badgeColor: "#cca700",
          kind: "file",
          run: () =>
            void navigate({ to: "/reviews/$reviewId/radar", params: { reviewId: revId } }),
        },
        {
          id: "rev-stacks",
          label: "touched-stacks",
          badge: "STACKS",
          badgeColor: "#c586c0",
          kind: "file",
          run: () =>
            void navigate({ to: "/reviews/$reviewId/stacks", params: { reviewId: revId } }),
        },
        {
          id: "rev-raw",
          label: "review.spec",
          badge: "RAW",
          badgeColor: "#569cd6",
          kind: "file",
          run: () =>
            void navigate({ to: "/reviews/$reviewId/raw", params: { reviewId: revId } }),
        },
      ];
      return q
        ? reviewFiles.filter(
            (i) =>
              i.label.toLowerCase().includes(q) ||
              (i.detail?.toLowerCase().includes(q) ?? false),
          )
        : reviewFiles;
    }

    if (!atlas) return [];
    const tokens = q.split(/\s+/).filter(Boolean);
    const matched = atlas.allFiles
      .filter((path) => {
        const lower = path.toLowerCase();
        return tokens.every((t) => lower.includes(t));
      })
      .sort((a, b) => {
        if (q) {
          const aBase = getFileBaseName(a).toLowerCase();
          const bBase = getFileBaseName(b).toLowerCase();
          const aStarts = aBase.startsWith(q) ? 0 : aBase.includes(q) ? 1 : 2;
          const bStarts = bBase.startsWith(q) ? 0 : bBase.includes(q) ? 1 : 2;
          if (aStarts !== bStarts) return aStarts - bStarts;
        }
        return a.localeCompare(b);
      })
      .slice(0, 60);

    return matched.map((relPath) => {
      const pillar = inferPillarFromPath(relPath);
      const pm = PILLAR_META[pillar];
      return {
        id: `file-${relPath}`,
        label: getFileBaseName(relPath),
        detail: relPath,
        badge: pm.shortLabel,
        badgeColor: pm.color,
        kind: "file" as const,
        run: () => {
          void navigate({
            to: "/atlases/$atlasId/spec/$",
            params: { atlasId: atlas.meta.id, _splat: relPath },
          });
        },
      };
    });
  });

  createEffect(() => {
    const len = items().length;
    if (selectedIndex() >= len) {
      setSelectedIndex(Math.max(0, len - 1));
    }
  });

  const execute = (item: PaletteItem | undefined) => {
    if (!item) return;
    wb.closeCommandPalette();
    item.run();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      wb.closeCommandPalette();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setSelectedIndex((i) => Math.min(i + 1, Math.max(0, items().length - 1)));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSelectedIndex((i) => Math.max(0, i - 1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      execute(items()[selectedIndex()]);
    }
  };

  return (
    <Show when={wb.commandPaletteOpen()}>
      <div
        class="fixed inset-0 z-50 flex items-start justify-center bg-black/50 pt-[6vh]"
        onClick={() => wb.closeCommandPalette()}
      >
        <div
          class="w-full max-w-[600px] overflow-hidden rounded-[6px] border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] shadow-2xl shadow-black/70"
          onClick={(e) => e.stopPropagation()}
        >
          <div class="flex items-center gap-2 border-b border-[var(--vscode-border)] px-3 py-2">
            <Search class="h-4 w-4 shrink-0 text-[var(--vscode-fg-muted)]" />
            <input
              ref={inputRef}
              type="text"
              value={input()}
              onInput={(e) => {
                setInput(e.currentTarget.value);
                setSelectedIndex(0);
              }}
              onKeyDown={onKeyDown}
              placeholder="Files... (> commands, @ symbols, # sourcemap)"
              class="w-full bg-transparent font-mono text-[13px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none"
            />
            <Show when={loadingSource()}>
              <Loader2 class="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--vscode-accent)]" />
            </Show>
          </div>

          <div class="flex items-center gap-3 border-b border-[var(--vscode-border)] bg-[#1f1f1f] px-3 py-1 text-[11px] text-[var(--vscode-fg-muted)]">
            <button
              type="button"
              onClick={() => setInput("")}
              class={mode() === "file" ? "text-[var(--vscode-fg-bright)]" : "hover:text-white"}
            >
              Files
            </button>
            <button
              type="button"
              onClick={() => setInput(">")}
              class={mode() === "command" ? "text-[var(--vscode-fg-bright)]" : "hover:text-white"}
            >
              <code>&gt;</code> Commands
            </button>
            <button
              type="button"
              onClick={() => setInput("@")}
              class={mode() === "symbol" ? "text-[var(--vscode-fg-bright)]" : "hover:text-white"}
            >
              <code>@</code> Outline
            </button>
            <button
              type="button"
              onClick={() => setInput("#")}
              class={mode() === "source" ? "text-[var(--vscode-fg-bright)]" : "hover:text-white"}
            >
              <code>#</code> Source Map
            </button>
          </div>

          <div class="max-h-[420px] overflow-y-auto py-1">
            <Show
              when={items().length > 0}
              fallback={
                <div class="px-4 py-5 text-center text-[12px] text-[var(--vscode-fg-muted)]">
                  No matches
                </div>
              }
            >
              <For each={items()}>
                {(item, idx) => {
                  const active = () => selectedIndex() === idx();
                  return (
                    <button
                      type="button"
                      onMouseEnter={() => setSelectedIndex(idx())}
                      onClick={() => execute(item)}
                      class={`flex w-full items-center justify-between gap-3 px-3 py-1.5 text-left text-[12.5px] ${
                        active()
                          ? "bg-[var(--vscode-selection)] text-white"
                          : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                      }`}
                    >
                      <div class="flex min-w-0 items-center gap-2">
                        <Show when={item.kind === "file"}>
                          <FileCode2
                            class="h-3.5 w-3.5 shrink-0"
                            style={{ color: item.badgeColor }}
                          />
                        </Show>
                        <Show when={item.kind === "command"}>
                          <Terminal class="h-3.5 w-3.5 shrink-0 text-[#569cd6]" />
                        </Show>
                        <Show when={item.kind === "symbol"}>
                          <Hash class="h-3.5 w-3.5 shrink-0 text-[#4ec9b0]" />
                        </Show>
                        <Show when={item.kind === "source"}>
                          <Layers class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />
                        </Show>
                        <span class="truncate font-mono">{item.label}</span>
                        <Show when={item.detail}>
                          <span class="truncate font-mono text-[11px] opacity-60">
                            {item.detail}
                          </span>
                        </Show>
                      </div>
                      <Show when={item.badge}>
                        <span
                          class="shrink-0 rounded px-1.5 py-0.5 font-mono text-[10px]"
                          style={{
                            color: active() ? "#ffffff" : item.badgeColor,
                            background: active()
                              ? "rgba(255,255,255,0.16)"
                              : "rgba(255,255,255,0.06)",
                          }}
                        >
                          {item.badge}
                        </span>
                      </Show>
                    </button>
                  );
                }}
              </For>
            </Show>
          </div>
        </div>
      </div>
    </Show>
  );
}
