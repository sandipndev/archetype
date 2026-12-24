import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onMount,
} from "solid-js";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Columns2,
  Copy,
  ExternalLink,
  FileCode2,
  FileText,
  FoldVertical,
  Moon,
  Rows2,
  Search,
  Sun,
  UnfoldVertical,
} from "lucide-solid";
import type { SourceLoc, SpecDiffBlock, UiPayload } from "./types";
import { AtlasIde } from "./AtlasIde";
import { DiffIde } from "./DiffIde";
import {
  type DiffOp,
  type DisplaySplitRow,
  type DisplayUnifiedRow,
  type TokenSpan,
  computeLineDiff,
  diffStats,
  foldSplitRows,
  foldUnifiedOps,
  splitLines,
  toSplitRows,
  tokenizeArchetypeLine,
} from "./lcsDiff";

function loadPayload(): UiPayload | null {
  const el = document.getElementById("archetype-data");
  if (!el) return null;
  const txt = el.textContent?.trim();
  if (!txt || txt === "__ARCHETYPE_PAYLOAD__") return null;
  try {
    return JSON.parse(txt) as UiPayload;
  } catch (e) {
    console.error("Failed to parse archetype payload:", e);
    return null;
  }
}

function extractGitRef(refStr: string | null | undefined): string | null {
  if (!refStr) return null;
  const paren = refStr.match(/\(([0-9a-fA-F]{7,40})\)\s*$/);
  if (paren) return paren[1];
  return refStr.trim();
}

function buildGithubUrl(
  payload: UiPayload,
  loc: SourceLoc | null,
  isBase: boolean,
): string | null {
  if (!payload.github_url || !loc) return null;
  const ref = isBase
    ? extractGitRef(payload.base_ref)
    : (payload.head_sha ?? extractGitRef(payload.head_ref));
  if (!ref) return null;
  const base = payload.github_url.replace(/\/+$/, "");
  const lineHash =
    loc.end_line > loc.start_line
      ? `L${loc.start_line}-L${loc.end_line}`
      : `L${loc.start_line}`;
  return `${base}/blob/${encodeURIComponent(ref)}/${loc.file}#${lineHash}`;
}

function buildVscodeUrl(payload: UiPayload, loc: SourceLoc | null): string | null {
  if (!payload.repo_root || !loc) return null;
  const root = payload.repo_root.replace(/\/+$/, "");
  return `vscode://file${root}/${loc.file}:${loc.start_line}`;
}

function toneColor(tone?: TokenSpan["tone"]): string | undefined {
  switch (tone) {
    case "kw":
      return "var(--tok-kw)";
    case "decl":
      return "var(--tok-decl)";
    case "str":
      return "var(--tok-str)";
    case "meta":
      return "var(--tok-meta)";
    case "op":
      return "var(--tok-op)";
    default:
      return undefined;
  }
}

function HighlightedLine(props: { text: string }) {
  const spans = createMemo(() => tokenizeArchetypeLine(props.text));
  return (
    <>
      <For each={spans()}>
        {(tok) => {
          const color = toneColor(tok.tone);
          return color ? (
            <span style={{ color }}>{tok.text}</span>
          ) : (
            <>{tok.text}</>
          );
        }}
      </For>
    </>
  );
}

interface ComputedBlock {
  block: SpecDiffBlock;
  ops: DiffOp[];
  added: number;
  removed: number;
  isSingleColumn: boolean;
}

const CATEGORY_ORDER = [
  "entities",
  "domain",
  "app",
  "ingress",
  "lib",
  "adapter",
];

function changeSymbol(change: string): { sym: string; bg: string; fg: string } {
  if (change === "added") {
    return { sym: "+", bg: "var(--add-badge-bg)", fg: "var(--add-badge-fg)" };
  }
  if (change === "removed") {
    return { sym: "−", bg: "var(--del-badge-bg)", fg: "var(--del-badge-fg)" };
  }
  if (change === "modified") {
    return { sym: "~", bg: "var(--mod-badge-bg)", fg: "var(--mod-badge-fg)" };
  }
  return { sym: "·", bg: "var(--muted)", fg: "var(--muted-foreground)" };
}

