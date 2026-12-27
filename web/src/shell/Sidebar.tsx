import { createEffect, createMemo, createSignal, For, Match, Show, Switch } from "solid-js";
import { Link, useLocation, useNavigate } from "@tanstack/solid-router";
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  FileCode2,
  Folder,
  FolderOpen,
  GitBranch,
  GitPullRequest,
  Layers,
  Loader2,
  Minimize2,
  Network,
  RefreshCw,
  Search,
  ShieldAlert,
  Terminal,
  X,
} from "@/components/icons";
import { api, type SourceMatch, type SpecFileDiff } from "@/lib/api";
import {
  getFileBaseName,
  inferPillarFromPath,
  PILLAR_META,
  PILLAR_ORDER,
  type PillarKey,
} from "@/lib/pillars";
import { useWorkbench } from "@/lib/workbench";
import { CompileForm } from "@/components/CompileForm";

interface CrateGroup {
  crateName: string | null;
  files: string[];
}

interface PillarTree {
  pillar: PillarKey;
  totalFiles: number;
  groups: CrateGroup[];
}

function buildPillarTrees(
  filesByPillar: Record<string, string[]>,
  filterQuery: string,
): PillarTree[] {
  const q = filterQuery.trim().toLowerCase();
  const trees: PillarTree[] = [];

  for (const pillar of PILLAR_ORDER) {
    const raw = filesByPillar[pillar] ?? [];
    const matched = q
      ? raw.filter((p) => p.toLowerCase().includes(q))
      : raw.slice();
    if (matched.length === 0) continue;

    matched.sort();

    const groupMap = new Map<string, string[]>();
    const flatFiles: string[] = [];

    for (const relPath of matched) {
      const parts = relPath.split("/");
      if (parts.length >= 3) {
        const crateName = parts[1];
        const arr = groupMap.get(crateName);
        if (arr) arr.push(relPath);
        else groupMap.set(crateName, [relPath]);
      } else {
        flatFiles.push(relPath);
      }
    }

    const groups: CrateGroup[] = [];
    if (flatFiles.length > 0) {
      groups.push({ crateName: null, files: flatFiles });
    }
    const crateNames = Array.from(groupMap.keys()).sort();
    for (const crateName of crateNames) {
      groups.push({ crateName, files: groupMap.get(crateName)! });
    }

    trees.push({
      pillar,
      totalFiles: matched.length,
      groups,
    });
  }

  return trees;
}

interface ReviewPillarGroup {
  pillar: PillarKey;
  diffs: SpecFileDiff[];
}

function buildReviewGroups(
  diffs: SpecFileDiff[],
  filterQuery: string,
): ReviewPillarGroup[] {
  const q = filterQuery.trim().toLowerCase();
  const filtered = q
    ? diffs.filter((d) => d.rel_path.toLowerCase().includes(q))
    : diffs;

  const byPillar = new Map<PillarKey, SpecFileDiff[]>();
  for (const d of filtered) {
    const p = inferPillarFromPath(d.rel_path);
    const list = byPillar.get(p);
    if (list) list.push(d);
    else byPillar.set(p, [d]);
  }

  const out: ReviewPillarGroup[] = [];
  for (const pillar of PILLAR_ORDER) {
    const list = byPillar.get(pillar);
    if (list && list.length > 0) {
      list.sort((a, b) => a.rel_path.localeCompare(b.rel_path));
      out.push({ pillar, diffs: list });
    }
  }
  return out;
}

function gitDecorator(change: SpecFileDiff["change"]): {
  letter: string;
  color: string;
} {
  if (change === "new") return { letter: "A", color: "#73c991" };
  if (change === "removed") return { letter: "D", color: "#c74e39" };
  return { letter: "M", color: "#e2c08d" };
}

