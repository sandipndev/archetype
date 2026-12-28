import { createMemo, For, Show } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import { ArrowUpRight, Shield } from "@/components/icons";
import { diffTokens, type ParseMode } from "@/lib/entity-diff-parser";
import {
  parseEffectSpec,
  type EffectArrowTag,
  type ParsedEffectRunStep,
  type ParsedEffectStage,
  type ParsedEffectTarget,
} from "@/lib/effect-diff-parser";
import { tokenizeRustLine } from "@/lib/rust-format";
import { FlowJumpButton } from "./FlowJumpButton";
import { navigateToSymbol, SymbolText } from "./SymbolText";
import { useWorkbench, type ResolvedSymbolTarget, type SymbolOrigin } from "@/lib/workbench";

interface EffectVisualDiffProps {
  relPath: string;
  content: string;
  mode: ParseMode;
  /** Full base+diff content so the Pipeline stays complete even when `In context` is off. */
  fullContent?: string;
}

const TARGET_TAG_STYLE: Record<
  EffectArrowTag,
  { bg: string; color: string; border: string; label: string }
> = {
  service: {
    bg: "rgba(86, 156, 214, 0.14)",
    color: "#79c0ff",
    border: "rgba(86, 156, 214, 0.35)",
    label: "service",
  },
  repo: {
    bg: "rgba(78, 201, 176, 0.14)",
    color: "#4ec9b0",
    border: "rgba(78, 201, 176, 0.35)",
    label: "repo",
  },
  create: {
    bg: "rgba(78, 201, 176, 0.16)",
    color: "#5eead4",
    border: "rgba(78, 201, 176, 0.40)",
    label: "create",
  },
  cmd: {
    bg: "rgba(78, 201, 176, 0.14)",
    color: "#4ec9b0",
    border: "rgba(78, 201, 176, 0.35)",
    label: "cmd",
  },
  query: {
    bg: "rgba(78, 201, 176, 0.10)",
    color: "#7ee7d2",
    border: "rgba(78, 201, 176, 0.25)",
    label: "query",
  },
  guard: {
    bg: "rgba(204, 167, 0, 0.14)",
    color: "#e2c08d",
    border: "rgba(204, 167, 0, 0.35)",
    label: "guard",
  },
  ledger: {
    bg: "rgba(137, 180, 120, 0.15)",
    color: "#b5cea8",
    border: "rgba(137, 180, 120, 0.35)",
    label: "ledger",
  },
  spawn: {
    bg: "rgba(220, 220, 170, 0.14)",
    color: "#dcdcaa",
    border: "rgba(220, 220, 170, 0.35)",
    label: "spawn",
  },
  effect: {
    bg: "rgba(197, 134, 192, 0.15)",
    color: "#d8a0d5",
    border: "rgba(197, 134, 192, 0.38)",
    label: "effect",
  },
  io: {
    bg: "rgba(206, 145, 120, 0.15)",
    color: "#f0b99f",
    border: "rgba(206, 145, 120, 0.38)",
    label: "io",
  },
  other: {
    bg: "rgba(255, 255, 255, 0.06)",
    color: "#cccccc",
    border: "rgba(255, 255, 255, 0.14)",
    label: "call",
  },
};

function parseScopePills(raw: string): { label: string; full: string }[] {
  return raw
    .split("+")
    .map((s) => s.trim())
    .filter(Boolean)
    .map((part) => {
      const m = part.match(/^(?:Try)?Into<\s*([^,>]+)/);
      const inner = (m ? m[1] : part).trim();
      const short = inner.includes("::") ? inner.slice(inner.lastIndexOf("::") + 2) : inner;
      return { label: short || part, full: part };
    });
}