function SpecBlockCard(props: {
  item: ComputedBlock;
  payload: UiPayload;
  diffLayout: "split" | "unified";
  showFullContext: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
}) {
  const [expandedFolds, setExpandedFolds] = createSignal<Set<number>>(new Set());

  const expandFold = (foldId: number) => {
    setExpandedFolds((prev) => {
      const next = new Set(prev);
      next.add(foldId);
      return next;
    });
  };

  const splitRows = createMemo<DisplaySplitRow[]>(() => {
    if (props.item.isSingleColumn) return [];
    const raw = toSplitRows(props.item.ops);
    if (props.showFullContext) return raw;
    return foldSplitRows(raw, 3, expandedFolds());
  });

  const unifiedRows = createMemo<DisplayUnifiedRow[]>(() => {
    if (props.item.isSingleColumn) return [];
    if (props.showFullContext) {
      return props.item.ops.map((op) => ({ ...op, rowKind: "op" as const }));
    }
    return foldUnifiedOps(props.item.ops, 3, expandedFolds());
  });

  const singleLines = createMemo(() => splitLines(props.item.block.after));

  const loc = () => props.item.block.head_loc ?? props.item.block.base_loc;
  const isBaseOnly = () => !props.item.block.head_loc && !!props.item.block.base_loc;
  const vscodeHref = () => buildVscodeUrl(props.payload, loc());
  const githubHref = () => buildGithubUrl(props.payload, loc(), isBaseOnly());
  const badge = () => changeSymbol(props.item.block.change);

  return (
    <section
      id={`block-${props.item.block.id}`}
      class="rounded-md border bg-[var(--card)] overflow-hidden scroll-mt-14"
    >
      <header class="flex items-center justify-between gap-2 px-3 py-1.5 bg-[var(--card-header)] border-b text-xs">
        <button
          type="button"
          onClick={props.onToggleCollapse}
          class="flex items-center gap-2 min-w-0 text-left cursor-pointer"
        >
          <span class="text-[var(--muted-foreground)] shrink-0">
            <Show when={props.collapsed} fallback={<ChevronDown size={14} />}>
              <ChevronRight size={14} />
            </Show>
          </span>
          <span
            class="inline-flex items-center justify-center w-4 h-4 rounded font-mono text-[11px] font-bold shrink-0"
            style={{ background: badge().bg, color: badge().fg }}
          >
            {badge().sym}
          </span>
          <span class="font-mono text-[11px] px-1.5 py-0.5 rounded bg-[var(--muted)] text-[var(--muted-foreground)] shrink-0">
            {props.item.block.crate_name}
          </span>
          <span class="font-mono font-semibold text-[var(--foreground)] truncate">
            {props.item.block.title}
          </span>
          <Show when={!props.item.isSingleColumn}>
            <span class="font-mono text-[11px] shrink-0 flex items-center gap-1 ml-1">
              <Show when={props.item.added > 0}>
                <span style={{ color: "var(--add-fg)" }}>+{props.item.added}</span>
              </Show>
              <Show when={props.item.removed > 0}>
                <span style={{ color: "var(--del-fg)" }}>−{props.item.removed}</span>
              </Show>
            </span>
          </Show>
        </button>

        <div class="flex items-center gap-2 shrink-0">
          <Show when={loc()}>
            {(l) => (
              <span class="hidden lg:inline font-mono text-[11px] text-[var(--muted-foreground)]">
                {l().file}:{l().start_line}
              </span>
            )}
          </Show>
          <Show when={vscodeHref()}>
            {(href) => (
              <a
                href={href()}
                title="Open in VS Code"
                class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[11px] font-mono text-[var(--muted-foreground)] hover:text-[var(--foreground)] hover:bg-[var(--muted)] transition-colors"
              >
                <FileCode2 size={12} />
                <span>VS Code</span>
              </a>
            )}
          </Show>
          <Show when={githubHref()}>
            {(href) => (
              <a
                href={href()}
                target="_blank"
                rel="noopener noreferrer"
                title="Open on GitHub"
                class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[11px] font-mono text-[var(--muted-foreground)] hover:text-[var(--foreground)] hover:bg-[var(--muted)] transition-colors"
              >
                <ExternalLink size={12} />
                <span>GitHub</span>
              </a>
            )}
          </Show>
        </div>
      </header>

      <Show when={!props.collapsed}>
        <Show
          when={!props.item.isSingleColumn}
          fallback={
            <div class="overflow-x-auto">
              <table class="diff-table font-mono">
                <colgroup>
                  <col style={{ width: "44px" }} />
                  <col />
                </colgroup>
                <tbody>
                  <For each={singleLines()}>
                    {(line, idx) => (
                      <tr class="hover:bg-[var(--muted)]/40">
                        <td class="select-none text-right pr-2.5 pl-1.5 text-[11px] text-[var(--muted-foreground)] border-r align-top">
                          {idx() + 1}
                        </td>
                        <td class="pl-3 pr-3 py-[1px] diff-code align-top">
                          <HighlightedLine text={line} />
                        </td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </div>
          }
        >
          <Show
            when={props.diffLayout === "split"}
            fallback={
              <div class="overflow-x-auto">
                <table class="diff-table font-mono">
                  <colgroup>
                    <col style={{ width: "42px" }} />
                    <col style={{ width: "42px" }} />
                    <col style={{ width: "20px" }} />
                    <col />
                  </colgroup>
                  <tbody>
                    <For each={unifiedRows()}>
                      {(row) =>
                        row.kind === "fold" ? (
                          <tr>
                            <td
                              colSpan={4}
                              class="px-3 py-1 text-[11px] border-y cursor-pointer select-none hover:underline"
                              style={{
                                background: "var(--fold-bg)",
                                color: "var(--fold-fg)",
                              }}
                              onClick={() => expandFold(row.foldId)}
                            >
                              ↕ Show {row.count} unchanged lines
                            </td>
                          </tr>
                        ) : (
                          <tr
                            style={{
                              background:
                                row.kind === "add"
                                  ? "var(--add-bg)"
                                  : row.kind === "del"
                                    ? "var(--del-bg)"
                                    : undefined,
                            }}
                          >
                            <td
                              class="select-none text-right pr-2 text-[11px] text-[var(--muted-foreground)] border-r align-top"
                              style={{
                                background:
                                  row.kind === "del"
                                    ? "var(--del-gutter)"
                                    : row.kind === "add"
                                      ? "var(--add-gutter)"
                                      : undefined,
                              }}
                            >
                              {row.leftLine ?? ""}
                            </td>
                            <td
                              class="select-none text-right pr-2 text-[11px] text-[var(--muted-foreground)] border-r align-top"
                              style={{
                                background:
                                  row.kind === "del"
                                    ? "var(--del-gutter)"
                                    : row.kind === "add"
                                      ? "var(--add-gutter)"
                                      : undefined,
                              }}
                            >
                              {row.rightLine ?? ""}
                            </td>
                            <td
                              class="select-none text-center font-bold align-top"
                              style={{
                                color:
                                  row.kind === "add"
                                    ? "var(--add-fg)"
                                    : row.kind === "del"
                                      ? "var(--del-fg)"
                                      : "var(--muted-foreground)",
                              }}
                            >
                              {row.kind === "add"
                                ? "+"
                                : row.kind === "del"
                                  ? "−"
                                  : " "}
                            </td>
                            <td class="pr-3 py-[1px] diff-code align-top">
                              <HighlightedLine text={row.text} />
                            </td>
                          </tr>
                        )
                      }
                    </For>
                  </tbody>
                </table>
              </div>
            }
          >
            <div class="overflow-x-auto">
              <div class="grid grid-cols-2 border-b text-[11px] font-mono text-[var(--muted-foreground)] bg-[var(--muted)]/50">
                <div class="px-3 py-0.5 border-r truncate">
                  before ({props.payload.base_ref ?? "base"})
                </div>
                <div class="px-3 py-0.5 truncate">
                  after ({props.payload.head_ref})
                </div>
              </div>
              <table class="diff-table font-mono">
                <colgroup>
                  <col style={{ width: "38px" }} />
                  <col style={{ width: "18px" }} />
                  <col style={{ width: "calc(50% - 56px)" }} />
                  <col style={{ width: "38px" }} />
                  <col style={{ width: "18px" }} />
                  <col style={{ width: "calc(50% - 56px)" }} />
                </colgroup>
                <tbody>
                  <For each={splitRows()}>
                    {(row) =>
                      row.kind === "fold" ? (
                        <tr>
                          <td
                            colSpan={6}
                            class="px-3 py-1 text-[11px] border-y cursor-pointer select-none hover:underline text-center"
                            style={{
                              background: "var(--fold-bg)",
                              color: "var(--fold-fg)",
                            }}
                            onClick={() => expandFold(row.foldId)}
                          >
                            ↕ Show {row.count} unchanged lines
                          </td>
                        </tr>
                      ) : (
                        <tr>
                          <td
                            class="select-none text-right pr-1.5 text-[11px] text-[var(--muted-foreground)] border-r align-top"
                            style={{
                              background:
                                row.leftKind === "del"
                                  ? "var(--del-gutter)"
                                  : row.leftKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                            }}
                          >
                            {row.leftLine ?? ""}
                          </td>
                          <td
                            class="select-none text-center font-bold align-top"
                            style={{
                              background:
                                row.leftKind === "del"
                                  ? "var(--del-bg)"
                                  : row.leftKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                              color:
                                row.leftKind === "del" ? "var(--del-fg)" : undefined,
                            }}
                          >
                            {row.leftKind === "del" ? "−" : ""}
                          </td>
                          <td
                            class="pr-2.5 py-[1px] border-r diff-code align-top"
                            style={{
                              background:
                                row.leftKind === "del"
                                  ? "var(--del-bg)"
                                  : row.leftKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                            }}
                          >
                            <Show when={row.leftText !== undefined}>
                              <HighlightedLine text={row.leftText!} />
                            </Show>
                          </td>

                          <td
                            class="select-none text-right pr-1.5 text-[11px] text-[var(--muted-foreground)] border-r align-top"
                            style={{
                              background:
                                row.rightKind === "add"
                                  ? "var(--add-gutter)"
                                  : row.rightKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                            }}
                          >
                            {row.rightLine ?? ""}
                          </td>
                          <td
                            class="select-none text-center font-bold align-top"
                            style={{
                              background:
                                row.rightKind === "add"
                                  ? "var(--add-bg)"
                                  : row.rightKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                              color:
                                row.rightKind === "add" ? "var(--add-fg)" : undefined,
                            }}
                          >
                            {row.rightKind === "add" ? "+" : ""}
                          </td>
                          <td
                            class="pr-2.5 py-[1px] diff-code align-top"
                            style={{
                              background:
                                row.rightKind === "add"
                                  ? "var(--add-bg)"
                                  : row.rightKind === "empty"
                                    ? "var(--empty-bg)"
                                    : undefined,
                            }}
                          >
                            <Show when={row.rightText !== undefined}>
                              <HighlightedLine text={row.rightText!} />
                            </Show>
                          </td>
                        </tr>
                      )
                    }
                  </For>
                </tbody>
              </table>
            </div>
          </Show>
        </Show>
      </Show>
    </section>
  );
}

function RawTextView(props: { text: string }) {
  const [copied, setCopied] = createSignal(false);
  const [filter, setFilter] = createSignal("");

  const lines = createMemo(() => splitLines(props.text));
  const estTokens = createMemo(() => Math.ceil(props.text.length / 4));

  const copyAll = async () => {
    try {
      await navigator.clipboard.writeText(props.text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = props.text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    }
  };

  const matchQuery = createMemo(() => filter().trim().toLowerCase());

  return (
    <div class="rounded-md border bg-[var(--card)] overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[var(--card-header)] border-b text-xs">
        <div class="flex items-center gap-3 font-mono text-[var(--muted-foreground)]">
          <span class="font-semibold text-[var(--foreground)]">.archetype</span>
          <span>{lines().length.toLocaleString()} lines</span>
          <span>~{estTokens().toLocaleString()} tokens</span>
        </div>
        <div class="flex items-center gap-2">
          <div class="relative">
            <Search
              size={12}
              class="absolute left-2 top-1/2 -translate-y-1/2 text-[var(--muted-foreground)]"
            />
            <input
              type="text"
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
              placeholder="Filter lines…"
              class="pl-6 pr-2 py-1 text-xs font-mono rounded border bg-[var(--background)] focus:outline-none focus:border-[var(--accent)] w-48"
            />
          </div>
          <button
            type="button"
            onClick={copyAll}
            class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded border text-xs font-mono font-medium bg-[var(--background)] hover:bg-[var(--muted)] cursor-pointer transition-colors"
          >
            <Show when={copied()} fallback={<Copy size={12} />}>
              <Check size={12} style={{ color: "var(--add-fg)" }} />
            </Show>
            <span>{copied() ? "Copied" : "Copy for LLM"}</span>
          </button>
        </div>
      </div>

      <div class="overflow-x-auto">
        <table class="diff-table font-mono">
          <colgroup>
            <col style={{ width: "48px" }} />
            <col />
          </colgroup>
          <tbody>
            <For each={lines()}>
              {(line, idx) => {
                const q = matchQuery();
                if (q && !line.toLowerCase().includes(q)) return null;
                const trimmed = line.trimStart();
                const bg = trimmed.startsWith("+ ")
                  ? "var(--add-bg)"
                  : trimmed.startsWith("- ")
                    ? "var(--del-bg)"
                    : undefined;
                const color = trimmed.startsWith("#")
                  ? "var(--muted-foreground)"
                  : undefined;
                return (
                  <tr style={{ background: bg }}>
                    <td class="select-none text-right pr-2.5 pl-1.5 text-[11px] text-[var(--muted-foreground)] border-r align-top">
                      {idx() + 1}
                    </td>
                    <td
                      class="pl-3 pr-3 py-[1px] diff-code align-top"
                      style={{ color }}
                    >
                      <HighlightedLine text={line} />
                    </td>
                  </tr>
                );
              }}
            </For>
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function App() {
  const payload = loadPayload();

  const [dark, setDark] = createSignal(false);
  const [view, setView] = createSignal<"spec" | "raw">("spec");
  const [diffLayout, setDiffLayout] = createSignal<"split" | "unified">("split");
  const [showFullContext, setShowFullContext] = createSignal(false);
  const [search, setSearch] = createSignal("");
  const [activeCategory, setActiveCategory] = createSignal<string>("all");
  const [activeBlockId, setActiveBlockId] = createSignal<string | null>(null);
  const [collapsedIds, setCollapsedIds] = createSignal<Set<string>>(new Set());
  const [copiedTop, setCopiedTop] = createSignal(false);

  onMount(() => {
    const saved = localStorage.getItem("archetype-theme");
    if (saved === "dark") setDark(true);
  });

  createEffect(() => {
    document.documentElement.classList.toggle("dark", dark());
    localStorage.setItem("archetype-theme", dark() ? "dark" : "light");
  });

  if (!payload) {
    return (
      <div class="min-h-screen flex items-center justify-center p-6 font-mono text-sm text-[var(--muted-foreground)]">
        No archetype payload embedded in this document.
      </div>
    );
  }

  if (payload.mode === "atlas" && payload.atlas) {
    return (
      <AtlasIde
        payload={payload}
        atlas={payload.atlas}
        dark={dark}
        onToggleDark={() => setDark((d) => !d)}
      />
    );
  }

  if (payload.mode === "diff" && payload.atlas && payload.base_atlas && payload.diff) {
    return (
      <DiffIde
        payload={payload}
        baseAtlas={payload.base_atlas}
        headAtlas={payload.atlas}
        diff={payload.diff}
        dark={dark}
        onToggleDark={() => setDark((d) => !d)}
      />
    );
  }

  const computedBlocks = createMemo<ComputedBlock[]>(() =>
    payload.blocks.map((block) => {
      const isSingleColumn =
        payload.mode === "atlas" ||
        (block.before.length === 0 &&
          (block.category === "use_cases" ||
            block.category === "internal" ||
            block.change === "unchanged"));
      const ops = isSingleColumn ? [] : computeLineDiff(block.before, block.after);
      const stats = diffStats(ops);
      return {
        block,
        ops,
        added: stats.added,
        removed: stats.removed,
        isSingleColumn,
      };
    }),
  );

  const categories = createMemo(() => {
    const counts = new Map<string, number>();
    for (const item of computedBlocks()) {
      counts.set(item.block.category, (counts.get(item.block.category) ?? 0) + 1);
    }
    const keys = Array.from(counts.keys()).sort((a, b) => {
      const ia = CATEGORY_ORDER.indexOf(a);
      const ib = CATEGORY_ORDER.indexOf(b);
      if (ia !== -1 && ib !== -1) return ia - ib;
      if (ia !== -1) return -1;
      if (ib !== -1) return 1;
      return a.localeCompare(b);
    });
    return keys.map((k) => ({ key: k, count: counts.get(k) ?? 0 }));
  });

  const filteredBlocks = createMemo(() => {
    const cat = activeCategory();
    const q = search().trim().toLowerCase();
    return computedBlocks().filter((item) => {
      if (cat !== "all" && item.block.category !== cat) return false;
      if (!q) return true;
      return (
        item.block.title.toLowerCase().includes(q) ||
        item.block.crate_name.toLowerCase().includes(q) ||
        item.block.category.toLowerCase().includes(q) ||
        item.block.before.toLowerCase().includes(q) ||
        item.block.after.toLowerCase().includes(q)
      );
    });
  });

  const toggleCollapse = (id: string) => {
    setCollapsedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const jumpToBlock = (id: string) => {
    setActiveBlockId(id);
    if (view() !== "spec") setView("spec");
    setCollapsedIds((prev) => {
      if (!prev.has(id)) return prev;
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
    requestAnimationFrame(() => {
      document.getElementById(`block-${id}`)?.scrollIntoView({
        behavior: "smooth",
        block: "start",
      });
    });
  };

  const copyRawTop = async () => {
    try {
      await navigator.clipboard.writeText(payload.raw_text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = payload.raw_text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }
    setCopiedTop(true);
    setTimeout(() => setCopiedTop(false), 1800);
  };

  const totalStats = createMemo(() => {
    let added = 0;
    let removed = 0;
    for (const b of computedBlocks()) {
      added += b.added;
      removed += b.removed;
    }
    return { added, removed };
  });

  return (
    <div class="min-h-screen flex flex-col bg-[var(--background)] text-[var(--foreground)]">
      {/* Top Bar */}
      <header class="sticky top-0 z-20 h-11 px-3 border-b bg-[var(--card-header)] flex items-center justify-between gap-3">
        <div class="flex items-center gap-2.5 min-w-0">
          <span class="font-mono font-bold text-sm tracking-tight">archetype</span>
          <span class="text-[var(--border)]">/</span>
          <span class="font-mono text-xs font-medium truncate">
            {payload.repo_name}
          </span>
          <span class="hidden sm:inline-flex items-center gap-1 font-mono text-[11px] px-2 py-0.5 rounded bg-[var(--muted)] text-[var(--muted-foreground)] truncate max-w-[340px]">
            <Show
              when={payload.mode === "diff" && payload.base_ref}
              fallback={<span>@ {payload.head_ref}</span>}
            >
              <span>{payload.base_ref}</span>
              <span>→</span>
              <span>{payload.head_ref}</span>
            </Show>
          </span>
          <Show when={payload.mode === "diff"}>
            <span class="hidden md:inline-flex items-center gap-1.5 font-mono text-[11px]">
              <span style={{ color: "var(--add-fg)" }}>+{totalStats().added}</span>
              <span style={{ color: "var(--del-fg)" }}>−{totalStats().removed}</span>
            </span>
          </Show>
        </div>

        <div class="flex items-center gap-2 shrink-0">
          {/* Spec Diff vs Raw .archetype */}
          <div class="inline-flex rounded border bg-[var(--background)] p-0.5 text-xs font-mono">
            <button
              type="button"
              onClick={() => setView("spec")}
              class={`px-2 py-0.5 rounded cursor-pointer transition-colors ${
                view() === "spec"
                  ? "bg-[var(--muted)] font-semibold text-[var(--foreground)]"
                  : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
              }`}
            >
              {payload.mode === "diff" ? "Spec Diff" : "Atlas"} ({payload.blocks.length})
            </button>
            <button
              type="button"
              onClick={() => setView("raw")}
              class={`inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer transition-colors ${
                view() === "raw"
                  ? "bg-[var(--muted)] font-semibold text-[var(--foreground)]"
                  : "text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
              }`}
            >
              <FileText size={12} />
              <span>Raw .archetype</span>
            </button>
          </div>

          <Show when={view() === "spec" && payload.mode === "diff"}>
            <div class="inline-flex rounded border bg-[var(--background)] p-0.5 text-xs font-mono">
              <button
                type="button"
                onClick={() => setDiffLayout("split")}
                title="Split diff"
                class={`inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer ${
                  diffLayout() === "split"
                    ? "bg-[var(--muted)] font-semibold text-[var(--foreground)]"
                    : "text-[var(--muted-foreground)]"
                }`}
              >
                <Columns2 size={12} />
                <span class="hidden sm:inline">Split</span>
              </button>
              <button
                type="button"
                onClick={() => setDiffLayout("unified")}
                title="Unified diff"
                class={`inline-flex items-center gap-1 px-2 py-0.5 rounded cursor-pointer ${
                  diffLayout() === "unified"
                    ? "bg-[var(--muted)] font-semibold text-[var(--foreground)]"
                    : "text-[var(--muted-foreground)]"
                }`}
              >
                <Rows2 size={12} />
                <span class="hidden sm:inline">Unified</span>
              </button>
            </div>

            <button
              type="button"
              onClick={() => setShowFullContext((v) => !v)}
              title={showFullContext() ? "Fold unchanged lines" : "Show all unchanged lines"}
              class="inline-flex items-center gap-1 px-2 py-1 rounded border bg-[var(--background)] hover:bg-[var(--muted)] text-xs font-mono text-[var(--muted-foreground)] hover:text-[var(--foreground)] cursor-pointer"
            >
              <Show when={showFullContext()} fallback={<UnfoldVertical size={12} />}>
                <FoldVertical size={12} />
              </Show>
              <span class="hidden md:inline">
                {showFullContext() ? "Full" : "Context"}
              </span>
            </button>
          </Show>

          <button
            type="button"
            onClick={copyRawTop}
            title="Copy raw .archetype text for LLM"
            class="inline-flex items-center gap-1 px-2 py-1 rounded border bg-[var(--background)] hover:bg-[var(--muted)] text-xs font-mono cursor-pointer"
          >
            <Show when={copiedTop()} fallback={<Copy size={12} />}>
              <Check size={12} style={{ color: "var(--add-fg)" }} />
            </Show>
            <span class="hidden sm:inline">{copiedTop() ? "Copied" : "Copy LLM"}</span>
          </button>

          <button
            type="button"
            onClick={() => setDark((d) => !d)}
            title="Toggle theme"
            class="p-1.5 rounded border bg-[var(--background)] hover:bg-[var(--muted)] text-[var(--muted-foreground)] hover:text-[var(--foreground)] cursor-pointer"
          >
            <Show when={dark()} fallback={<Moon size={13} />}>
              <Sun size={13} />
            </Show>
          </button>
        </div>
      </header>

      {/* Body */}
      <div class="flex flex-1 min-h-0">
        {/* Sidebar */}
        <Show when={view() === "spec"}>
          <aside class="w-64 shrink-0 border-r bg-[var(--sidebar)] flex flex-col sticky top-11 h-[calc(100vh-2.75rem)]">
            <div class="p-2.5 border-b space-y-2">
              <div class="relative">
                <Search
                  size={12}
                  class="absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--muted-foreground)]"
                />
                <input
                  type="text"
                  value={search()}
                  onInput={(e) => setSearch(e.currentTarget.value)}
                  placeholder="Filter blocks or spec…"
                  class="w-full pl-7 pr-2 py-1 text-xs font-mono rounded border bg-[var(--background)] focus:outline-none focus:border-[var(--accent)]"
                />
              </div>

              <div class="flex flex-wrap gap-1">
                <button
                  type="button"
                  onClick={() => setActiveCategory("all")}
                  class={`px-1.5 py-0.5 rounded text-[11px] font-mono cursor-pointer border ${
                    activeCategory() === "all"
                      ? "bg-[var(--foreground)] text-[var(--background)] border-[var(--foreground)]"
                      : "bg-[var(--background)] text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                  }`}
                >
                  all ({payload.blocks.length})
                </button>
                <For each={categories()}>
                  {(c) => (
                    <button
                      type="button"
                      onClick={() => setActiveCategory(c.key)}
                      class={`px-1.5 py-0.5 rounded text-[11px] font-mono cursor-pointer border ${
                        activeCategory() === c.key
                          ? "bg-[var(--foreground)] text-[var(--background)] border-[var(--foreground)]"
                          : "bg-[var(--background)] text-[var(--muted-foreground)] hover:text-[var(--foreground)]"
                      }`}
                    >
                      {c.key} ({c.count})
                    </button>
                  )}
                </For>
              </div>
            </div>

            <nav class="flex-1 overflow-y-auto p-1.5 space-y-0.5">
              <For each={filteredBlocks()}>
                {(item) => {
                  const b = changeSymbol(item.block.change);
                  const isActive = () => activeBlockId() === item.block.id;
                  return (
                    <button
                      type="button"
                      onClick={() => jumpToBlock(item.block.id)}
                      class={`w-full text-left px-2 py-1.5 rounded flex items-start gap-2 cursor-pointer transition-colors ${
                        isActive()
                          ? "bg-[var(--muted)]"
                          : "hover:bg-[var(--muted)]/60"
                      }`}
                    >
                      <span
                        class="inline-flex items-center justify-center w-4 h-4 mt-0.5 rounded font-mono text-[10px] font-bold shrink-0"
                        style={{ background: b.bg, color: b.fg }}
                      >
                        {b.sym}
                      </span>
                      <div class="min-w-0 flex-1">
                        <div class="font-mono text-[11px] text-[var(--foreground)] truncate">
                          {item.block.title}
                        </div>
                        <div class="flex items-center justify-between gap-1 font-mono text-[10px] text-[var(--muted-foreground)]">
                          <span class="truncate">{item.block.crate_name}</span>
                          <Show when={!item.isSingleColumn}>
                            <span class="shrink-0 flex items-center gap-1">
                              <Show when={item.added > 0}>
                                <span style={{ color: "var(--add-fg)" }}>
                                  +{item.added}
                                </span>
                              </Show>
                              <Show when={item.removed > 0}>
                                <span style={{ color: "var(--del-fg)" }}>
                                  −{item.removed}
                                </span>
                              </Show>
                            </span>
                          </Show>
                        </div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </nav>
          </aside>
        </Show>

        {/* Main Content */}
        <main class="flex-1 min-w-0 p-3 space-y-3">
          <Show
            when={view() === "spec"}
            fallback={<RawTextView text={payload.raw_text} />}
          >
            <Show
              when={filteredBlocks().length > 0}
              fallback={
                <div class="rounded-md border p-8 text-center font-mono text-xs text-[var(--muted-foreground)]">
                  {payload.blocks.length === 0
                    ? "No domain spec changes detected."
                    : "No blocks match the current filter."}
                </div>
              }
            >
              <For each={filteredBlocks()}>
                {(item) => (
                  <SpecBlockCard
                    item={item}
                    payload={payload}
                    diffLayout={diffLayout()}
                    showFullContext={showFullContext()}
                    collapsed={collapsedIds().has(item.block.id)}
                    onToggleCollapse={() => toggleCollapse(item.block.id)}
                  />
                )}
              </For>
            </Show>
          </Show>
        </main>
      </div>
    </div>
  );
}
