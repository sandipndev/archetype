import { For, Show, createMemo } from "solid-js";
import { ExternalLink, FileCode2 } from "lucide-solid";
import { type CodeSpan, tokenizeRust, tokenizeSql } from "./formatCode";
import { computeLineDiff } from "./lcsDiff";
import {
  buildGithubFileUrl,
  buildGithubUrl,
  buildVscodeUrl,
  formatLocShort,
} from "./sourceLinks";
import type { EntityMethodModel, EventTransition, SourceLoc, UiPayload } from "./types";

export function spanColor(tone: CodeSpan["tone"]): string | undefined {
  switch (tone) {
    case "kw":
      return "var(--tok-kw)";
    case "type":
      return "var(--tok-decl)";
    case "str":
      return "var(--tok-str)";
    case "num":
      return "var(--tok-num)";
    case "macro":
      return "var(--tok-macro)";
    case "param":
      return "var(--c-event)";
    case "op":
      return "var(--tok-op)";
    default:
      return undefined;
  }
}

export function HighlightedSpans(props: { spans: CodeSpan[] }) {
  return (
    <For each={props.spans}>
      {(s) => {
        const color = spanColor(s.tone);
        return color ? <span style={{ color }}>{s.text}</span> : <>{s.text}</>;
      }}
    </For>
  );
}

/**
 * Direct GitHub source map link. Uses native non-delegated click stopPropagation
 * so clicking inside expandable headers or table rows always opens GitHub cleanly.
 */
export function GithubSourceLink(props: {
  payload: UiPayload;
  loc: SourceLoc | null | undefined;
  isBase?: boolean;
  compact?: boolean;
}) {
  const ghHref = () => buildGithubUrl(props.payload, props.loc, props.isBase);
  const vsHref = () => (!props.isBase ? buildVscodeUrl(props.payload, props.loc) : null);
  const label = () => {
    if (!props.loc) return "";
    const core = props.compact ? `L${props.loc.start_line}` : formatLocShort(props.loc);
    return props.isBase ? `base ${core}` : core;
  };

  return (
    <Show when={props.loc}>
      <span class="inline-flex items-center gap-1 shrink-0">
        <Show
          when={ghHref()}
          fallback={
            <Show
              when={vsHref()}
              fallback={
                <span
                  class="src-link"
                  style={{ cursor: "default" }}
                  title={`${props.loc!.file}:${props.loc!.start_line}-${props.loc!.end_line}`}
                >
                  {label()}
                </span>
              }
            >
              <a
                href={vsHref()!}
                class="src-link"
                title={`VS Code: ${props.loc!.file}:${props.loc!.start_line}`}
                on:click={(e) => e.stopPropagation()}
              >
                <FileCode2 size={11} />
                <span>{label()}</span>
              </a>
            </Show>
          }
        >
          <a
            href={ghHref()!}
            target="_blank"
            rel="noopener noreferrer"
            class="src-link"
            title={`Open on GitHub: ${props.loc!.file}:${props.loc!.start_line}-${props.loc!.end_line}`}
            on:click={(e) => e.stopPropagation()}
          >
            <span>{label()}</span>
            <ExternalLink size={10} />
          </a>
        </Show>
        <Show when={ghHref() && vsHref() && !props.compact}>
          <a
            href={vsHref()!}
            class="src-link"
            title={`Open in VS Code (${props.loc!.file}:${props.loc!.start_line})`}
            on:click={(e) => e.stopPropagation()}
          >
            <FileCode2 size={11} />
          </a>
        </Show>
      </span>
    </Show>
  );
}

/** Link a raw file path (e.g. migration file or parser warning file) to GitHub. */
export function GithubFileLink(props: {
  payload: UiPayload;
  file: string | null | undefined;
  isBase?: boolean;
}) {
  const href = () => buildGithubFileUrl(props.payload, props.file, props.isBase);
  return (
    <Show when={props.file} fallback={<span class="text-[var(--subtle)]">—</span>}>
      <Show when={href()} fallback={<span class="mono text-[var(--muted-foreground)]">{props.file}</span>}>
        <a
          href={href()!}
          target="_blank"
          rel="noopener noreferrer"
          class="src-link"
          title={`Open ${props.file} on GitHub`}
          on:click={(e) => e.stopPropagation()}
        >
          <span>{props.file}</span>
          <ExternalLink size={10} />
        </a>
      </Show>
    </Show>
  );
}

/** Render raw `.archetype` line with clickable GitHub links for `@ file:start-end`. */
export function ArchetypeRawLine(props: { payload: UiPayload; line: string }) {
  const parts = createMemo(() => {
    const m = props.line.match(/^(.*?\s@\s)([^\s:]+):(\d+)(?:-(\d+))?(.*)$/);
    if (!m) return null;
    const file = m[2];
    const start = Number(m[3]);
    const end = m[4] ? Number(m[4]) : start;
    const isRemoved = props.line.trimStart().startsWith("- ");
    const href = buildGithubFileUrl(props.payload, file, isRemoved, start, end);
    return { prefix: m[1], locText: `${file}:${m[3]}${m[4] ? `-${m[4]}` : ""}`, suffix: m[5], href };
  });

  return (
    <Show when={parts()} fallback={<>{props.line || " "}</>}>
      {(p) => (
        <>
          {p().prefix}
          <Show when={p().href} fallback={p().locText}>
            <a
              href={p().href!}
              target="_blank"
              rel="noopener noreferrer"
              class="underline decoration-dotted hover:decoration-solid"
              style={{ color: "var(--accent)" }}
            >
              {p().locText}
            </a>
          </Show>
          {p().suffix}
        </>
      )}
    </Show>
  );
}

