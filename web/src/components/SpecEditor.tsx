import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import {
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  Search,
  WrapText,
  X,
} from "@/components/icons";
import type { SourceMatch } from "@/lib/api";
import { tokenizeSpecLine } from "@/lib/spec-parser";
import { useWorkbench } from "@/lib/workbench";
import { navigateToSymbol } from "./SymbolText";

interface SpecEditorProps {
  relPath: string;
  content: string;
  initialLine?: number;
  sourceMatches: SourceMatch[];
  onLineSelect?: (line: number) => void;
  viewToggle?: any;
}

export function SpecEditor(props: SpecEditorProps) {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const [selectedLine, setSelectedLine] = createSignal<number | null>(
    props.initialLine ?? null,
  );
  const [wordWrap, setWordWrap] = createSignal(false);
  const [copied, setCopied] = createSignal(false);

  // In-file Find widget (VS Code Ctrl/Cmd+F style)
  const [findOpen, setFindOpen] = createSignal(false);
  const [findQuery, setFindQuery] = createSignal("");
  const [findMatchIdx, setFindMatchIdx] = createSignal(0);

  let scrollerRef: HTMLDivElement | undefined;
  let findInputRef: HTMLInputElement | undefined;

  const lines = createMemo(() => props.content.split("\n"));

  // Map spec line number -> matching SourceMatch entries
  const sourceByLine = createMemo(() => {
    const map = new Map<number, SourceMatch[]>();
    for (const m of props.sourceMatches) {
      if (!m.spec) continue;
      const idx = m.spec.lastIndexOf(":");
      if (idx <= 0) continue;
      const filePart = m.spec.slice(0, idx);
      if (filePart !== props.relPath) continue;
      const lineNum = Number(m.spec.slice(idx + 1));
      if (Number.isNaN(lineNum)) continue;
      const existing = map.get(lineNum);
      if (existing) existing.push(m);
      else map.set(lineNum, [m]);
    }
    return map;
  });

  // Lines matching the in-file find query
  const matchingLines = createMemo(() => {
    const q = findQuery().trim().toLowerCase();
    if (!q) return [];
    const out: number[] = [];
    const all = lines();
    for (let i = 0; i < all.length; i++) {
      if (all[i].toLowerCase().includes(q)) {
        out.push(i + 1);
      }
    }
    return out;
  });

  const matchingLineSet = createMemo(() => new Set(matchingLines()));

  const scrollToLine = (lineNum: number, updateUrl = false) => {
    setSelectedLine(lineNum);
    wb.setActiveSpecLine(lineNum);
    if (updateUrl) {
      props.onLineSelect?.(lineNum);
    }
    window.requestAnimationFrame(() => {
      const el = scrollerRef?.querySelector(
        `[data-line="${lineNum}"]`,
      ) as HTMLElement | null;
      if (el) {
        el.scrollIntoView({ block: "center", behavior: "smooth" });
      }
    });
  };

  let lastInitialLine: number | undefined;
  // Sync initialLine prop changes (never write back to URL to avoid navigation loops)
  createEffect(() => {
    const ln = props.initialLine;
    if (ln && ln > 0 && ln !== lastInitialLine) {
      lastInitialLine = ln;
      scrollToLine(ln, false);
    }
  });

  let lastJumpSeq = 0;
  // React to global jumpToLineRequest (from Outline, Bottom Panel, or @ Command Palette)
  createEffect(() => {
    const req = wb.jumpToLineRequest();
    if (req && req.line > 0 && req.seq !== lastJumpSeq) {
      lastJumpSeq = req.seq;
      scrollToLine(req.line, true);
    }
  });

  // Ctrl/Cmd+F opens in-file find widget
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setFindOpen(true);
        window.setTimeout(() => findInputRef?.focus(), 0);
      } else if (e.key === "Escape" && findOpen()) {
        setFindOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const stepFind = (delta: number) => {
    const matches = matchingLines();
    if (matches.length === 0) return;
    const next = (findMatchIdx() + delta + matches.length) % matches.length;
    setFindMatchIdx(next);
    scrollToLine(matches[next]);
  };

  const copyContent = () => {
    void navigator.clipboard.writeText(props.content);
    setCopied(true);
    wb.flashStatus(`Copied ${props.relPath}`);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div class="relative flex h-full flex-col overflow-hidden bg-[var(--vscode-bg)]">
      {/* Compact Editor Action Strip */}
      <div class="flex h-[28px] shrink-0 select-none items-center justify-between border-b border-[var(--vscode-border)] bg-[#1c1c1c] px-3 text-[11px] text-[var(--vscode-fg-muted)]">
        <div class="flex items-center gap-3 font-mono">
          <span>{lines().length} lines</span>
          <span>{(props.content.length / 1024).toFixed(1)} KB</span>
        </div>

        <div class="flex items-center gap-1">
          {props.viewToggle}
          <button
            type="button"
            onClick={() => {
              setFindOpen((v) => !v);
              window.setTimeout(() => findInputRef?.focus(), 0);
            }}
            class={`inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition ${
              findOpen()
                ? "bg-[var(--vscode-active)] text-white"
                : "hover:bg-[var(--vscode-hover)] hover:text-white"
            }`}
            title="Find in File (⌘F)"
          >
            <Search class="h-3 w-3" />
            <span class="hidden sm:inline">Find</span>
          </button>

          <button
            type="button"
            onClick={() => setWordWrap((v) => !v)}
            class={`inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition ${
              wordWrap()
                ? "bg-[var(--vscode-active)] text-white"
                : "hover:bg-[var(--vscode-hover)] hover:text-white"
            }`}
            title="Toggle Word Wrap"
          >
            <WrapText class="h-3 w-3" />
            <span class="hidden sm:inline">Wrap</span>
          </button>

          <button
            type="button"
            onClick={copyContent}
            class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 transition hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Copy raw .spec file"
          >
            <Show when={copied()} fallback={<Copy class="h-3 w-3" />}>
              <Check class="h-3 w-3 text-[#3fb950]" />
            </Show>
            <span class="hidden sm:inline">{copied() ? "Copied" : "Copy"}</span>
          </button>
        </div>
      </div>

      {/* Floating VS Code Find Widget */}
      <Show when={findOpen()}>
        <div class="absolute top-8 right-5 z-20 flex items-center gap-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] p-1.5 shadow-xl shadow-black/60">
          <input
            ref={findInputRef}
            type="text"
            value={findQuery()}
            onInput={(e) => {
              setFindQuery(e.currentTarget.value);
              setFindMatchIdx(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                stepFind(e.shiftKey ? -1 : 1);
              } else if (e.key === "Escape") {
                setFindOpen(false);
              }
            }}
            placeholder="Find in file..."
            class="w-44 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] px-2 py-0.5 font-mono text-[12px] text-white outline-none focus:border-[var(--vscode-accent)]"
          />
          <span class="min-w-[54px] text-center font-mono text-[11px] text-[var(--vscode-fg-muted)] tabular-nums">
            {matchingLines().length === 0
              ? "0 results"
              : `${findMatchIdx() + 1} / ${matchingLines().length}`}
          </span>
          <button
            type="button"
            onClick={() => stepFind(-1)}
            class="rounded p-0.5 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Previous match (Shift+Enter)"
          >
            <ChevronUp class="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => stepFind(1)}
            class="rounded p-0.5 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Next match (Enter)"
          >
            <ChevronDown class="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              setFindOpen(false);
              setFindQuery("");
            }}
            class="rounded p-0.5 text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-white"
            title="Close (Esc)"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
      </Show>

      {/* Code Viewport */}
      <div
        ref={scrollerRef}
        class="min-h-0 flex-1 overflow-auto py-2 font-mono text-[12.5px] leading-[1.55]"
      >
        <div class={wordWrap() ? "w-full" : "min-w-max"}>
          <For each={lines()}>
            {(line, idx) => {
              const lineNum = () => idx() + 1;
              const isSelected = () => selectedLine() === lineNum();
              const isFindMatch = () => matchingLineSet().has(lineNum());
              const lineSources = () => sourceByLine().get(lineNum());
              const tokens = createMemo(() => tokenizeSpecLine(line));

              return (
                <div
                  data-line={lineNum()}
                  onClick={() => {
                    setSelectedLine(lineNum());
                    wb.setActiveSpecLine(lineNum());
                    props.onLineSelect?.(lineNum());
                  }}
                  class={`group flex items-start pr-4 transition-colors ${
                    isSelected()
                      ? "spec-line-highlight"
                      : isFindMatch()
                        ? "bg-[#613214]/60"
                        : "hover:bg-[#ffffff]/[0.03]"
                  }`}
                >
                  {/* Line number gutter */}
                  <span
                    class={`w-[54px] shrink-0 select-none pr-3 text-right text-[11.5px] tabular-nums ${
                      isSelected()
                        ? "text-[var(--vscode-fg-bright)]"
                        : "text-[#6e7681]"
                    }`}
                  >
                    {lineNum()}
                  </span>

                  {/* Source Map Gutter Indicator */}
                  <span class="flex w-[18px] shrink-0 select-none items-center justify-center pt-[2px]">
                    <Show when={lineSources()}>
                      {(matches) => (
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            setSelectedLine(lineNum());
                            wb.setActiveSpecLine(lineNum());
                            wb.setBottomTab("sourcemap");
                            wb.setBottomPanelOpen(true);
                          }}
                          title={`Rust source: ${matches()[0].file}:${matches()[0].start_line}-${matches()[0].end_line}`}
                          class="h-2 w-2 rounded-full bg-[#4ec9b0]/75 transition hover:scale-125 hover:bg-[#4ec9b0]"
                        />
                      )}
                    </Show>
                  </span>

                  {/* Syntax-highlighted line */}
                  <span
                    class={
                      wordWrap()
                        ? "min-w-0 flex-1 whitespace-pre-wrap break-words"
                        : "whitespace-pre"
                    }
                  >
                    <For each={tokens()}>
                      {(tok, tokIdx) => {
                        const isIdentCandidate = /^[A-Z][A-Za-z0-9_]*$/.test(tok.text);
                        const lookupToken = () => {
                          if (!isIdentCandidate) return "";
                          const arr = tokens();
                          const i = tokIdx();
                          if (i >= 2 && arr[i - 1].text === "::") {
                            const prev = arr[i - 2].text;
                            const crateMatch = prev.match(/([a-z][a-z0-9_]*)$/);
                            if (crateMatch) return `${crateMatch[1]}::${tok.text}`;
                          }
                          return tok.text;
                        };
                        const target = createMemo(() => {
                          const q = lookupToken();
                          if (!q) return null;
                          const origin =
                            wb.workspaceMode() === "review" ? "review-diff" : "atlas-spec";
                          return wb.resolveSymbolTarget(q, props.relPath, origin);
                        });
                        const isLinkActive = () => wb.modKeyHeld() && !!target();

                        return (
                          <span
                            style={{
                              color: isLinkActive() ? "#4daafc" : tok.color,
                              "font-weight": tok.bold ? "600" : undefined,
                              "font-style": tok.italic ? "italic" : undefined,
                            }}
                            class={
                              isLinkActive()
                                ? "cursor-pointer underline decoration-[#4daafc]/80"
                                : undefined
                            }
                            title={isLinkActive() ? target()?.tooltip : undefined}
                            onClick={(e) => {
                              if (!(e.ctrlKey || e.metaKey)) return;
                              const t = target();
                              if (!t) return;
                              e.preventDefault();
                              e.stopPropagation();
                              navigateToSymbol(navigate, t);
                            }}
                          >
                            {tok.text}
                          </span>
                        );
                      }}
                    </For>
                  </span>

                  {/* Inline GitHub code-lens on hover for source-mapped lines */}
                  <Show when={lineSources()?.[0]}>
                    {(m) => (
                      <span class="ml-4 hidden shrink-0 select-none items-center gap-1.5 text-[11px] text-[#6e7681] group-hover:inline-flex">
                        <span>
                          @ {m().file}:{m().start_line}-{m().end_line}
                        </span>
                        <Show when={m().github_permalink}>
                          {(url) => (
                            <a
                              href={url()}
                              target="_blank"
                              rel="noreferrer"
                              onClick={(e) => e.stopPropagation()}
                              class="text-[#569cd6] hover:underline"
                            >
                              GitHub ↗
                            </a>
                          )}
                        </Show>
                      </span>
                    )}
                  </Show>
                </div>
              );
            }}
          </For>
        </div>
      </div>
    </div>
  );
}