function ExplorerView() {
  const wb = useWorkbench();
  const navigate = useNavigate();
  const pathname = useLocation({ select: (loc) => loc.pathname });

  const [filter, setFilter] = createSignal("");
  const [expandedPillars, setExpandedPillars] = createSignal<Record<string, boolean>>({
    entities: true,
    services: false,
    effects: false,
    jobs: false,
    events: false,
    db: false,
    accounting: false,
    graphql: false,
    crates: false,
  });
  const [expandedCrates, setExpandedCrates] = createSignal<Record<string, boolean>>({});
  const [collapsedReviewPillars, setCollapsedReviewPillars] = createSignal<
    Record<string, boolean>
  >({});
  const [reviewTreeScope, setReviewTreeScope] = createSignal<"changed" | "all">("changed");
  const [analysisOpen, setAnalysisOpen] = createSignal(false);

  const atlasTrees = createMemo(() => {
    const atlas = wb.activeAtlas();
    if (!atlas) return [];
    return buildPillarTrees(atlas.index.files, filter());
  });

  const reviewBaseAtlasTrees = createMemo(() => {
    const atlas = wb.activeReviewBaseAtlas();
    if (!atlas) return [];
    return buildPillarTrees(atlas.index.files, filter());
  });

  const reviewDiffByPath = createMemo(() => {
    const rev = wb.activeReview();
    const map = new Map<string, SpecFileDiff>();
    if (!rev) return map;
    for (const d of rev.bundle.spec_diffs) map.set(d.rel_path, d);
    return map;
  });

  const reviewGroups = createMemo(() => {
    const rev = wb.activeReview();
    if (!rev) return [];
    return buildReviewGroups(rev.bundle.spec_diffs, filter());
  });

  // Auto-expand pillar & crate of the currently active atlas spec file
  createEffect(() => {
    const spec = wb.activeSpec();
    if (!spec) return;
    const pillar = inferPillarFromPath(spec.relPath);
    const parts = spec.relPath.split("/");
    setExpandedPillars((prev) => (prev[pillar] ? prev : { ...prev, [pillar]: true }));
    if (parts.length >= 3) {
      const key = `${pillar}/${parts[1]}`;
      setExpandedCrates((prev) => (prev[key] ? prev : { ...prev, [key]: true }));
    }
  });

  const togglePillar = (p: string) => {
    setExpandedPillars((prev) => ({ ...prev, [p]: !prev[p] }));
  };

  const toggleCrate = (key: string) => {
    setExpandedCrates((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const toggleReviewPillar = (p: string) => {
    setCollapsedReviewPillars((prev) => ({ ...prev, [p]: !prev[p] }));
  };

  const collapseAll = () => {
    if (wb.workspaceMode() === "review") {
      const all: Record<string, boolean> = {};
      for (const p of PILLAR_ORDER) all[p] = true;
      setCollapsedReviewPillars(all);
    } else {
      setExpandedPillars({});
      setExpandedCrates({});
    }
  };

  const isFiltering = () => filter().trim().length > 0;

  const workspaceSelectValue = () => {
    if (wb.workspaceMode() === "review" && wb.activeReviewId()) {
      return `review:${wb.activeReviewId()}`;
    }
    if (wb.activeAtlasId()) {
      return `atlas:${wb.activeAtlasId()}`;
    }
    return "";
  };

  const onWorkspaceChange = (val: string) => {
    if (val.startsWith("review:")) {
      const id = val.slice("review:".length);
      wb.setWorkspaceMode("review");
      wb.setActiveReviewId(id);
      void navigate({ to: "/reviews/$reviewId", params: { reviewId: id } });
    } else if (val.startsWith("atlas:")) {
      const id = val.slice("atlas:".length);
      wb.setWorkspaceMode("atlas");
      wb.setActiveAtlasId(id);
      void navigate({ to: "/atlases/$atlasId", params: { atlasId: id } });
    }
  };

  const hasAnyWorkspace = () =>
    wb.history().atlases.length > 0 || wb.history().reviews.length > 0;

  return (
    <div class="flex h-full flex-col">
      {/* Header */}
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Explorer</span>
        <div class="flex items-center gap-1">
          <button
            type="button"
            onClick={() => void wb.refreshHistory()}
            class="rounded p-1 transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
            title="Refresh"
          >
            <RefreshCw class="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={collapseAll}
            class="rounded p-1 transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg-bright)]"
            title="Collapse Folders"
          >
            <Minimize2 class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Unified Workspace Switcher (Reviews + Atlases) & Filter */}
      <div class="shrink-0 border-b border-[var(--vscode-border)] bg-[#1c1c1c] p-2">
        <Show
          when={hasAnyWorkspace()}
          fallback={
            <div class="flex items-center justify-between text-[11.5px] text-[var(--vscode-fg-muted)]">
              <span>No workspace</span>
              <Link to="/compile" class="text-[var(--vscode-accent)] hover:underline">
                Compile
              </Link>
            </div>
          }
        >
          <div class="flex items-center gap-1.5">
            <select
              value={workspaceSelectValue()}
              onChange={(e) => onWorkspaceChange(e.currentTarget.value)}
              class="min-w-0 flex-1 truncate rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] px-2 py-1 font-mono text-[11.5px] text-[var(--vscode-fg-bright)] outline-none focus:border-[var(--vscode-accent)]"
            >
              <Show when={wb.history().reviews.length > 0}>
                <optgroup label="PR / Commit Reviews">
                  <For each={wb.history().reviews}>
                    {(r) => (
                      <option value={`review:${r.id}`}>
                        PR {r.pr_number ? `#${r.pr_number}` : r.head_sha.slice(0, 7)} · {r.repo}
                      </option>
                    )}
                  </For>
                </optgroup>
              </Show>
              <Show when={wb.history().atlases.length > 0}>
                <optgroup label="Repos / Commits">
                  <For each={wb.history().atlases}>
                    {(a) => (
                      <option value={`atlas:${a.id}`}>
                        {a.owner}/{a.repo} ({a.sha.slice(0, 7)})
                      </option>
                    )}
                  </For>
                </optgroup>
              </Show>
            </select>

            <Show
              when={wb.workspaceMode() === "review" && wb.activeReview()}
              fallback={
                <Show when={wb.activeAtlasId()}>
                  {(id) => (
                    <Link
                      to="/atlases/$atlasId"
                      params={{ atlasId: id() }}
                      class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] p-1 text-[var(--vscode-fg-muted)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                      title="Repo Index"
                    >
                      <Layers class="h-3.5 w-3.5" />
                    </Link>
                  )}
                </Show>
              }
            >
              {(rev) => (
                <Show when={rev().meta.github_url}>
                  {(url) => (
                    <a
                      href={url()}
                      target="_blank"
                      rel="noreferrer"
                      class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] p-1 text-[var(--vscode-fg-muted)] transition hover:border-[var(--vscode-accent)] hover:text-white"
                      title="Open PR on GitHub"
                    >
                      <ExternalLink class="h-3.5 w-3.5" />
                    </a>
                  )}
                </Show>
              )}
            </Show>
          </div>

          {/* Filter Input */}
          <div class="relative mt-2">
            <Search class="pointer-events-none absolute top-1.5 left-2 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
            <input
              type="text"
              value={filter()}
              onInput={(e) => setFilter(e.currentTarget.value)}
              placeholder="Filter..."
              class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1 pr-6 pl-7 font-mono text-[11.5px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)]"
            />
            <Show when={filter().length > 0}>
              <button
                type="button"
                onClick={() => setFilter("")}
                class="absolute top-1.5 right-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
              >
                <X class="h-3.5 w-3.5" />
              </button>
            </Show>
          </div>
        </Show>
      </div>

      {/* Tree Content: switches cleanly between Review Explorer and Atlas Explorer */}
      <div class="min-h-0 flex-1 overflow-hidden select-none">
        <Switch>
          {/* REVIEW EXPLORER */}
          <Match when={wb.workspaceMode() === "review"}>
            <Show
              when={wb.activeReview()}
              fallback={
                <div class="flex items-center gap-2 px-3 py-4 text-[12px] text-[var(--vscode-fg-muted)]">
                  <Loader2 class="h-3.5 w-3.5 animate-spin" />
                  Loading review...
                </div>
              }
            >
              {(rev) => {
                const reviewId = () => rev().meta.id;
                const stackCount = () =>
                  rev().bundle.stacks.api_stacks.length +
                  rev().bundle.stacks.trigger_stacks.length +
                  rev().bundle.stacks.plan_chains.length;
                const radarCount = () => rev().bundle.radar.length;
                const highCount = () => rev().bundle.summary.high_alerts;

                const isPathActive = (target: string) =>
                  decodeURIComponent(pathname()) === decodeURIComponent(target);

                const copyMcpPrompt = () => {
                  const prompt = `Use the archetype MCP tool \`get_review\` with review_id="${reviewId()}" to independently review this PR's domain invariance against its stated intent.`;
                  void navigator.clipboard.writeText(prompt);
                  wb.flashStatus("Copied MCP review prompt");
                };

                return (
                  <div class="flex h-full flex-col">
                    {/* Compact PR Title + Copy MCP + Scope toggle row */}
                    <div class="mb-1 shrink-0 border-b border-[var(--vscode-border)] px-2.5 pb-2 pt-1">
                      <div
                        class="truncate text-[11.5px] font-medium text-[var(--vscode-fg-bright)]"
                        title={rev().meta.title || reviewId()}
                      >
                        {rev().meta.title || reviewId()}
                      </div>
                      <div class="mt-1 flex items-center justify-between gap-2 font-mono text-[10.5px] text-[var(--vscode-fg-muted)]">
                        <span class="truncate">
                          {rev().meta.base_sha.slice(0, 7)}..{rev().meta.head_sha.slice(0, 7)}
                        </span>
                        <button
                          type="button"
                          onClick={copyMcpPrompt}
                          class="inline-flex shrink-0 items-center gap-1 text-[#4ec9b0] hover:underline"
                          title="Copy MCP review prompt"
                        >
                          <Terminal class="h-3 w-3" />
                          <span>MCP</span>
                        </button>
                      </div>
                      <Show when={rev().meta.has_base}>
                        <div class="mt-1.5 grid grid-cols-2 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-elevated)] p-[1px] font-mono text-[10.5px]">
                          <button
                            type="button"
                            onClick={() => setReviewTreeScope("changed")}
                            class={`rounded-[2px] py-[2px] text-center transition ${
                              reviewTreeScope() === "changed"
                                ? "bg-[var(--vscode-active)] text-white"
                                : "text-[var(--vscode-fg-muted)] hover:text-white"
                            }`}
                          >
                            Changed ({rev().bundle.spec_diffs.length})
                          </button>
                          <button
                            type="button"
                            onClick={() => setReviewTreeScope("all")}
                            class={`rounded-[2px] py-[2px] text-center transition ${
                              reviewTreeScope() === "all"
                                ? "bg-[var(--vscode-active)] text-white"
                                : "text-[var(--vscode-fg-muted)] hover:text-white"
                            }`}
                          >
                            Base
                          </button>
                        </div>
                      </Show>
                    </div>

                    {/* Tree: Changed Spec Files OR full PR Base Atlas with M/A/D markers */}
                    <div class="min-h-0 flex-1 overflow-y-auto">
                      <Show
                        when={reviewTreeScope() === "all" && rev().meta.has_base}
                        fallback={
                          <For each={reviewGroups()}>
                            {(group) => {
                              const pm = PILLAR_META[group.pillar];
                              const isOpen = () =>
                                isFiltering() || !collapsedReviewPillars()[group.pillar];
                              return (
                                <div>
                                  <button
                                    type="button"
                                    onClick={() => toggleReviewPillar(group.pillar)}
                                    class="flex w-full items-center gap-1.5 px-2 py-[3px] text-left text-[12px] transition hover:bg-[var(--vscode-hover)]"
                                  >
                                    <Show
                                      when={isOpen()}
                                      fallback={
                                        <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                                      }
                                    >
                                      <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                                    </Show>
                                    <span
                                      class="inline-block h-2 w-2 shrink-0 rounded-full"
                                      style={{ background: pm.color }}
                                    />
                                    <span class="min-w-0 flex-1 truncate font-medium text-[var(--vscode-fg)]">
                                      {pm.label}
                                    </span>
                                    <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                                      {group.diffs.length}
                                    </span>
                                  </button>

                                  <Show when={isOpen()}>
                                    <For each={group.diffs}>
                                      {(diff) => {
                                        const targetPath = `/reviews/${reviewId()}/diff/${diff.rel_path}`;
                                        const dec = gitDecorator(diff.change);
                                        return (
                                          <Link
                                            to="/reviews/$reviewId/diff/$"
                                            params={{
                                              reviewId: reviewId(),
                                              _splat: diff.rel_path,
                                            }}
                                            class={`flex items-center justify-between gap-2 py-[3px] pr-2.5 pl-7 font-mono text-[12px] transition ${
                                              isPathActive(targetPath)
                                                ? "bg-[var(--vscode-selection)] text-white"
                                                : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                            }`}
                                            title={`${diff.rel_path} (+${diff.added_lines} -${diff.removed_lines})`}
                                          >
                                            <span class="min-w-0 flex-1 truncate">
                                              {getFileBaseName(diff.rel_path)}
                                            </span>
                                            <span
                                              class="shrink-0 text-[11px] font-semibold"
                                              style={{ color: dec.color }}
                                            >
                                              {dec.letter}
                                            </span>
                                          </Link>
                                        );
                                      }}
                                    </For>
                                  </Show>
                                </div>
                              );
                            }}
                          </For>
                        }
                      >
                        <Show
                          when={wb.activeReviewBaseAtlas()}
                          fallback={
                            <div class="flex items-center gap-2 px-3 py-4 text-[12px] text-[var(--vscode-fg-muted)]">
                              <Loader2 class="h-3.5 w-3.5 animate-spin" />
                              Loading base...
                            </div>
                          }
                        >
                          <For each={reviewBaseAtlasTrees()}>
                            {(tree) => {
                              const pm = PILLAR_META[tree.pillar];
                              const isOpen = () =>
                                isFiltering() || !!expandedPillars()[tree.pillar];
                              const renderFileRow = (relPath: string, indentClass: string) => {
                                const diffEntry = reviewDiffByPath().get(relPath);
                                if (diffEntry) {
                                  const dec = gitDecorator(diffEntry.change);
                                  const targetPath = `/reviews/${reviewId()}/diff/${relPath}`;
                                  return (
                                    <Link
                                      to="/reviews/$reviewId/diff/$"
                                      params={{ reviewId: reviewId(), _splat: relPath }}
                                      class={`flex items-center justify-between gap-2 py-[3px] pr-2.5 ${indentClass} font-mono text-[12px] transition ${
                                        isPathActive(targetPath)
                                          ? "bg-[var(--vscode-selection)] text-white"
                                          : "text-[#e2c08d] hover:bg-[var(--vscode-hover)]"
                                      }`}
                                      title={`${relPath} (+${diffEntry.added_lines} -${diffEntry.removed_lines})`}
                                    >
                                      <span class="min-w-0 flex-1 truncate">
                                        {getFileBaseName(relPath)}
                                      </span>
                                      <span
                                        class="shrink-0 text-[11px] font-semibold"
                                        style={{ color: dec.color }}
                                      >
                                        {dec.letter}
                                      </span>
                                    </Link>
                                  );
                                }
                                const targetPath = `/reviews/${reviewId()}/base/${relPath}`;
                                return (
                                  <Link
                                    to="/reviews/$reviewId/base/$"
                                    params={{ reviewId: reviewId(), _splat: relPath }}
                                    class={`flex items-center gap-1.5 py-[3px] pr-2.5 ${indentClass} font-mono text-[12px] transition ${
                                      isPathActive(targetPath)
                                        ? "bg-[var(--vscode-selection)] text-white"
                                        : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                    }`}
                                    title={relPath}
                                  >
                                    <span class="min-w-0 flex-1 truncate">
                                      {getFileBaseName(relPath)}
                                    </span>
                                  </Link>
                                );
                              };

                              return (
                                <div>
                                  <button
                                    type="button"
                                    onClick={() => togglePillar(tree.pillar)}
                                    class="flex w-full items-center gap-1.5 px-2 py-[3px] text-left text-[12px] transition hover:bg-[var(--vscode-hover)]"
                                  >
                                    <Show
                                      when={isOpen()}
                                      fallback={
                                        <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                                      }
                                    >
                                      <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                                    </Show>
                                    <span
                                      class="inline-block h-2 w-2 shrink-0 rounded-full"
                                      style={{ background: pm.color }}
                                    />
                                    <span class="min-w-0 flex-1 truncate font-medium text-[var(--vscode-fg)]">
                                      {pm.label}
                                    </span>
                                    <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                                      {tree.totalFiles}
                                    </span>
                                  </button>

                                  <Show when={isOpen()}>
                                    <For each={tree.groups}>
                                      {(grp) => (
                                        <Show
                                          when={grp.crateName}
                                          fallback={
                                            <For each={grp.files}>
                                              {(relPath) => renderFileRow(relPath, "pl-7")}
                                            </For>
                                          }
                                        >
                                          {(crateName) => {
                                            const ck = `${tree.pillar}/${crateName()}`;
                                            const crateHasChanges = () =>
                                              grp.files.some((f) => reviewDiffByPath().has(f));
                                            const crateOpen = () =>
                                              isFiltering() || !!expandedCrates()[ck];
                                            return (
                                              <div>
                                                <button
                                                  type="button"
                                                  onClick={() => toggleCrate(ck)}
                                                  class="flex w-full items-center gap-1.5 py-[2.5px] pr-2.5 pl-5 text-left font-mono text-[11.5px] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                                                >
                                                  <Show
                                                    when={crateOpen()}
                                                    fallback={<ChevronRight class="h-3 w-3 shrink-0" />}
                                                  >
                                                    <ChevronDown class="h-3 w-3 shrink-0" />
                                                  </Show>
                                                  <Folder class="h-3.5 w-3.5 shrink-0 text-[#c09553]/80" />
                                                  <span
                                                    class={`min-w-0 flex-1 truncate ${
                                                      crateHasChanges() ? "text-[#e2c08d]" : ""
                                                    }`}
                                                  >
                                                    {crateName()}
                                                  </span>
                                                  <span class="text-[10px] opacity-65 tabular-nums">
                                                    {grp.files.length}
                                                  </span>
                                                </button>
                                                <Show when={crateOpen()}>
                                                  <For each={grp.files}>
                                                    {(relPath) => renderFileRow(relPath, "pl-10")}
                                                  </For>
                                                </Show>
                                              </div>
                                            );
                                          }}
                                        </Show>
                                      )}
                                    </For>
                                  </Show>
                                </div>
                              );
                            }}
                          </For>
                        </Show>
                      </Show>
                    </div>

                    {/* Collapsed-by-default Analysis drawer pinned to bottom (VS Code Outline/Timeline style) */}
                    <div class="shrink-0 border-t border-[var(--vscode-border)]">
                      <button
                        type="button"
                        onClick={() => setAnalysisOpen((v) => !v)}
                        class="flex h-[24px] w-full items-center justify-between px-2 text-[10.5px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)] transition hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                      >
                        <span class="flex items-center gap-1">
                          <Show
                            when={analysisOpen()}
                            fallback={<ChevronRight class="h-3.5 w-3.5" />}
                          >
                            <ChevronDown class="h-3.5 w-3.5" />
                          </Show>
                          <span>Analysis</span>
                        </span>
                        <Show when={radarCount() > 0}>
                          <span
                            class={`font-mono text-[10px] tabular-nums ${
                              highCount() > 0 ? "text-[#f14c4c]" : "text-[#cca700]"
                            }`}
                          >
                            {radarCount()}
                          </span>
                        </Show>
                      </button>

                      <Show when={analysisOpen()}>
                        <div class="pb-1">
                          <Link
                            to="/reviews/$reviewId/radar"
                            params={{ reviewId: reviewId() }}
                            class={`flex items-center justify-between gap-2 px-3 py-[3px] font-mono text-[11.5px] transition ${
                              isPathActive(`/reviews/${reviewId()}/radar`)
                                ? "bg-[var(--vscode-selection)] text-white"
                                : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                            }`}
                          >
                            <span class="flex min-w-0 items-center gap-1.5 truncate">
                              <Show
                                when={highCount() > 0}
                                fallback={<AlertTriangle class="h-3 w-3 shrink-0 text-[#cca700]" />}
                              >
                                <ShieldAlert class="h-3 w-3 shrink-0 text-[#f14c4c]" />
                              </Show>
                              <span class="truncate">omission-radar</span>
                            </span>
                            <span class="shrink-0 text-[10.5px] tabular-nums">
                              {radarCount()}
                            </span>
                          </Link>

                          <Link
                            to="/reviews/$reviewId/stacks"
                            params={{ reviewId: reviewId() }}
                            class={`flex items-center justify-between gap-2 px-3 py-[3px] font-mono text-[11.5px] transition ${
                              isPathActive(`/reviews/${reviewId()}/stacks`)
                                ? "bg-[var(--vscode-selection)] text-white"
                                : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                            }`}
                          >
                            <span class="flex min-w-0 items-center gap-1.5 truncate">
                              <GitBranch class="h-3 w-3 shrink-0 text-[#c586c0]" />
                              <span class="truncate">touched-stacks</span>
                            </span>
                            <span class="shrink-0 text-[10.5px] tabular-nums">
                              {stackCount()}
                            </span>
                          </Link>

                          <Link
                            to="/reviews/$reviewId/raw"
                            params={{ reviewId: reviewId() }}
                            class={`flex items-center justify-between gap-2 px-3 py-[3px] font-mono text-[11.5px] transition ${
                              isPathActive(`/reviews/${reviewId()}/raw`)
                                ? "bg-[var(--vscode-selection)] text-white"
                                : "text-[var(--vscode-fg-muted)] hover:bg-[var(--vscode-hover)] hover:text-[var(--vscode-fg)]"
                            }`}
                          >
                            <span class="flex min-w-0 items-center gap-1.5 truncate">
                              <FileCode2 class="h-3 w-3 shrink-0 text-[#569cd6]" />
                              <span class="truncate">review.spec</span>
                            </span>
                          </Link>
                        </div>
                      </Show>
                    </div>
                  </div>
                );
              }}
            </Show>
          </Match>

          {/* ATLAS EXPLORER */}
          <Match when={wb.workspaceMode() === "atlas"}>
            <Show when={wb.atlasLoading() && !wb.activeAtlas()}>
              <div class="flex items-center gap-2 px-3 py-4 text-[12px] text-[var(--vscode-fg-muted)]">
                <Loader2 class="h-3.5 w-3.5 animate-spin" />
                Loading repo...
              </div>
            </Show>

            <Show when={wb.activeAtlas()}>
              {(atlas) => (
                <div class="h-full overflow-y-auto py-1">
                  <For each={atlasTrees()}>
                    {(tree) => {
                      const meta = PILLAR_META[tree.pillar];
                      const isOpen = () => isFiltering() || !!expandedPillars()[tree.pillar];
                      return (
                        <div>
                          <button
                            type="button"
                            onClick={() => togglePillar(tree.pillar)}
                            class="flex w-full items-center gap-1.5 px-2 py-[3px] text-left text-[12px] transition hover:bg-[var(--vscode-hover)]"
                          >
                            <Show
                              when={isOpen()}
                              fallback={
                                <ChevronRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                              }
                            >
                              <ChevronDown class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                            </Show>
                            <span
                              class="inline-block h-2 w-2 shrink-0 rounded-full"
                              style={{ background: meta.color }}
                            />
                            <span class="min-w-0 flex-1 truncate font-medium text-[var(--vscode-fg)]">
                              {meta.label}
                            </span>
                            <span class="font-mono text-[10.5px] text-[var(--vscode-fg-muted)] tabular-nums">
                              {tree.totalFiles}
                            </span>
                          </button>

                          <Show when={isOpen()}>
                            <For each={tree.groups}>
                              {(group) => {
                                if (!group.crateName) {
                                  return (
                                    <For each={group.files}>
                                      {(relPath) => {
                                        const targetPath = `/atlases/${atlas().meta.id}/spec/${relPath}`;
                                        const isActive = () =>
                                          decodeURIComponent(pathname()) ===
                                          decodeURIComponent(targetPath);
                                        return (
                                          <Link
                                            to="/atlases/$atlasId/spec/$"
                                            params={{
                                              atlasId: atlas().meta.id,
                                              _splat: relPath,
                                            }}
                                            class={`flex items-center gap-1.5 py-[2.5px] pr-2 pl-7 font-mono text-[12px] transition ${
                                              isActive()
                                                ? "bg-[var(--vscode-selection)] text-white"
                                                : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                            }`}
                                            title={relPath}
                                          >
                                            <span
                                              class="inline-block h-1.5 w-1.5 shrink-0 rounded-full opacity-80"
                                              style={{ background: meta.color }}
                                            />
                                            <span class="truncate">
                                              {getFileBaseName(relPath)}
                                            </span>
                                          </Link>
                                        );
                                      }}
                                    </For>
                                  );
                                }

                                const crateKey = `${tree.pillar}/${group.crateName}`;
                                const crateOpen = () =>
                                  isFiltering() || !!expandedCrates()[crateKey];

                                return (
                                  <div>
                                    <button
                                      type="button"
                                      onClick={() => toggleCrate(crateKey)}
                                      class="flex w-full items-center gap-1.5 py-[2.5px] pr-2 pl-5 text-left text-[12px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)]"
                                    >
                                      <Show
                                        when={crateOpen()}
                                        fallback={
                                          <ChevronRight class="h-3 w-3 shrink-0 text-[var(--vscode-fg-muted)]" />
                                        }
                                      >
                                        <ChevronDown class="h-3 w-3 shrink-0 text-[var(--vscode-fg-muted)]" />
                                      </Show>
                                      <Show
                                        when={crateOpen()}
                                        fallback={
                                          <Folder class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-muted)]" />
                                        }
                                      >
                                        <FolderOpen class="h-3.5 w-3.5 shrink-0 text-[#dcb67a]" />
                                      </Show>
                                      <span class="min-w-0 flex-1 truncate font-mono text-[11.5px]">
                                        {group.crateName}
                                      </span>
                                      <span class="font-mono text-[10px] text-[var(--vscode-fg-muted)] tabular-nums">
                                        {group.files.length}
                                      </span>
                                    </button>

                                    <Show when={crateOpen()}>
                                      <For each={group.files}>
                                        {(relPath) => {
                                          const targetPath = `/atlases/${atlas().meta.id}/spec/${relPath}`;
                                          const isActive = () =>
                                            decodeURIComponent(pathname()) ===
                                            decodeURIComponent(targetPath);
                                          return (
                                            <Link
                                              to="/atlases/$atlasId/spec/$"
                                              params={{
                                                atlasId: atlas().meta.id,
                                                _splat: relPath,
                                              }}
                                              class={`flex items-center gap-1.5 py-[2.5px] pr-2 pl-10 font-mono text-[12px] transition ${
                                                isActive()
                                                  ? "bg-[var(--vscode-selection)] text-white"
                                                  : "text-[var(--vscode-fg)] hover:bg-[var(--vscode-hover)]"
                                              }`}
                                              title={relPath}
                                            >
                                              <span
                                                class="inline-block h-1.5 w-1.5 shrink-0 rounded-full opacity-80"
                                                style={{ background: meta.color }}
                                              />
                                              <span class="truncate">
                                                {getFileBaseName(relPath)}
                                              </span>
                                            </Link>
                                          );
                                        }}
                                      </For>
                                    </Show>
                                  </div>
                                );
                              }}
                            </For>
                          </Show>
                        </div>
                      );
                    }}
                  </For>

                  <Show when={atlasTrees().length === 0}>
                    <div class="px-3 py-4 text-center text-[12px] text-[var(--vscode-fg-muted)]">
                      No matches
                    </div>
                  </Show>
                </div>
              )}
            </Show>
          </Match>
        </Switch>
      </div>
    </div>
  );
}