function RustLine(props: {
  line: string;
  relPath: string;
  origin: SymbolOrigin;
  dimColor?: string;
}) {
  const tokens = createMemo(() => tokenizeRustLine(props.line));
  return (
    <>
      <For each={tokens()}>
        {(tok) => {
          if (tok.kind === "ident") {
            return (
              <SymbolText
                text={tok.text}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[#4ec9b0]"
              />
            );
          }
          const color =
            tok.kind === "keyword"
              ? "#c586c0"
              : tok.kind === "self"
                ? "#569cd6"
                : tok.kind === "macro"
                  ? "#dcdcaa"
                  : tok.kind === "string"
                    ? "#ce9178"
                    : tok.kind === "number"
                      ? "#b5cea8"
                      : props.dimColor;
          return <span style={color ? { color } : undefined}>{tok.text}</span>;
        }}
      </For>
    </>
  );
}

function InlineDiffText(props: {
  oldText: string;
  newText: string;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const chunks = createMemo(() => diffTokens(props.oldText, props.newText));
  return (
    <span class="break-words font-mono text-[11.5px]">
      <For each={chunks()}>
        {(ch) => (
          <Show
            when={ch.op !== " "}
            fallback={
              <SymbolText
                text={ch.text}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[var(--vscode-fg)]"
              />
            }
          >
            <SymbolText
              text={ch.text}
              relPath={props.relPath}
              origin={props.origin}
              class={
                ch.op === "+"
                  ? "rounded-[2px] bg-[#2ea043]/25 px-0.5 text-[#7ee787]"
                  : "rounded-[2px] bg-[#f85149]/20 px-0.5 text-[#ffa198] line-through"
              }
            />
          </Show>
        )}
      </For>
    </span>
  );
}

function EffectTargetRow(props: {
  target: ParsedEffectTarget;
  relPath: string;
  origin: SymbolOrigin;
  crateName?: string;
}) {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const resolvedTarget = createMemo<ResolvedSymbolTarget | null>(() => {
    const t = props.target;
    const candidates: string[] = [];

    if (t.targetCrate) {
      candidates.push(`${t.targetCrate}::${t.targetType}`);
    }
    candidates.push(t.targetType);
    if (t.tag === "repo" && t.targetType.endsWith("Repo")) {
      const ent = t.targetType.slice(0, -4);
      if (t.targetCrate) candidates.push(`${t.targetCrate}::${ent}`);
      candidates.push(ent);
    }

    for (const q of candidates) {
      const res = wb.resolveSymbolTarget(q, props.relPath, props.origin);
      if (res) {
        // Attach method hash so jumping to a Service or Entity scrolls straight to that op/command!
        let hash = res.hash;
        if (t.tag === "service" && t.targetMethod) {
          hash = t.targetMethod;
        } else if (t.tag === "cmd" && t.targetMethod) {
          hash = `cmd:${t.targetMethod}`;
        } else if (t.tag === "create") {
          hash = "cmd:create";
        }
        return { ...res, hash };
      }
    }

    // Fallback: direct file match for effects / jobs / accounting in loaded repo/base index
    const atlas =
      props.origin === "review-visual"
        ? wb.activeReviewBaseAtlas() ?? wb.activeAtlas()
        : wb.activeAtlas();
    const rev = wb.activeReview();
    const useBase = props.origin === "review-visual" && !!rev?.meta.has_base;
    if (atlas) {
      const targetCrate = t.targetCrate ?? props.crateName;
      const tryPaths: string[] = [];
      if (t.tag === "effect" && targetCrate) {
        tryPaths.push(`effects/${targetCrate}/${t.targetType}.spec`);
      }
      if (t.tag === "service" && targetCrate) {
        tryPaths.push(`services/${targetCrate}/${t.targetType}.spec`);
      }
      if (t.tag === "ledger" && targetCrate) {
        tryPaths.push(`accounting/${targetCrate}.spec`);
      }
      if (t.tag === "spawn") {
        const jobMatch = (atlas.index.files.jobs ?? []).find((f) =>
          f.endsWith(`/${t.targetType}.spec`),
        );
        if (jobMatch) tryPaths.push(jobMatch);
      }

      for (const rel of tryPaths) {
        if (atlas.allFilesSet.has(rel)) {
          const isVisual =
            rel.startsWith("entities/") ||
            rel.startsWith("services/") ||
            rel.startsWith("effects/");
          const hash =
            t.tag === "service" && t.targetMethod
              ? t.targetMethod
              : undefined;
          return useBase && rev
            ? {
                mode: "review-base",
                reviewId: rev.meta.id,
                relPath: rel,
                line: 1,
                view: isVisual ? "visual" : "spec",
                hash,
                tooltip: `Open ${rel}`,
              }
            : {
                mode: "atlas-spec",
                atlasId: atlas.meta.id,
                relPath: rel,
                line: 1,
                view: isVisual ? "visual" : "spec",
                hash,
                tooltip: `Open ${rel}`,
              };
        }
      }
    }

    return null;
  });

  const st = () => TARGET_TAG_STYLE[props.target.tag];

  const handleOpen = (e: MouseEvent) => {
    const res = resolvedTarget();
    if (!res) return;
    e.preventDefault();
    e.stopPropagation();
    navigateToSymbol(navigate, res);
  };

  return (
    <div
      onClick={handleOpen}
      class={`group flex items-center justify-between gap-3 rounded-[4px] border px-2.5 py-1.5 font-mono text-[11.5px] transition ${
        props.target.status === "added"
          ? "border-[#3fb950]/45 bg-[#2ea043]/12"
          : props.target.status === "removed"
            ? "border-[#f85149]/45 bg-[#f85149]/12 line-through opacity-85"
            : resolvedTarget()
              ? "cursor-pointer border-[var(--vscode-border)] bg-[#191b20] hover:border-[#3794ff]/65 hover:bg-[#1f2430]"
              : "border-[var(--vscode-border)]/70 bg-[#181818]"
      }`}
      title={
        resolvedTarget()
          ? `Click or ⌘+Click to open ${resolvedTarget()!.relPath}${
              props.target.targetMethod ? ` → ${props.target.targetMethod}` : ""
            }`
          : props.target.rawTarget
      }
    >
      <div class="flex min-w-0 flex-wrap items-baseline gap-2">
        <Show when={props.target.status !== "unchanged"}>
          <span
            class={`font-semibold ${
              props.target.status === "added" ? "text-[#3fb950]" : "text-[#f85149]"
            }`}
          >
            {props.target.status === "added" ? "+" : "-"}
          </span>
        </Show>

        <span
          class="shrink-0 rounded-[3px] px-1.5 py-[0.5px] text-[9.5px] font-medium uppercase"
          style={{ background: st().bg, color: st().color }}
        >
          {st().label}
        </span>

        <span class="flex min-w-0 flex-wrap items-baseline gap-0.5">
          <Show when={props.target.targetCrate}>
            {(c) => (
              <span class="text-[11px] text-[var(--vscode-fg-subtle)]">{c()}::</span>
            )}
          </Show>
          <span
            class={`font-semibold ${
              resolvedTarget() ? "group-hover:text-white group-hover:underline" : ""
            }`}
            style={{ color: st().color }}
          >
            {props.target.targetType}
          </span>
          <Show when={props.target.targetMethod}>
            {(m) => (
              <>
                <span class="text-[var(--vscode-fg-subtle)]">::</span>
                <span class="text-[#dcdcaa]">{m()}</span>
              </>
            )}
          </Show>
        </span>
      </div>

      <Show when={resolvedTarget()}>
        <ArrowUpRight class="h-3.5 w-3.5 shrink-0 text-[var(--vscode-fg-subtle)] opacity-60 transition group-hover:text-[#79c0ff] group-hover:opacity-100" />
      </Show>
    </div>
  );
}

function StageCard(props: {
  stage: ParsedEffectStage;
  totalStages: number;
  relPath: string;
  origin: SymbolOrigin;
  crateName?: string;
}) {
  const isIo = () => props.stage.kind === "io";

  return (
    <div
      class={`border-l-2 py-1.5 pl-3.5 ${
        props.stage.status === "added"
          ? "border-[#3fb950]"
          : props.stage.status === "removed"
            ? "border-[#f85149] opacity-85"
            : isIo()
              ? "border-[#ce9178]/70"
              : "border-[#4ec9b0]/70"
      }`}
    >
      {/* Stage Header */}
      <div class="flex flex-wrap items-center gap-2 font-mono text-[11px]">
        <Show when={props.totalStages > 1}>
          <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">
            {props.stage.index}.
          </span>
        </Show>
        <span
          class="rounded px-1.5 py-[0.5px] text-[10px] font-semibold uppercase"
          style={
            isIo()
              ? { background: "rgba(206, 145, 120, 0.16)", color: "#f0b99f" }
              : { background: "rgba(78, 201, 176, 0.14)", color: "#5eead4" }
          }
        >
          {isIo() ? "IO Permit" : "DB Transaction"}
        </span>

        <Show when={props.stage.authz}>
          {(az) => (
            <div
              class="flex flex-wrap items-center gap-1.5 rounded bg-[#c586c0]/[0.08] px-2 py-[1px] text-[10.5px]"
              title={`Authorization: ${az().raw}`}
            >
              <Shield class="h-3 w-3 shrink-0 text-[#d8a0d5]" />
              <span class="text-[#d8a0d5]">{az().kind}</span>
              <Show when={az().object}>
                {(obj) => (
                  <span class="text-[var(--vscode-fg-muted)]">
                    <SymbolText
                      text={obj()}
                      relPath={props.relPath}
                      origin={props.origin}
                    />
                  </span>
                )}
              </Show>
              <Show when={az().action}>
                {(act) => (
                  <>
                    <span class="text-[var(--vscode-fg-subtle)]">·</span>
                    <span class="text-[#e2c08d]">{act()}</span>
                  </>
                )}
              </Show>
            </div>
          )}
        </Show>
      </div>

      {/* Stage Targets */}
      <Show when={props.stage.targets.length > 0}>
        <div class="mt-2 space-y-1.5">
          <For each={props.stage.targets}>
            {(target) => (
              <EffectTargetRow
                target={target}
                relPath={props.relPath}
                origin={props.origin}
                crateName={props.crateName}
              />
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

function RunStepRow(props: {
  step: ParsedEffectRunStep;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const isGuard = () => props.step.kind === "reject" || props.step.kind === "fault";
  const isPlumbing = () =>
    props.step.op === " " &&
    props.step.kind === "compute" &&
    (/\bbegin_(?:nested_)?transactional\b/.test(props.step.text) ||
      /\bbegin_io\b/.test(props.step.text) ||
      /\binto_transactional\b/.test(props.step.text) ||
      /\btry_scope/.test(props.step.text));

  const displayLine = () => {
    if (props.step.kind === "compute") return `let ${props.step.text}`;
    if (props.step.kind === "return") {
      return props.step.text === "()" ? "return" : `return ${props.step.text}`;
    }
    return props.step.text;
  };

  return (
    <div
      class={`relative flex items-baseline gap-2 rounded-[2px] py-[2px] pr-2 font-mono text-[11.5px] leading-[1.55] ${
        props.step.op === "+"
          ? "bg-[#2ea043]/14"
          : props.step.op === "-"
            ? "bg-[#f85149]/14 line-through opacity-85"
            : "hover:bg-white/[0.025]"
      }`}
      style={{ "padding-left": `${10 + props.step.indent * 16}px` }}
    >
      <Show when={props.step.indent > 0}>
        <For each={Array.from({ length: props.step.indent }, (_, idx) => idx)}>
          {(lvl) => (
            <span
              class="pointer-events-none absolute top-0 bottom-0 w-px bg-white/[0.06]"
              style={{ left: `${14 + lvl * 16}px` }}
            />
          )}
        </For>
      </Show>

      <Show when={props.step.op !== " "}>
        <span
          class={`w-2.5 shrink-0 font-semibold ${
            props.step.op === "+" ? "text-[#3fb950]" : "text-[#f85149]"
          }`}
        >
          {props.step.op}
        </span>
      </Show>

      <Show when={isGuard()}>
        <span
          class={`shrink-0 rounded-[2px] px-1 py-[0.5px] text-[9.5px] font-medium uppercase ${
            props.step.kind === "fault"
              ? "bg-[#f85149]/20 text-[#ffa198]"
              : "bg-[#cca700]/18 text-[#e2c08d]"
          }`}
        >
          {props.step.kind}
        </span>
      </Show>

      <span class={`min-w-0 break-words ${isPlumbing() ? "opacity-65" : ""}`}>
        <RustLine
          line={displayLine()}
          relPath={props.relPath}
          origin={props.origin}
          dimColor={
            props.step.op === "+"
              ? "#c9f5d2"
              : props.step.op === "-"
                ? "#ffb8b1"
                : "#d4d4d4"
          }
        />
      </span>
    </div>
  );
}

export function EffectVisualDiff(props: EffectVisualDiffProps) {
  const parsed = createMemo(() =>
    parseEffectSpec(props.relPath, props.content, props.mode),
  );
  const fullParsed = createMemo(() =>
    props.fullContent && props.fullContent !== props.content
      ? parseEffectSpec(props.relPath, props.fullContent, props.mode)
      : parsed(),
  );

  const symbolOrigin = (): SymbolOrigin =>
    props.mode === "diff" ? "review-visual" : "atlas-visual";

  const scopePills = createMemo(() => {
    const sc = parsed().scope ?? fullParsed().scope;
    return sc ? parseScopePills(sc) : [];
  });

  const pipelineStages = createMemo(() =>
    fullParsed().stages.length > 0 ? fullParsed().stages : parsed().stages,
  );

  const kindColor = () => {
    const k = fullParsed().kind;
    if (k === "sub_effect") return { bg: "rgba(197, 134, 192, 0.16)", color: "#d8a0d5" };
    if (k === "effect") return { bg: "rgba(206, 145, 120, 0.16)", color: "#f0b99f" };
    return { bg: "rgba(86, 156, 214, 0.15)", color: "#79c0ff" };
  };

  return (
    <div class="mx-auto max-w-[940px] space-y-6 px-6 py-5">
      {/* Effect Header */}
      <div class="space-y-2 border-b border-[var(--vscode-border)] pb-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-baseline gap-2 font-mono">
            <h2 class="text-[15px] font-semibold text-[var(--vscode-fg-bright)]">
              <SymbolText
                text={fullParsed().name}
                relPath={props.relPath}
                origin={symbolOrigin()}
              />
            </h2>
            <span
              class="rounded px-1.5 py-[1px] text-[10px] font-semibold uppercase"
              style={kindColor()}
            >
              {fullParsed().kind.replace("_", " ")}
            </span>
            <For each={fullParsed().tags}>
              {(tag) => (
                <span
                  class={`rounded px-1.5 py-[1px] text-[10px] ${
                    tag === "with_io"
                      ? "bg-[#ce9178]/15 text-[#f0b99f]"
                      : "bg-white/[0.06] text-[var(--vscode-fg-muted)]"
                  }`}
                >
                  {tag}
                </span>
              )}
            </For>
            <Show when={fullParsed().crateName}>
              {(c) => (
                <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">{c()}</span>
              )}
            </Show>
          </div>

          <div class="flex items-center gap-2">
            <Show when={fullParsed().actorName}>
              {(actor) => (
                <span class="font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
                  {actor()}
                </span>
              )}
            </Show>
            <FlowJumpButton relPath={props.relPath} />
          </div>
        </div>

        {/* Signature, Rejects & Scope */}
        <div class="space-y-1 font-mono text-[11.5px]">
          <Show when={fullParsed().inputType || fullParsed().outputType}>
            <div class="grid grid-cols-[60px_1fr] items-baseline gap-2">
              <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">sig</span>
              <div class="flex flex-wrap items-baseline gap-1.5">
                <Show
                  when={parsed().oldInputType !== undefined}
                  fallback={
                    <SymbolText
                      text={fullParsed().inputType ?? "()"}
                      relPath={props.relPath}
                      origin={symbolOrigin()}
                      class="text-[var(--vscode-fg)]"
                    />
                  }
                >
                  <InlineDiffText
                    oldText={parsed().oldInputType!}
                    newText={parsed().inputType ?? ""}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                </Show>
                <span class="text-[var(--vscode-fg-subtle)]">→</span>
                <Show
                  when={parsed().oldOutputType !== undefined}
                  fallback={
                    <SymbolText
                      text={fullParsed().outputType ?? "()"}
                      relPath={props.relPath}
                      origin={symbolOrigin()}
                      class="text-[#4ec9b0]"
                    />
                  }
                >
                  <InlineDiffText
                    oldText={parsed().oldOutputType!}
                    newText={parsed().outputType ?? ""}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                </Show>
              </div>
            </div>
          </Show>

          <Show when={parsed().rejects ?? fullParsed().rejects}>
            {(rej) => (
              <div class="grid grid-cols-[60px_1fr] items-baseline gap-2">
                <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">rejects</span>
                <SymbolText
                  text={rej()}
                  relPath={props.relPath}
                  origin={symbolOrigin()}
                  class="text-[#e2c08d]"
                />
              </div>
            )}
          </Show>

          <Show when={scopePills().length > 0}>
            <div class="grid grid-cols-[60px_1fr] items-baseline gap-2">
              <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">scope</span>
              <div class="flex flex-wrap items-center gap-1">
                <For each={scopePills()}>
                  {(sp) => (
                    <span
                      class="rounded bg-white/[0.04] px-1.5 py-[0.5px] text-[10.5px] text-[var(--vscode-fg-muted)]"
                      title={sp.full}
                    >
                      <SymbolText
                        text={sp.label}
                        relPath={props.relPath}
                        origin={symbolOrigin()}
                      />
                    </span>
                  )}
                </For>
              </div>
            </div>
          </Show>
        </div>
      </div>

      {/* 1. Stages (clean left-bordered blocks inside the effect) */}
      <Show when={pipelineStages().length > 0}>
        <section class="space-y-3">
          <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            {pipelineStages().length === 1 ? "Stage" : `Stages (${pipelineStages().length})`}
          </div>
          <div class="space-y-3.5">
            <For each={pipelineStages()}>
              {(stage) => (
                <StageCard
                  stage={stage}
                  totalStages={pipelineStages().length}
                  relPath={props.relPath}
                  origin={symbolOrigin()}
                  crateName={fullParsed().crateName}
                />
              )}
            </For>
          </div>
        </section>
      </Show>

      {/* 2. Run Flow */}
      <Show when={parsed().runSteps.length > 0}>
        <section class="space-y-1.5">
          <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
            Run
          </div>
          <div class="rounded border border-[var(--vscode-border)]/70 bg-[#161616]/90 py-2 pr-2">
            <For each={parsed().runSteps}>
              {(step) => (
                <RunStepRow
                  step={step}
                  relPath={props.relPath}
                  origin={symbolOrigin()}
                />
              )}
            </For>
          </div>
        </section>
      </Show>
    </div>
  );
}