/** Line-numbered original Rust source code block (for Atlas collapsible `Source`). */
export function SourceCodeViewer(props: {
  code: string;
  startLine?: number;
  lang?: "rust" | "sql";
}) {
  const lines = createMemo(() => props.code.split(/\r?\n/));
  const start = () => props.startLine ?? 1;

  return (
    <div class="rounded border overflow-x-auto bg-[var(--code-bg)] mono text-[11.5px] leading-[1.58]">
      <For each={lines()}>
        {(line, i) => {
          const spans =
            props.lang === "sql" ? tokenizeSql(line) : tokenizeRust(line);
          return (
            <div class="flex min-w-fit hover:bg-[var(--hover-bg)]/40">
              <span class="select-none w-11 text-right pr-2.5 pl-1.5 text-[10.5px] text-[var(--subtle)] border-r shrink-0">
                {start() + i()}
              </span>
              <span class="px-2.5 whitespace-pre">
                <HighlightedSpans spans={spans} />
              </span>
            </div>
          );
        }}
      </For>
    </div>
  );
}

/** Line-numbered Rust source code diff (for Diff collapsible `Source diff`). */
export function SourceDiffViewer(props: {
  before: string;
  after: string;
  baseStartLine?: number;
  headStartLine?: number;
  lang?: "rust" | "sql";
}) {
  const ops = createMemo(() => computeLineDiff(props.before, props.after));
  const bStart = () => (props.baseStartLine ?? 1) - 1;
  const hStart = () => (props.headStartLine ?? 1) - 1;

  return (
    <div class="rounded border overflow-x-auto bg-[var(--code-bg)] mono text-[11.5px] leading-[1.58]">
      <For each={ops()}>
        {(op) => {
          const spans =
            props.lang === "sql" ? tokenizeSql(op.text) : tokenizeRust(op.text);
          const bg =
            op.kind === "add"
              ? "var(--add-bg)"
              : op.kind === "del"
                ? "var(--del-bg)"
                : undefined;
          const gutterBg =
            op.kind === "add"
              ? "var(--add-gutter)"
              : op.kind === "del"
                ? "var(--del-gutter)"
                : undefined;
          const sign = op.kind === "add" ? "+" : op.kind === "del" ? "−" : " ";
          const signColor =
            op.kind === "add"
              ? "var(--add-fg)"
              : op.kind === "del"
                ? "var(--del-fg)"
                : "var(--subtle)";
          return (
            <div class="flex min-w-fit" style={{ background: bg }}>
              <span
                class="select-none w-10 text-right pr-1.5 text-[10.5px] text-[var(--subtle)] border-r shrink-0"
                style={{ background: gutterBg }}
              >
                {op.leftLine !== undefined ? bStart() + op.leftLine : ""}
              </span>
              <span
                class="select-none w-10 text-right pr-1.5 text-[10.5px] text-[var(--subtle)] border-r shrink-0"
                style={{ background: gutterBg }}
              >
                {op.rightLine !== undefined ? hStart() + op.rightLine : ""}
              </span>
              <span
                class="select-none w-5 text-center font-bold shrink-0"
                style={{ color: signColor }}
              >
                {sign}
              </span>
              <span class="px-2 whitespace-pre">
                <HighlightedSpans spans={spans} />
              </span>
            </div>
          );
        }}
      </For>
    </div>
  );
}

/**
 * Summarize the state transition(s) performed by a command for primary display.
 * Groups matching `event_order` edges by target (`from1 | from2 -> to`),
 * falling back to `-> EmittedVariant` when no transition order exists.
 */
export function summarizeCommandTransitions(
  order: EventTransition[],
  method: EntityMethodModel,
): string[] {
  const byTo = new Map<string, string[]>();
  for (const tr of order) {
    const vias = tr.via.split(",").map((s) => s.trim());
    if (!vias.includes(method.name)) continue;
    const arr = byTo.get(tr.to) ?? [];
    if (!arr.includes(tr.from)) arr.push(tr.from);
    byTo.set(tr.to, arr);
  }
  if (byTo.size > 0) {
    const out: string[] = [];
    for (const [to, froms] of byTo) {
      const fromStr =
        froms.length <= 2 ? froms.join(" | ") : `${froms[0]} (+${froms.length - 1})`;
      out.push(`${fromStr} → ${to}`);
    }
    return out;
  }
  if (method.emitted_events.length > 0) {
    const uniq = Array.from(new Set(method.emitted_events.map((e) => e.variant)));
    return [`→ ${uniq.length > 1 ? `[${uniq.join(", ")}]` : uniq[0]}`];
  }
  return [];
}

/** Compact calm summary of a command's internal rules (e.g. `1 idem · 1 reject · 1 fault`). */
export function summarizeMethodRules(m: EntityMethodModel): string[] {
  const parts: string[] = [];
  if (m.idempotent_if.length > 0) parts.push(`${m.idempotent_if.length} idem`);
  const rejects = m.guards.filter((g) => !g.is_fault).length;
  const faults = m.guards.filter((g) => g.is_fault).length;
  if (rejects > 0) parts.push(`${rejects} reject`);
  if (faults > 0) parts.push(`${faults} fault`);
  if (m.emitted_events.length > 0) parts.push(`${m.emitted_events.length} emit`);
  if (m.mutated_fields.length > 0) parts.push(`${m.mutated_fields.length} mut`);
  return parts;
}