function SearchView() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const [query, setQuery] = createSignal("");
  const [sourceResults, setSourceResults] = createSignal<SourceMatch[]>([]);
  const [searching, setSearching] = createSignal(false);

  const fileMatches = createMemo(() => {
    const atlas = wb.activeAtlas();
    const q = query().trim().toLowerCase();
    if (!atlas || !q) return [];
    return atlas.allFiles
      .filter((f) => f.toLowerCase().includes(q))
      .slice(0, 40);
  });

  let debounceTimer: number | undefined;

  createEffect(() => {
    const q = query().trim();
    const id = wb.activeAtlasId();
    if (debounceTimer) window.clearTimeout(debounceTimer);
    if (!id || q.length < 2) {
      setSourceResults([]);
      setSearching(false);
      return;
    }
    setSearching(true);
    debounceTimer = window.setTimeout(() => {
      api
        .lookupSource("atlas", id, q, 60)
        .then((res) => setSourceResults(res))
        .catch(() => setSourceResults([]))
        .finally(() => setSearching(false));
    }, 180);
  });

  const openSourceMatch = (m: SourceMatch) => {
    const id = wb.activeAtlasId();
    if (!id || !m.spec) return;
    const colonIdx = m.spec.lastIndexOf(":");
    const relPath = colonIdx > 0 ? m.spec.slice(0, colonIdx) : m.spec;
    const lineNum = colonIdx > 0 ? Number(m.spec.slice(colonIdx + 1)) : undefined;
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId: id, _splat: relPath },
      search: lineNum && !Number.isNaN(lineNum) ? { line: lineNum } : {},
    });
  };

  return (
    <div class="flex h-full flex-col">
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Search</span>
        <Show when={searching()}>
          <Loader2 class="h-3.5 w-3.5 animate-spin text-[var(--vscode-accent)]" />
        </Show>
      </div>

      <div class="shrink-0 border-b border-[var(--vscode-border)] p-2">
        <div class="relative">
          <Search class="pointer-events-none absolute top-2 left-2 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
          <input
            type="text"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            placeholder="Specs, symbols, Rust files..."
            autofocus
            class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1.5 pr-6 pl-7 font-mono text-[12px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)]"
          />
          <Show when={query().length > 0}>
            <button
              type="button"
              onClick={() => setQuery("")}
              class="absolute top-2 right-1.5 text-[var(--vscode-fg-muted)] hover:text-white"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </Show>
        </div>
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto py-1">
        <Show when={query().trim().length > 0}>
          <Show when={fileMatches().length > 0}>
            <div class="px-3 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Spec Files ({fileMatches().length})
            </div>
            <For each={fileMatches()}>
              {(relPath) => {
                const pillar = inferPillarFromPath(relPath);
                const meta = PILLAR_META[pillar];
                return (
                  <Link
                    to="/atlases/$atlasId/spec/$"
                    params={{ atlasId: wb.activeAtlasId()!, _splat: relPath }}
                    class="flex items-center gap-2 px-3 py-1 font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)]"
                  >
                    <span
                      class="h-1.5 w-1.5 shrink-0 rounded-full"
                      style={{ background: meta.color }}
                    />
                    <span class="truncate">{relPath}</span>
                  </Link>
                );
              }}
            </For>
          </Show>

          <Show when={sourceResults().length > 0}>
            <div class="mt-2 px-3 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Source Map ({sourceResults().length})
            </div>
            <For each={sourceResults()}>
              {(m) => (
                <div class="group border-b border-[var(--vscode-border)]/50 px-3 py-1.5 hover:bg-[var(--vscode-hover)]">
                  <button
                    type="button"
                    onClick={() => openSourceMatch(m)}
                    class="block w-full text-left"
                  >
                    <div class="truncate font-mono text-[11.5px] text-[#4ec9b0] group-hover:text-white">
                      {m.node_id}
                    </div>
                    <div class="mt-0.5 flex items-center justify-between gap-2 font-mono text-[10.5px] text-[var(--vscode-fg-muted)]">
                      <span class="truncate">
                        {m.file}:{m.start_line}-{m.end_line}
                      </span>
                      <Show when={m.github_permalink}>
                        {(url) => (
                          <a
                            href={url()}
                            target="_blank"
                            rel="noreferrer"
                            onClick={(e) => e.stopPropagation()}
                            class="shrink-0 text-[var(--vscode-fg-muted)] hover:text-white"
                          >
                            <ExternalLink class="h-3 w-3" />
                          </a>
                        )}
                      </Show>
                    </div>
                  </button>
                </div>
              )}
            </For>
          </Show>

          <Show
            when={
              !searching() &&
              fileMatches().length === 0 &&
              sourceResults().length === 0
            }
          >
            <div class="px-3 py-6 text-center text-[12px] text-[var(--vscode-fg-muted)]">
              No matches
            </div>
          </Show>
        </Show>
      </div>
    </div>
  );
}

