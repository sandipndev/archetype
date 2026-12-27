import { For, Show } from "solid-js";
import { Hash } from "@/components/icons";
import type { SourceMatch } from "@/lib/api";
import type { OutlineItem } from "@/lib/spec-parser";
import { useWorkbench } from "@/lib/workbench";

interface SpecInspectorProps {
  atlasId?: string;
  relPath?: string;
  outline: OutlineItem[];
  sourceMatches?: SourceMatch[];
  activeLine: number | null;
}

const OUTLINE_COLORS: Record<OutlineItem["kind"], string> = {
  section: "#c586c0",
  entity: "#4ec9b0",
  event: "#ce9178",
  command: "#dcdcaa",
  query: "#9cdcfe",
  op: "#569cd6",
  table: "#9cdcfe",
  stage: "#d7ba7d",
  type: "#4ec9b0",
  accounts: "#b5cea8",
  crate: "#d7ba7d",
};

export function SpecInspector(props: SpecInspectorProps) {
  const wb = useWorkbench();

  return (
    <aside class="hidden w-[260px] shrink-0 flex-col border-l border-[var(--vscode-border)] bg-[var(--vscode-sidebar)] xl:flex">
      {/* Header */}
      <div class="flex h-[32px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Outline</span>
        <span class="font-mono text-[10px] font-normal opacity-60 tabular-nums">
          {props.outline.length}
        </span>
      </div>

      {/* Outline Tree */}
      <div class="min-h-0 flex-1 overflow-y-auto py-1.5">
        <Show
          when={props.outline.length > 0}
          fallback={
            <div class="px-3 py-3 text-[12px] text-[var(--vscode-fg-muted)]">
              No symbols.
            </div>
          }
        >
          <For each={props.outline}>
            {(item) => {
              const isActive = () => props.activeLine === item.line;
              return (
                <button
                  type="button"
                  onClick={() => wb.requestJumpToLine(item.line)}
                  style={{ "padding-left": `${12 + item.depth * 14}px` }}
                  class={`flex w-full items-center justify-between gap-2 py-[3px] pr-3 text-left font-mono text-[11.5px] transition ${
                    isActive()
                      ? "bg-[var(--vscode-selection)] text-white"
                      : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                  }`}
                >
                  <span class="flex min-w-0 items-center gap-1.5 truncate">
                    <Hash
                      class="h-3 w-3 shrink-0"
                      style={{ color: OUTLINE_COLORS[item.kind] }}
                    />
                    <span class="truncate">{item.label}</span>
                  </span>
                  <span class="shrink-0 text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                    :{item.line}
                  </span>
                </button>
              );
            }}
          </For>
        </Show>
      </div>
    </aside>
  );
}