function ReviewsSidebarView() {
  const wb = useWorkbench();

  return (
    <div class="flex h-full flex-col">
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Reviews</span>
        <Link
          to="/compile"
          class="rounded bg-[var(--vscode-accent)] px-1.5 py-0.5 text-[10px] font-medium normal-case tracking-normal text-white hover:bg-[var(--vscode-accent-hover)]"
        >
          + New
        </Link>
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto p-2">
        <Show
          when={wb.history().reviews.length > 0}
          fallback={
            <div class="px-1 py-2 text-[12px] text-[var(--vscode-fg-muted)]">
              No reviews.
            </div>
          }
        >
          <div class="space-y-1">
            <For each={wb.history().reviews}>
              {(r) => (
                <Link
                  to="/reviews/$reviewId"
                  params={{ reviewId: r.id }}
                  onClick={() => wb.setActiveView("explorer")}
                  class="block rounded border border-transparent px-2.5 py-2 transition hover:border-[var(--vscode-border-strong)] hover:bg-[var(--vscode-hover)]"
                >
                  <div class="flex items-center gap-1.5 truncate text-[12px] font-medium text-[var(--vscode-fg-bright)]">
                    <GitPullRequest class="h-3.5 w-3.5 shrink-0 text-[#c586c0]" />
                    <span class="truncate">{r.title || r.id}</span>
                  </div>
                  <div class="mt-1 flex items-center justify-between gap-2 font-mono text-[11px] text-[var(--vscode-fg-muted)]">
                    <span class="truncate">
                      {r.owner}/{r.repo}
                      {r.pr_number ? `#${r.pr_number}` : ""}
                    </span>
                    <span class="flex shrink-0 items-center gap-1">
                      <Show when={r.summary.high_alerts > 0}>
                        <span class="rounded bg-[#f14c4c]/20 px-1 text-[#f14c4c]">
                          {r.summary.high_alerts}H
                        </span>
                      </Show>
                      <Show when={r.summary.warn_alerts > 0}>
                        <span class="rounded bg-[#cca700]/20 px-1 text-[#cca700]">
                          {r.summary.warn_alerts}W
                        </span>
                      </Show>
                    </span>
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

function CratesSidebarView() {
  const wb = useWorkbench();
  const [q, setQ] = createSignal("");

  const groupedCrates = createMemo(() => {
    const atlas = wb.activeAtlas();
    const crates = atlas?.index.crates;
    if (!crates) return [];
    const term = q().trim().toLowerCase();
    const byLayer = new Map<string, string[]>();
    for (const [name, c] of Object.entries(crates)) {
      if (term && !name.toLowerCase().includes(term) && !c.layer.toLowerCase().includes(term)) {
        continue;
      }
      const list = byLayer.get(c.layer) ?? [];
      list.push(name);
      byLayer.set(c.layer, list);
    }
    const order = ["ingress", "app", "domain", "lib", "adapter"];
    return Array.from(byLayer.entries())
      .sort(([a], [b]) => {
        const ia = order.indexOf(a);
        const ib = order.indexOf(b);
        return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
      })
      .map(([layer, names]) => ({ layer, names: names.sort() }));
  });

  return (
    <div class="flex h-full flex-col">
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Crates</span>
        <Show when={wb.activeAtlasId()}>
          {(id) => (
            <Link
              to="/atlases/$atlasId/crates"
              params={{ atlasId: id() }}
              class="text-[11px] font-normal normal-case text-[var(--vscode-accent)] hover:underline"
            >
              Open
            </Link>
          )}
        </Show>
      </div>

      <div class="shrink-0 border-b border-[var(--vscode-border)] p-2">
        <input
          type="text"
          value={q()}
          onInput={(e) => setQ(e.currentTarget.value)}
          placeholder="Filter crates..."
          class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] px-2.5 py-1 font-mono text-[11.5px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)]"
        />
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto py-1">
        <For each={groupedCrates()}>
          {(g) => (
            <div class="mb-2">
              <div class="flex items-center justify-between px-3 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                <span>{g.layer}</span>
                <span class="font-mono">{g.names.length}</span>
              </div>
              <For each={g.names}>
                {(name) => (
                  <Show when={wb.activeAtlasId()}>
                    {(id) => (
                      <Link
                        to="/atlases/$atlasId/crates"
                        params={{ atlasId: id() }}
                        search={{ crate: name }}
                        class="flex items-center gap-2 px-3 py-[3px] font-mono text-[11.5px] text-[var(--vscode-fg)] transition hover:bg-[var(--vscode-hover)] hover:text-white"
                      >
                        <Network class="h-3 w-3 shrink-0 text-[#d7ba7d]" />
                        <span class="truncate">{name}</span>
                      </Link>
                    )}
                  </Show>
                )}
              </For>
            </div>
          )}
        </For>
      </div>
    </div>
  );
}

function CompileSidebarView() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  return (
    <div class="flex h-full flex-col">
      <div class="flex h-[35px] shrink-0 items-center justify-between border-b border-[var(--vscode-border)] px-3 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--vscode-fg-muted)]">
        <span>Compile</span>
        <Link
          to="/compile"
          class="text-[11px] font-normal normal-case text-[var(--vscode-accent)] hover:underline"
        >
          Jobs
        </Link>
      </div>
      <div class="min-h-0 flex-1 overflow-y-auto p-3">
        <CompileForm
          compact
          onCompiled={(kind, id) => {
            void wb.refreshHistory();
            wb.setActiveView("explorer");
            if (kind === "atlas") {
              wb.setWorkspaceMode("atlas");
              wb.setActiveAtlasId(id);
              void navigate({ to: "/atlases/$atlasId", params: { atlasId: id } });
            } else {
              wb.setWorkspaceMode("review");
              wb.setActiveReviewId(id);
              void navigate({ to: "/reviews/$reviewId", params: { reviewId: id } });
            }
          }}
        />
      </div>
    </div>
  );
}

export function Sidebar() {
  const wb = useWorkbench();

  return (
    <aside
      style={{ width: `${wb.sidebarWidth()}px` }}
      class="flex h-full shrink-0 flex-col border-r border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]"
    >
      <Switch>
        <Match when={wb.activeView() === "explorer"}>
          <ExplorerView />
        </Match>
        <Match when={wb.activeView() === "search"}>
          <SearchView />
        </Match>
        <Match when={wb.activeView() === "reviews"}>
          <ReviewsSidebarView />
        </Match>
        <Match when={wb.activeView() === "crates"}>
          <CratesSidebarView />
        </Match>
        <Match when={wb.activeView() === "compile"}>
          <CompileSidebarView />
        </Match>
      </Switch>
    </aside>
  );
}
