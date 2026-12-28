import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { useLocation } from "@tanstack/solid-router";
import { ChevronDown, ChevronRight, Search } from "@/components/icons";
import {
  diffTokens,
  parseEntitySpec,
  shortVariantName,
  type ParsedApplyAssignment,
  type ParsedCommandDiff,
  type ParsedDataField,
  type ParsedEventField,
  type ParsedEventItem,
  type ParsedFunctionDiff,
  type ParsedGuardItem,
  type ParsedValueDiff,
  type ParseMode,
} from "@/lib/entity-diff-parser";
import {
  cleanRustSpacing,
  formatRustBody,
  tokenizeRustLine,
} from "@/lib/rust-format";
import { EntityTransitionGraph } from "./EntityTransitionGraph";
import { FlowJumpButton } from "./FlowJumpButton";
import { SymbolText } from "./SymbolText";
import type { SymbolOrigin } from "@/lib/workbench";

interface EntityVisualDiffProps {
  relPath: string;
  content: string;
  mode: ParseMode;
  /** Full base+diff spec content so the Lifecycle graph & header stay complete even when `In context` is off. */
  fullContent?: string;
  /** Invoked if the user clicks a Lifecycle command that isn't visible in compact diff mode. */
  onEnsureFullContext?: () => void;
}

function InlineTokenDiff(props: {
  oldText: string;
  newText: string;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const chunks = createMemo(() => diffTokens(props.oldText, props.newText));
  return (
    <span class="break-words font-mono text-[11.5px] leading-relaxed">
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

function DataFieldList(props: {
  fields: ParsedDataField[];
  relPath: string;
  origin: SymbolOrigin;
}) {
  return (
    <div class="grid gap-x-6 gap-y-1 sm:grid-cols-2">
      <For each={props.fields}>
        {(f) => {
          const noticeableTags = () =>
            f.tags.filter((t) => t !== "immutable");
          return (
            <div
              class={`flex items-baseline justify-between gap-2 rounded-[3px] px-2 py-1 font-mono text-[11.5px] ${
                f.status === "added"
                  ? "bg-[#2ea043]/10 text-[#7ee787]"
                  : f.status === "removed"
                    ? "bg-[#f85149]/10 text-[#ffa198] line-through"
                    : "hover:bg-white/[0.02]"
              }`}
            >
              <span class="flex min-w-0 items-baseline gap-1.5 truncate">
                <Show when={f.isNested}>
                  <span class="rounded bg-[#c586c0]/15 px-1 text-[10px] text-[#c586c0]">
                    nested
                  </span>
                </Show>
                <span class="truncate text-[#9cdcfe]">{f.name}</span>
              </span>
              <span class="flex shrink-0 items-baseline gap-1.5">
                <span class="max-w-[200px] truncate text-[#4ec9b0]/90" title={f.type}>
                  <SymbolText text={f.type} relPath={props.relPath} origin={props.origin} />
                </span>
                <For each={noticeableTags()}>
                  {(tag) => (
                    <span
                      class={`rounded px-1 text-[9.5px] ${
                        tag === "mutable"
                          ? "bg-[#cca700]/15 text-[#e2c08d]"
                          : "bg-white/[0.06] text-[var(--vscode-fg-muted)]"
                      }`}
                    >
                      {tag}
                    </span>
                  )}
                </For>
              </span>
            </div>
          );
        }}
      </For>
    </div>
  );
}

function formatSerdeTag(tag: string): string {
  return tag.replace(/^serde:\s*/, "");
}

function EventFieldRow(props: {
  field: ParsedEventField;
  relPath: string;
  origin: SymbolOrigin;
  compact?: boolean;
}) {
  const st = () => props.field.status ?? "unchanged";
  const showTags = () =>
    st() !== "unchanged"
      ? props.field.tags
      : props.field.tags.filter((t) => t !== "serde: required");

  return (
    <div
      class={`flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 rounded-[3px] px-2 py-[3px] font-mono text-[11.5px] ${
        st() === "added"
          ? "bg-[#2ea043]/12 text-[#7ee787]"
          : st() === "removed"
            ? "bg-[#f85149]/12 text-[#ffa198]"
            : st() === "modified"
              ? "bg-[#cca700]/10"
              : "hover:bg-white/[0.02]"
      }`}
    >
      <span class="inline-flex min-w-0 items-baseline gap-1">
        <Show when={st() === "added"}>
          <span class="shrink-0 font-semibold text-[#3fb950]">+</span>
        </Show>
        <Show when={st() === "removed"}>
          <span class="shrink-0 font-semibold text-[#f85149]">-</span>
        </Show>
        <Show when={st() === "modified"}>
          <span class="shrink-0 font-semibold text-[#e2c08d]">~</span>
        </Show>
        <span
          class={
            st() === "removed"
              ? "text-[#ffa198] line-through"
              : st() === "added"
                ? "text-[#a6f3b6]"
                : "text-[#9cdcfe]"
          }
        >
          {props.field.name}
        </span>
        <span class="text-[var(--vscode-fg-subtle)]">:</span>
      </span>

      <span class="inline-flex flex-wrap items-baseline gap-1.5">
        <Show when={props.field.oldType}>
          {(ot) => (
            <>
              <SymbolText
                text={ot()}
                relPath={props.relPath}
                origin={props.origin}
                class="text-[#ffa198]/85 line-through"
              />
              <span class="text-[10px] text-[var(--vscode-fg-subtle)]">→</span>
            </>
          )}
        </Show>
        <span
          class={st() === "removed" ? "line-through opacity-80" : undefined}
          title={props.field.type}
        >
          <SymbolText
            text={props.field.type}
            relPath={props.relPath}
            origin={props.origin}
            class={
              st() === "added"
                ? "text-[#7ee787]"
                : st() === "removed"
                  ? "text-[#ffa198]"
                  : "text-[#4ec9b0]/90"
            }
          />
        </span>

        <Show when={props.field.oldTags && props.field.oldTags.length > 0}>
          <For each={props.field.oldTags!}>
            {(tag) => (
              <span class="rounded bg-[#f85149]/15 px-1 text-[9.5px] text-[#ffa198] line-through">
                {formatSerdeTag(tag)}
              </span>
            )}
          </For>
          <span class="text-[10px] text-[var(--vscode-fg-subtle)]">→</span>
        </Show>

        <For each={showTags()}>
          {(tag) => (
            <span
              class={`rounded px-1 text-[9.5px] ${
                tag === "serde: default"
                  ? "bg-[#569cd6]/15 text-[#9cdcfe]"
                  : "bg-white/[0.06] text-[var(--vscode-fg-muted)]"
              }`}
            >
              {formatSerdeTag(tag)}
            </span>
          )}
        </For>
      </span>
    </div>
  );
}

function ApplyAssignmentRow(props: {
  item: ParsedApplyAssignment;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const eqIdx = () => props.item.text.indexOf("=");
  const lhs = () => (eqIdx() > 0 ? props.item.text.slice(0, eqIdx()).trim() : "");
  const rhs = () => (eqIdx() > 0 ? props.item.text.slice(eqIdx() + 1).trim() : props.item.text);

  return (
    <div
      class={`flex items-baseline gap-1.5 rounded-[3px] px-2 py-[2px] font-mono text-[11px] ${
        props.item.status === "added"
          ? "bg-[#2ea043]/12 text-[#7ee787]"
          : props.item.status === "removed"
            ? "bg-[#f85149]/12 text-[#ffa198] line-through"
            : "text-[var(--vscode-fg-muted)]"
      }`}
    >
      <Show when={props.item.status === "added"}>
        <span class="shrink-0 font-semibold text-[#3fb950]">+</span>
      </Show>
      <Show when={props.item.status === "removed"}>
        <span class="shrink-0 font-semibold text-[#f85149]">-</span>
      </Show>
      <Show
        when={lhs().length > 0}
        fallback={
          <SymbolText text={rhs()} relPath={props.relPath} origin={props.origin} />
        }
      >
        <span
          class={
            props.item.status === "added"
              ? "text-[#a6f3b6]"
              : props.item.status === "removed"
                ? "text-[#ffa198]"
                : "text-[#9cdcfe]/90"
          }
        >
          {lhs()}
        </span>
        <span class="text-[var(--vscode-fg-subtle)]">=</span>
        <SymbolText
          text={rhs()}
          relPath={props.relPath}
          origin={props.origin}
          class="break-all"
        />
      </Show>
    </div>
  );
}

function EventRow(props: {
  ev: ParsedEventItem;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const isModified = () => props.ev.status === "modified";
  const changedFields = createMemo(() => {
    const order: Record<string, number> = { removed: 0, added: 1, modified: 2 };
    return props.ev.fields
      .filter((f) => (f.status ?? "unchanged") !== "unchanged")
      .sort((a, b) => (order[a.status ?? "modified"] ?? 9) - (order[b.status ?? "modified"] ?? 9));
  });
  const unchangedFields = createMemo(() =>
    props.ev.fields.filter((f) => (f.status ?? "unchanged") === "unchanged"),
  );

  const allApply = createMemo<ParsedApplyAssignment[]>(() => {
    if (props.ev.applyAssignments && props.ev.applyAssignments.length > 0) {
      return props.ev.applyAssignments;
    }
    if (!props.ev.applyEffect) return [];
    const st: "added" | "removed" | "unchanged" =
      props.ev.status === "added"
        ? "added"
        : props.ev.status === "removed"
          ? "removed"
          : "unchanged";
    return props.ev.applyEffect
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean)
      .map((text) => ({ text, status: st }));
  });
  const changedApply = createMemo(() =>
    allApply().filter((a) => a.status !== "unchanged"),
  );
  const unchangedApply = createMemo(() =>
    allApply().filter((a) => a.status === "unchanged"),
  );

  const hasManyFields = () => props.ev.fields.length > 3;
  const [expanded, setExpanded] = createSignal(
    props.ev.status === "added" || props.ev.status === "removed",
  );
  const [showUnchangedFields, setShowUnchangedFields] = createSignal(false);
  const [showUnchangedApply, setShowUnchangedApply] = createSignal(false);

  const borderStyle = () => {
    if (props.ev.status === "added") return "border-l-2 border-[#3fb950] bg-[#2ea043]/[0.07]";
    if (props.ev.status === "removed") return "border-l-2 border-[#f85149] bg-[#f85149]/[0.07]";
    if (props.ev.status === "modified") return "border-l-2 border-[#cca700]/75 bg-white/[0.02]";
    return "border-l-2 border-transparent hover:bg-white/[0.02]";
  };

  return (
    <div class={`rounded-[3px] px-3 py-2 font-mono text-[12px] ${borderStyle()}`}>
      {/* Header Line */}
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-baseline gap-2">
          <span
            class={
              props.ev.status === "added"
                ? "font-semibold text-[#7ee787]"
                : props.ev.status === "removed"
                  ? "font-semibold text-[#ffa198] line-through"
                  : props.ev.status === "modified"
                    ? "font-semibold text-[#e2c08d]"
                    : "font-medium text-[#4ec9b0]"
            }
          >
            {props.ev.status === "added"
              ? `+ ${props.ev.name}`
              : props.ev.status === "removed"
                ? `- ${props.ev.name}`
                : props.ev.status === "modified"
                  ? `~ ${props.ev.name}`
                  : props.ev.name}
          </span>

          {/* Compact inline preview for short non-modified events & DTOs */}
          <Show
            when={
              !isModified() &&
              props.ev.fields.length > 0 &&
              props.ev.fields.length <= 2
            }
          >
            <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
              {"{ "}
              <For each={props.ev.fields}>
                {(f, i) => (
                  <>
                    <Show when={i() > 0}>, </Show>
                    <span class="text-[#9cdcfe]">{f.name}</span>
                    <span>: </span>
                    <SymbolText
                      text={f.type}
                      relPath={props.relPath}
                      origin={props.origin}
                      class="text-[#4ec9b0]/90"
                    />
                  </>
                )}
              </For>
              {" }"}
            </span>
          </Show>

          {/* Toggle pill for non-modified events with >2 fields */}
          <Show when={!isModified() && props.ev.fields.length > 2}>
            <button
              type="button"
              onClick={() => setExpanded((v) => !v)}
              class="inline-flex items-center gap-1 rounded px-1.5 py-[1px] text-[10.5px] text-[var(--vscode-fg-muted)] transition hover:bg-white/[0.06] hover:text-[var(--vscode-fg)]"
            >
              <Show when={expanded()} fallback={<ChevronRight class="h-3 w-3" />}>
                <ChevronDown class="h-3 w-3" />
              </Show>
              <span>{props.ev.fields.length} fields</span>
            </button>
          </Show>

          {/* Summary counts for modified events */}
          <Show when={isModified()}>
            <span class="flex items-center gap-1.5 text-[10.5px] text-[var(--vscode-fg-muted)]">
              <Show when={changedFields().length > 0}>
                <span>
                  {changedFields().filter((f) => f.status === "added").length > 0 && (
                    <span class="text-[#7ee787]">
                      +{changedFields().filter((f) => f.status === "added").length}
                    </span>
                  )}
                  {changedFields().filter((f) => f.status === "added").length > 0 &&
                    changedFields().filter((f) => f.status === "removed").length > 0 &&
                    " "}
                  {changedFields().filter((f) => f.status === "removed").length > 0 && (
                    <span class="text-[#ffa198]">
                      -{changedFields().filter((f) => f.status === "removed").length}
                    </span>
                  )}
                  {changedFields().filter((f) => f.status === "modified").length > 0 && (
                    <span class="text-[#e2c08d]">
                      {" "}
                      ~{changedFields().filter((f) => f.status === "modified").length}
                    </span>
                  )}
                  <span class="ml-1">field{changedFields().length === 1 ? "" : "s"}</span>
                </span>
              </Show>
              <Show when={changedApply().length > 0}>
                <span class="text-[#c586c0]/90">· apply</span>
              </Show>
            </span>
          </Show>
        </div>

        {/* Unchanged fields toggle for modified events */}
        <Show when={isModified() && unchangedFields().length > 0}>
          <button
            type="button"
            onClick={() => setShowUnchangedFields((v) => !v)}
            class="inline-flex items-center gap-1 rounded px-1.5 py-[1px] text-[10.5px] text-[var(--vscode-fg-subtle)] transition hover:bg-white/[0.06] hover:text-[var(--vscode-fg)]"
          >
            <Show when={showUnchangedFields()} fallback={<ChevronRight class="h-3 w-3" />}>
              <ChevronDown class="h-3 w-3" />
            </Show>
            <span>
              {showUnchangedFields()
                ? "hide unchanged"
                : `${unchangedFields().length} unchanged`}
            </span>
          </button>
        </Show>
      </div>

      {/* MODIFIED EVENT BODY: Changed fields immediately + collapsible unchanged fields */}
      <Show when={isModified()}>
        <Show when={changedFields().length > 0}>
          <div class="mt-2 space-y-1">
            <For each={changedFields()}>
              {(f) => (
                <EventFieldRow
                  field={f}
                  relPath={props.relPath}
                  origin={props.origin}
                />
              )}
            </For>
          </div>
        </Show>

        <Show when={showUnchangedFields() && unchangedFields().length > 0}>
          <div class="mt-2 grid gap-x-6 gap-y-0.5 border-t border-[var(--vscode-border)]/50 pt-2 sm:grid-cols-2">
            <For each={unchangedFields()}>
              {(f) => (
                <EventFieldRow
                  field={f}
                  relPath={props.relPath}
                  origin={props.origin}
                />
              )}
            </For>
          </div>
        </Show>
      </Show>

      {/* NON-MODIFIED EVENT BODY: Clean 2-column grid for 3+ fields when expanded */}
      <Show when={!isModified() && props.ev.fields.length > 2 && (expanded() || (!hasManyFields() && props.ev.fields.length === 3))}>
        <div class="mt-2 grid gap-x-6 gap-y-0.5 sm:grid-cols-2">
          <For each={props.ev.fields}>
            {(f) => (
              <EventFieldRow
                field={f}
                relPath={props.relPath}
                origin={props.origin}
              />
            )}
          </For>
        </div>
      </Show>

      {/* APPLY HYDRATION SECTION */}
      <Show when={allApply().length > 0}>
        <div class="mt-2 border-t border-[var(--vscode-border)]/45 pt-1.5">
          {/* Case A: Apply has diff changes -> show changed assignments immediately, collapse rest */}
          <Show
            when={changedApply().length > 0}
            fallback={
              /* Case B: Unchanged apply -> inline if <= 2 short items, else clean collapsible list */
              <Show
                when={allApply().length <= 2 && (props.ev.applyEffect?.length ?? 0) <= 95}
                fallback={
                  <div>
                    <button
                      type="button"
                      onClick={() => setShowUnchangedApply((v) => !v)}
                      class="inline-flex items-center gap-1 rounded px-1 py-[1px] text-[10.5px] text-[var(--vscode-fg-subtle)] transition hover:bg-white/[0.05] hover:text-[var(--vscode-fg)]"
                    >
                      <Show
                        when={showUnchangedApply()}
                        fallback={<ChevronRight class="h-3 w-3" />}
                      >
                        <ChevronDown class="h-3 w-3" />
                      </Show>
                      <span class="text-[#c586c0]/85">apply</span>
                      <span>({allApply().length})</span>
                    </button>
                    <Show when={showUnchangedApply()}>
                      <div class="mt-1 grid gap-x-4 gap-y-0.5 pl-1 sm:grid-cols-2">
                        <For each={allApply()}>
                          {(item) => (
                            <ApplyAssignmentRow
                              item={item}
                              relPath={props.relPath}
                              origin={props.origin}
                            />
                          )}
                        </For>
                      </div>
                    </Show>
                  </div>
                }
              >
                <div class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 text-[11px] text-[var(--vscode-fg-subtle)]">
                  <span class="text-[#c586c0]/85">apply</span>
                  <SymbolText
                    text={props.ev.applyEffect ?? ""}
                    relPath={props.relPath}
                    origin={props.origin}
                    class="text-[var(--vscode-fg-muted)]"
                  />
                </div>
              </Show>
            }
          >
            <div class="flex items-center justify-between gap-2 pb-1">
              <span class="text-[10.5px] text-[#c586c0]/90">apply</span>
              <Show when={unchangedApply().length > 0}>
                <button
                  type="button"
                  onClick={() => setShowUnchangedApply((v) => !v)}
                  class="inline-flex items-center gap-1 rounded px-1.5 py-[1px] text-[10.5px] text-[var(--vscode-fg-subtle)] transition hover:bg-white/[0.06] hover:text-[var(--vscode-fg)]"
                >
                  <Show
                    when={showUnchangedApply()}
                    fallback={<ChevronRight class="h-3 w-3" />}
                  >
                    <ChevronDown class="h-3 w-3" />
                  </Show>
                  <span>
                    {showUnchangedApply()
                      ? "hide unchanged"
                      : `${unchangedApply().length} unchanged`}
                  </span>
                </button>
              </Show>
            </div>
            <div class="space-y-0.5">
              <For each={changedApply()}>
                {(item) => (
                  <ApplyAssignmentRow
                    item={item}
                    relPath={props.relPath}
                    origin={props.origin}
                  />
                )}
              </For>
            </div>
            <Show when={showUnchangedApply() && unchangedApply().length > 0}>
              <div class="mt-1.5 grid gap-x-4 gap-y-0.5 border-t border-[var(--vscode-border)]/35 pt-1.5 sm:grid-cols-2">
                <For each={unchangedApply()}>
                  {(item) => (
                    <ApplyAssignmentRow
                      item={item}
                      relPath={props.relPath}
                      origin={props.origin}
                    />
                  )}
                </For>
              </div>
            </Show>
          </Show>
        </div>
      </Show>
    </div>
  );
}

function GuardRow(props: {
  guard: ParsedGuardItem;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const kindPill = (kind: "reject" | "fault", struck = false) => (
    <span
      class={`rounded-[3px] px-1.5 py-[1px] font-mono text-[10px] font-medium uppercase ${
        struck
          ? "bg-[#f85149]/15 text-[#ffa198] line-through"
          : kind === "fault"
            ? "bg-[#f85149]/20 text-[#ffa198]"
            : "bg-[#cca700]/15 text-[#e2c08d]"
      }`}
    >
      {kind}
    </span>
  );

  return (
    <div
      class={`flex flex-col gap-0.5 rounded-[3px] px-2 py-1 ${
        props.guard.status === "added"
          ? "bg-[#2ea043]/10"
          : props.guard.status === "removed"
            ? "bg-[#f85149]/10"
            : ""
      }`}
    >
      <div class="flex flex-wrap items-center gap-1.5">
        <Show when={props.guard.oldKind}>
          {(ok) => (
            <>
              {kindPill(ok(), true)}
              <span class="text-[10px] text-[var(--vscode-fg-muted)]">→</span>
            </>
          )}
        </Show>
        {kindPill(props.guard.kind, props.guard.status === "removed")}
        <SymbolText
          text={props.guard.errorName}
          relPath={props.relPath}
          origin={props.origin}
          class={`font-mono text-[11.5px] font-medium ${
            props.guard.status === "removed"
              ? "text-[#ffa198] line-through"
              : props.guard.status === "added"
                ? "text-[#7ee787]"
                : "text-[var(--vscode-fg-bright)]"
          }`}
        />
      </div>
      <Show when={props.guard.condition}>
        <div class="pl-1 font-mono text-[11.5px] text-[var(--vscode-fg-muted)]">
          <span class="mr-1.5 opacity-60">when</span>
          <Show
            when={props.guard.oldCondition}
            fallback={
              <SymbolText
                text={cleanRustSpacing(props.guard.condition)}
                relPath={props.relPath}
                origin={props.origin}
                class={
                  props.guard.status === "added"
                    ? "text-[#7ee787]"
                    : props.guard.status === "removed"
                      ? "text-[#ffa198] line-through"
                      : "text-[var(--vscode-fg)]"
                }
              />
            }
          >
            {(oldCond) => (
              <InlineTokenDiff
                oldText={cleanRustSpacing(oldCond())}
                newText={cleanRustSpacing(props.guard.condition)}
                relPath={props.relPath}
                origin={props.origin}
              />
            )}
          </Show>
        </div>
      </Show>
    </div>
  );
}

function CommandBlock(props: {
  cmd: ParsedCommandDiff;
  highlighted: boolean;
  onHover: (cmd: string | null) => void;
  onFocusInGraph?: (cmd: string) => void;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const [flowOpen, setFlowOpen] = createSignal(false);

  const idempotencyChanged = () =>
    props.cmd.idempotentOld !== props.cmd.idempotentNew;

  const hasIdempotency = () =>
    Boolean(props.cmd.idempotentOld || props.cmd.idempotentNew);

  const changedFlowCount = createMemo(
    () => props.cmd.flowLines.filter((l) => l.op !== " ").length,
  );

  return (
    <div
      id={`cmd-${props.cmd.name}`}
      onMouseEnter={() => props.onHover(props.cmd.name)}
      onMouseLeave={() => props.onHover(null)}
      onClick={(e) => {
        if (!props.onFocusInGraph) return;
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        if (window.getSelection()?.toString()) return;
        if ((e.target as HTMLElement | null)?.closest("button, a, input")) return;
        props.onFocusInGraph(props.cmd.name);
      }}
      class={`border-l-2 py-2 pl-3 transition-colors ${
        props.onFocusInGraph ? "cursor-pointer" : ""
      } ${
        props.highlighted
          ? "border-[#0078d4] bg-[#0078d4]/[0.06]"
          : props.cmd.status === "added"
            ? "border-[#3fb950]"
            : props.cmd.status === "removed"
              ? "border-[#f85149]"
              : props.cmd.status === "modified"
                ? "border-[#e2c08d]"
                : "border-[var(--vscode-border-strong)]"
      }`}
    >
      {/* Signature Line */}
      <div class="flex flex-wrap items-center justify-between gap-2 font-mono text-[12.5px]">
        <div class="flex min-w-0 flex-wrap items-baseline gap-2">
          <Show when={props.cmd.oldName}>
            {(oldName) => (
              <>
                <span class="rounded-[2px] bg-[#f85149]/15 px-1 text-[#ffa198] line-through">
                  {oldName()}
                </span>
                <span class="text-[var(--vscode-fg-muted)]">→</span>
              </>
            )}
          </Show>
          <span
            class={`font-semibold ${
              props.onFocusInGraph ? "hover:underline" : ""
            } ${
              props.cmd.status === "removed"
                ? "text-[#ffa198] line-through"
                : props.cmd.oldName || props.cmd.status === "added"
                  ? "text-[#7ee787]"
                  : "text-[#dcdcaa]"
            }`}
            title={props.onFocusInGraph ? "Click to highlight in Lifecycle graph" : undefined}
          >
            {props.cmd.name}
          </span>
          <SymbolText
            text={props.cmd.signature.slice(props.cmd.name.length)}
            relPath={props.relPath}
            origin={props.origin}
            class="text-[11.5px] text-[var(--vscode-fg-muted)]"
          />
        </div>
        <FlowJumpButton
          relPath={props.relPath}
          entityCommand={props.cmd.name}
          compact
        />
      </div>

      {/* Structured Contract Rows */}
      <div class="mt-2 space-y-1.5 text-[12px]">
        <Show when={hasIdempotency()}>
          <div class="grid grid-cols-[92px_1fr] items-baseline gap-2">
            <span class="font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
              idempotent
            </span>
            <div class="font-mono text-[11.5px]">
              <Show
                when={idempotencyChanged()}
                fallback={
                  <span class="text-[var(--vscode-fg-muted)]">
                    {shortVariantName(props.cmd.idempotentNew ?? "")}
                  </span>
                }
              >
                <Show when={props.cmd.idempotentOld && props.cmd.idempotentNew}>
                  <span class="rounded-[2px] bg-[#f85149]/15 px-1 text-[#ffa198] line-through">
                    {shortVariantName(props.cmd.idempotentOld!)}
                  </span>
                  <span class="mx-1.5 text-[var(--vscode-fg-muted)]">→</span>
                  <span class="rounded-[2px] bg-[#2ea043]/20 px-1 text-[#7ee787]">
                    {shortVariantName(props.cmd.idempotentNew!)}
                  </span>
                </Show>
                <Show when={!props.cmd.idempotentOld && props.cmd.idempotentNew}>
                  <span class="rounded-[2px] bg-[#2ea043]/20 px-1 text-[#7ee787]">
                    + {shortVariantName(props.cmd.idempotentNew!)}
                  </span>
                </Show>
                <Show when={props.cmd.idempotentOld && !props.cmd.idempotentNew}>
                  <span class="rounded-[2px] bg-[#f85149]/15 px-1 text-[#ffa198] line-through">
                    - {shortVariantName(props.cmd.idempotentOld!)}
                  </span>
                </Show>
              </Show>
            </div>
          </div>
        </Show>

        <Show when={props.cmd.guards.length > 0}>
          <div class="grid grid-cols-[92px_1fr] items-start gap-2">
            <span class="pt-1 font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
              guards
            </span>
            <div class="space-y-1">
              <For each={props.cmd.guards}>
                {(g) => <GuardRow guard={g} relPath={props.relPath} origin={props.origin} />}
              </For>
            </div>
          </div>
        </Show>

        <Show when={props.cmd.emits.length > 0}>
          <div class="grid grid-cols-[92px_1fr] items-baseline gap-2">
            <span class="font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
              emits
            </span>
            <div class="flex flex-wrap items-center gap-1.5 font-mono text-[11.5px]">
              <For each={props.cmd.emits}>
                {(em) => (
                  <span
                    class={`inline-flex items-baseline gap-1 rounded-[3px] border px-1.5 py-[1px] ${
                      em.status === "added"
                        ? "border-[#3fb950]/50 bg-[#2ea043]/15 text-[#7ee787]"
                        : em.status === "removed"
                          ? "border-[#f85149]/40 bg-[#f85149]/10 text-[#ffa198] line-through"
                          : "border-[var(--vscode-border-strong)] bg-[#181818] text-[#4ec9b0]"
                    }`}
                    title={em.payload}
                  >
                    <span>
                      {em.status === "added"
                        ? `+ ${em.eventName}`
                        : em.status === "removed"
                          ? `- ${em.eventName}`
                          : em.eventName}
                    </span>
                  </span>
                )}
              </For>
            </div>
          </div>
        </Show>

        <Show when={props.cmd.mutations.length > 0}>
          <div class="grid grid-cols-[92px_1fr] items-baseline gap-2">
            <span class="font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
              mutates
            </span>
            <div class="space-y-0.5 font-mono text-[11.5px]">
              <For each={props.cmd.mutations}>
                {(m) => (
                    <div
                      class={
                        m.op === "+"
                          ? "text-[#7ee787]"
                          : m.op === "-"
                            ? "text-[#ffa198] line-through"
                            : "text-[var(--vscode-fg-muted)]"
                      }
                    >
                      <SymbolText text={m.text} relPath={props.relPath} origin={props.origin} />
                    </div>
                )}
              </For>
            </div>
          </div>
        </Show>

        <Show when={props.cmd.flowLines.length > 0}>
          <div class="grid grid-cols-[92px_1fr] items-start gap-2">
            <span class="pt-0.5 font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
              flow
            </span>
            <div>
              <button
                type="button"
                onClick={() => setFlowOpen((v) => !v)}
                class="inline-flex items-center gap-1 font-mono text-[11px] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg-bright)]"
              >
                <Show when={flowOpen()} fallback={<ChevronRight class="h-3 w-3" />}>
                  <ChevronDown class="h-3 w-3" />
                </Show>
                <span>
                  {props.cmd.flowLines.length} lines
                  <Show when={changedFlowCount() > 0}>
                    <span class="ml-1 text-[#e2c08d]">
                      ({changedFlowCount()} changed)
                    </span>
                  </Show>
                </span>
              </button>

              <Show when={flowOpen()}>
                <div class="mt-1.5 overflow-x-auto rounded border border-[var(--vscode-border)] bg-[#181818] py-1.5 font-mono text-[11px] leading-[1.5]">
                  <For each={props.cmd.flowLines}>
                    {(ln) => (
                      <div
                        class={`whitespace-pre px-2.5 ${
                          ln.op === "+"
                            ? "bg-[#2ea043]/15 text-[#7ee787]"
                            : ln.op === "-"
                              ? "bg-[#f85149]/15 text-[#ffa198]"
                              : "text-[var(--vscode-fg-muted)]"
                        }`}
                      >
                        {ln.op === " " ? "  " : `${ln.op} `}
                        <SymbolText
                          text={ln.text.trimStart()}
                          relPath={props.relPath}
                          origin={props.origin}
                        />
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </div>
          </div>
        </Show>
      </div>
    </div>
  );
}

function RustTokenizedLine(props: {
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

function RustCodeBody(props: {
  code: string;
  relPath: string;
  origin: SymbolOrigin;
  status?: "added" | "removed" | "modified" | "unchanged";
}) {
  const lines = createMemo(() => formatRustBody(props.code));
  const isMulti = () => lines().length > 1;
  const struck = () => props.status === "removed";

  return (
    <Show
      when={isMulti()}
      fallback={
        <div
          class={`mt-0.5 pl-2 font-mono text-[11.5px] leading-relaxed ${
            struck() ? "line-through opacity-80" : ""
          }`}
        >
          <span class="mr-1 text-[var(--vscode-fg-subtle)]">=</span>
          <RustTokenizedLine
            line={lines()[0] ?? ""}
            relPath={props.relPath}
            origin={props.origin}
            dimColor={
              props.status === "added"
                ? "#c9f5d2"
                : props.status === "removed"
                  ? "#ffb8b1"
                  : "#d4d4d4"
            }
          />
        </div>
      }
    >
      <div
        class={`mt-1.5 overflow-x-auto rounded border border-[var(--vscode-border)]/70 bg-[#161616]/90 px-2.5 py-2 font-mono text-[11.5px] leading-[1.55] ${
          struck() ? "line-through opacity-80" : ""
        }`}
      >
        <For each={lines()}>
          {(ln) => (
            <div class="whitespace-pre">
              <RustTokenizedLine
                line={ln}
                relPath={props.relPath}
                origin={props.origin}
                dimColor={
                  props.status === "added"
                    ? "#c9f5d2"
                    : props.status === "removed"
                      ? "#ffb8b1"
                      : "#d4d4d4"
                }
              />
            </div>
          )}
        </For>
      </div>
    </Show>
  );
}

function FunctionRow(props: {
  fn: ParsedFunctionDiff;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const [bodyOpen, setBodyOpen] = createSignal(false);

  const effectiveKind = createMemo(() => {
    if (props.fn.kind && props.fn.kind !== "fn") return props.fn.kind;
    const sig = props.fn.signature;
    const returnsSelf = /->\s*(?:(?:Result|Option)<\s*)?Self\b/.test(sig);
    if (!returnsSelf) return props.fn.kind;
    const bodyText = [
      props.fn.body ?? "",
      ...(props.fn.bodyLines?.map((l) => l.text) ?? []),
    ].join("\n");
    // Static associated function returning Self (no `self` receiver used in body) => factory
    if (!/\bself\b/.test(bodyText)) return "ctor";
    return props.fn.kind;
  });

  const cleanSig = createMemo(() => cleanRustSpacing(props.fn.signature));

  return (
    <div
      class={`rounded-[3px] border-l-2 px-2.5 py-1.5 font-mono text-[11.5px] ${
        props.fn.status === "added"
          ? "border-[#3fb950] bg-[#2ea043]/10"
          : props.fn.status === "removed"
            ? "border-[#f85149] bg-[#f85149]/10"
            : props.fn.status === "modified"
              ? "border-[#e2c08d] bg-white/[0.015]"
              : "border-transparent hover:bg-white/[0.02]"
      }`}
    >
      <div class="flex flex-wrap items-baseline gap-1.5">
        <Show when={effectiveKind() && effectiveKind() !== "fn"}>
          <span
            class={`rounded px-1 text-[10px] ${
              effectiveKind() === "ctor"
                ? "bg-[#4ec9b0]/15 text-[#4ec9b0]"
                : effectiveKind() === "cmd"
                  ? "bg-[#cca700]/15 text-[#e2c08d]"
                  : effectiveKind() === "assert"
                    ? "bg-[#f85149]/15 text-[#ffa198]"
                    : "bg-[#c586c0]/15 text-[#c586c0]"
            }`}
          >
            {effectiveKind() === "ctor" ? "factory" : effectiveKind()}
          </span>
        </Show>
        <span
          class={`font-medium ${
            props.fn.status === "added"
              ? "text-[#7ee787]"
              : props.fn.status === "removed"
                ? "text-[#ffa198] line-through"
                : "text-[#dcdcaa]"
          }`}
        >
          {props.fn.status === "added" ? "+ " : props.fn.status === "removed" ? "- " : ""}
          <SymbolText text={cleanSig()} relPath={props.relPath} origin={props.origin} />
        </span>
      </div>
      <Show when={props.fn.body}>
        <Show
          when={props.fn.oldBody}
          fallback={
            <RustCodeBody
              code={props.fn.body}
              relPath={props.relPath}
              origin={props.origin}
              status={props.fn.status}
            />
          }
        >
          {(oldB) => (
            <div class="mt-1 space-y-1">
              <Show
                when={
                  formatRustBody(oldB()).length === 1 &&
                  formatRustBody(props.fn.body).length === 1
                }
                fallback={
                  <>
                    <RustCodeBody
                      code={oldB()}
                      relPath={props.relPath}
                      origin={props.origin}
                      status="removed"
                    />
                    <RustCodeBody
                      code={props.fn.body}
                      relPath={props.relPath}
                      origin={props.origin}
                      status="added"
                    />
                  </>
                }
              >
                <div class="mt-0.5 pl-2 text-[11.5px] text-[var(--vscode-fg-muted)]">
                  <span class="mr-1 opacity-60">=</span>
                  <InlineTokenDiff
                    oldText={cleanRustSpacing(oldB())}
                    newText={cleanRustSpacing(props.fn.body)}
                    relPath={props.relPath}
                    origin={props.origin}
                  />
                </div>
              </Show>
            </div>
          )}
        </Show>
      </Show>
      <Show when={props.fn.guards && props.fn.guards.length > 0}>
        <div class="mt-1 space-y-1 pl-2">
          <For each={props.fn.guards}>
            {(g) => <GuardRow guard={g} relPath={props.relPath} origin={props.origin} />}
          </For>
        </div>
      </Show>
      <Show when={props.fn.mutations && props.fn.mutations.length > 0}>
        <div class="mt-1 space-y-0.5 pl-2 text-[11px] text-[var(--vscode-fg-muted)]">
          <For each={props.fn.mutations}>
            {(m) => (
              <div>
                <span class="mr-1.5 opacity-60">mut</span>
                <SymbolText text={m.text} relPath={props.relPath} origin={props.origin} />
              </div>
            )}
          </For>
        </div>
      </Show>
      <Show when={props.fn.bodyLines && props.fn.bodyLines.length > 0}>
        <div class="mt-1 pl-2">
          <button
            type="button"
            onClick={() => setBodyOpen((v) => !v)}
            class="inline-flex items-center gap-1 text-[11px] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg-bright)]"
          >
            <Show when={bodyOpen()} fallback={<ChevronRight class="h-3 w-3" />}>
              <ChevronDown class="h-3 w-3" />
            </Show>
            <span>{props.fn.bodyLines!.length} lines</span>
          </button>
          <Show when={bodyOpen()}>
            <div class="mt-1 overflow-x-auto rounded border border-[var(--vscode-border)] bg-[#161616] py-1.5 text-[11.5px] leading-[1.55]">
              <For each={props.fn.bodyLines}>
                {(ln) => (
                  <div
                    class={`whitespace-pre px-2.5 ${
                      ln.op === "+"
                        ? "bg-[#2ea043]/15 text-[#7ee787]"
                        : ln.op === "-"
                          ? "bg-[#f85149]/15 text-[#ffa198]"
                          : "text-[var(--vscode-fg-muted)]"
                    }`}
                  >
                    {ln.op === " " ? "  " : `${ln.op} `}
                    <RustTokenizedLine
                      line={cleanRustSpacing(ln.text.trimStart())}
                      relPath={props.relPath}
                      origin={props.origin}
                    />
                  </div>
                )}
              </For>
            </div>
          </Show>
        </div>
      </Show>
    </div>
  );
}

function ValueDiffBlock(props: {
  val: ParsedValueDiff;
  relPath: string;
  origin: SymbolOrigin;
  highlighted?: boolean;
}) {
  return (
    <div
      id={`sym-${props.val.name}`}
      class={`scroll-mt-4 space-y-2.5 border-b border-[var(--vscode-border)] pb-4 transition-colors last:border-b-0 ${
        props.highlighted
          ? "rounded border-l-2 border-l-[#0078d4] bg-[#0078d4]/[0.08] px-3 py-2.5"
          : ""
      }`}
    >
      <div class="flex flex-wrap items-baseline gap-2 font-mono">
        <SymbolText
          text={props.val.name}
          relPath={props.relPath}
          origin={props.origin}
          class="text-[13px] font-semibold text-[#4ec9b0]"
        />
        <Show when={props.val.wrappedType}>
          {(wt) => (
            <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
              (<SymbolText text={cleanRustSpacing(wt())} relPath={props.relPath} origin={props.origin} class="text-[#4ec9b0]/90" />)
            </span>
          )}
        </Show>
        <Show when={props.val.meta}>
          {(meta) => (
            <span class="text-[10.5px] text-[var(--vscode-fg-subtle)]">{meta()}</span>
          )}
        </Show>
      </div>

      <Show when={props.val.unit}>
        {(unit) => (
          <div class="font-mono text-[11px] text-[var(--vscode-fg-muted)]">
            <span class="mr-1.5 text-[var(--vscode-fg-subtle)]">unit</span>
            <span>{unit()}</span>
          </div>
        )}
      </Show>

      <Show when={props.val.consts.length > 0}>
        <div class="flex flex-wrap gap-1.5 font-mono text-[10.5px]">
          <For each={props.val.consts}>
            {(c) => (
              <span class="rounded border border-[var(--vscode-border)] bg-[#181818] px-1.5 py-[1px] text-[var(--vscode-fg-muted)]">
                {c}
              </span>
            )}
          </For>
        </div>
      </Show>

      <Show when={props.val.variants.length > 0}>
        <div class="flex flex-wrap items-center gap-1.5 font-mono text-[11.5px]">
          <For each={props.val.variants}>
            {(v, idx) => (
              <>
                <Show when={idx() > 0}>
                  <span class="text-[11px] text-[var(--vscode-fg-subtle)]">·</span>
                </Show>
                <span
                  class={`rounded-[4px] border px-2 py-0.5 ${
                    v.status === "added"
                      ? "border-[#3fb950] bg-[#2ea043]/15 font-medium text-[#7ee787]"
                      : v.status === "removed"
                        ? "border-[#f85149]/60 bg-[#f85149]/10 text-[#ffa198] line-through"
                        : "border-[var(--vscode-border-strong)] bg-[#181818] text-[var(--vscode-fg)]"
                  }`}
                >
                  {v.status === "added" ? "+ " : v.status === "removed" ? "- " : ""}
                  <SymbolText text={v.name} relPath={props.relPath} origin={props.origin} />
                </span>
              </>
            )}
          </For>
        </div>
      </Show>

      <Show when={props.val.fields.length > 0}>
        <DataFieldList
          fields={props.val.fields}
          relPath={props.relPath}
          origin={props.origin}
        />
      </Show>

      <Show when={props.val.ord}>
        {(ord) => (
          <div class="font-mono text-[11px] text-[var(--vscode-fg-muted)]">
            <span class="mr-1.5 rounded bg-[#c586c0]/15 px-1 text-[10px] text-[#c586c0]">
              ord
            </span>
            <SymbolText text={ord()} relPath={props.relPath} origin={props.origin} />
          </div>
        )}
      </Show>

      <Show when={props.val.methods.length > 0}>
        <div class="space-y-1">
          <For each={props.val.methods}>
            {(fn) => <FunctionRow fn={fn} relPath={props.relPath} origin={props.origin} />}
          </For>
        </div>
      </Show>
    </div>
  );
}

export function EntityVisualDiff(props: EntityVisualDiffProps) {
  const parsed = createMemo(() =>
    parseEntitySpec(props.relPath, props.content, props.mode),
  );
  const fullParsed = createMemo(() =>
    props.fullContent && props.fullContent !== props.content
      ? parseEntitySpec(props.relPath, props.fullContent, props.mode)
      : parsed(),
  );
  const lifecycleSource = createMemo(() =>
    fullParsed().kind === "entity" ? fullParsed() : parsed(),
  );
  const locationHash = useLocation({ select: (loc) => loc.hash });
  const targetSymbol = createMemo(() => {
    const raw = locationHash() || "";
    return decodeURIComponent(raw.replace(/^#/, "")).trim();
  });

  const [hoveredCmd, setHoveredCmd] = createSignal<string | null>(null);
  const [selectedCmd, setSelectedCmd] = createSignal<string | null>(null);
  const activeCmd = () => hoveredCmd() ?? selectedCmd();
  const [valueFilter, setValueFilter] = createSignal("");
  const [dtosOpen, setDtosOpen] = createSignal(false);
  const [rejectionsOpen, setRejectionsOpen] = createSignal(false);
  const [showUnchangedValues, setShowUnchangedValues] = createSignal(false);

  // Auto-expand collapsed sections & smoothly scroll to `#SymbolName` target on navigation
  let lastScrolledHashKey = "";
  createEffect(() => {
    const sym = targetSymbol();
    const p = parsed();
    if (!sym) return;

    if (p.kind === "values") {
      if (p.dtos.some((d) => d.name === sym)) {
        setDtosOpen(true);
      }
      if (p.rejections.some((r) => r.name === sym)) {
        setRejectionsOpen(true);
      }
      if (isDiff() && p.values.some((v) => v.name === sym && !isValueTouched(v))) {
        setShowUnchangedValues(true);
      }
    }

    const key = `${props.relPath}#${sym}`;
    if (key !== lastScrolledHashKey) {
      lastScrolledHashKey = key;
      if (sym.startsWith("cmd:")) {
        const cmdName = sym.slice("cmd:".length);
        scrollToCommand(cmdName);
        return;
      }
      window.requestAnimationFrame(() => {
        const el =
          document.getElementById(`sym-${sym}`) ??
          document.getElementById(`cmd-${sym}`);
        if (el) {
          el.scrollIntoView({ behavior: "smooth", block: "center" });
        }
      });
    }
  });

  const isDiff = () => props.mode === "diff";
  const symbolOrigin = (): SymbolOrigin =>
    props.mode === "diff" ? "review-visual" : "atlas-visual";

  const deltaBadges = createMemo(() => {
    const p = parsed();
    if (!isDiff()) return [];
    const out: { text: string; color: string }[] = [];
    if (p.kind === "values") {
      const addedVars = p.values.reduce(
        (n, v) => n + v.variants.filter((x) => x.status === "added").length,
        0,
      );
      const addedFns = p.values.reduce(
        (n, v) => n + v.methods.filter((x) => x.status === "added").length,
        0,
      );
      if (addedVars > 0) out.push({ text: `+${addedVars} variant`, color: "#7ee787" });
      if (addedFns > 0) out.push({ text: `+${addedFns} fn`, color: "#7ee787" });
      return out;
    }

    const evAdded = p.events.filter((e) => e.status === "added").length;
    const evRemoved = p.events.filter((e) => e.status === "removed").length;
    const evModified = p.events.filter((e) => e.status === "modified").length;
    const cmdChanged = p.commands.filter((c) => c.status !== "unchanged").length;
    const fnChanged = p.functions.filter((f) => f.status !== "unchanged").length;

    if (evAdded > 0) out.push({ text: `+${evAdded} event`, color: "#7ee787" });
    if (evRemoved > 0) out.push({ text: `-${evRemoved} event`, color: "#ffa198" });
    if (evModified > 0) out.push({ text: `~${evModified} event`, color: "#e2c08d" });
    if (cmdChanged > 0) out.push({ text: `~${cmdChanged} cmd`, color: "#e2c08d" });
    if (fnChanged > 0) out.push({ text: `~${fnChanged} fn`, color: "#9cdcfe" });
    return out;
  });

  const filteredValues = createMemo(() => {
    const q = valueFilter().trim().toLowerCase();
    const list = parsed().values;
    if (!q) return list;
    return list.filter(
      (v) =>
        v.name.toLowerCase().includes(q) ||
        v.variants.some((vr) => vr.name.toLowerCase().includes(q)),
    );
  });

  const isValueTouched = (v: ParsedValueDiff) =>
    v.status !== "unchanged" ||
    v.variants.some((x) => x.status !== "unchanged") ||
    v.fields.some((x) => x.status !== "unchanged") ||
    v.methods.some((x) => x.status !== "unchanged");

  const changedFilteredValues = createMemo(() =>
    filteredValues().filter(isValueTouched),
  );

  const unchangedFilteredValues = createMemo(() =>
    filteredValues().filter((v) => !isValueTouched(v)),
  );

  const filteredDtos = createMemo(() => {
    const q = valueFilter().trim().toLowerCase();
    const list = parsed().dtos;
    if (!q) return list;
    return list.filter(
      (d) =>
        d.name.toLowerCase().includes(q) ||
        d.fields.some(
          (f) => f.name.toLowerCase().includes(q) || f.type.toLowerCase().includes(q),
        ),
    );
  });

  const filteredRejections = createMemo(() => {
    const q = valueFilter().trim().toLowerCase();
    const list = parsed().rejections;
    if (!q) return list;
    return list.filter((r) => r.name.toLowerCase().includes(q));
  });

  const lifecycleIncompleteReason = createMemo<string | null>(() => {
    const p = lifecycleSource();
    if (p.kind !== "entity") return null;
    if (p.transitionsPartial) {
      return "Symbolic exploration hit its path budget — nearly all transitions are covered, though rare edge cases may be omitted";
    }
    if (!isDiff() || !!props.fullContent) {
      const coveredCmds = new Set<string>();
      for (const tr of p.transitions) {
        for (const c of tr.commands) coveredCmds.add(c);
      }
      const unmapped = p.commands
        .filter((c) => c.emits.length > 0 && !coveredCmds.has(c.name))
        .map((c) => c.name);
      if (unmapped.length > 0) {
        return `Incomplete lifecycle — transitions not inferred for: ${unmapped.join(", ")}`;
      }
    }
    return null;
  });

  const focusCommandInGraph = (cmdName: string) => {
    setSelectedCmd(cmdName);
    const graphEl = document.getElementById("entity-lifecycle-graph");
    if (graphEl) {
      graphEl.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  };

  const scrollToCommand = (cmdName: string) => {
    setSelectedCmd(cmdName);
    const scrollNow = () => {
      const el = document.getElementById(`cmd-${cmdName}`);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
        return true;
      }
      return false;
    };
    if (!scrollNow() && props.onEnsureFullContext) {
      props.onEnsureFullContext();
      window.requestAnimationFrame(() => {
        window.requestAnimationFrame(() => {
          scrollNow();
        });
      });
    }
    setHoveredCmd(cmdName);
    window.setTimeout(() => {
      if (hoveredCmd() === cmdName) setHoveredCmd(null);
    }, 1800);
  };

  return (
    <div class="mx-auto max-w-[940px] space-y-6 px-6 py-5">
      {/* Minimal Header */}
      <div
        id={`sym-${parsed().name}`}
        class={`flex flex-wrap items-baseline justify-between gap-3 border-b border-[var(--vscode-border)] pb-3 transition-colors ${
          targetSymbol() === parsed().name
            ? "rounded border-l-2 border-l-[#0078d4] bg-[#0078d4]/[0.08] px-2.5 pt-2"
            : ""
        }`}
      >
        <div class="flex flex-wrap items-baseline gap-2.5 font-mono">
          <h2 class="text-[15px] font-semibold text-[var(--vscode-fg-bright)]">
            <SymbolText
              text={parsed().name}
              relPath={props.relPath}
              origin={symbolOrigin()}
            />
          </h2>
          <Show when={parsed().idType || fullParsed().idType}>
            {(id) => (
              <SymbolText
                text={id()}
                relPath={props.relPath}
                origin={symbolOrigin()}
                class="text-[11.5px] text-[#4ec9b0]/80"
              />
            )}
          </Show>
          <Show when={parsed().crateName || fullParsed().crateName}>
            {(crate) => (
              <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
                {crate()}
              </span>
            )}
          </Show>
        </div>

        <div class="flex items-center gap-2.5">
          <Show when={isDiff() && deltaBadges().length > 0}>
            <div class="flex items-center gap-2 font-mono text-[11px]">
              <For each={deltaBadges()}>
                {(b) => <span style={{ color: b.color }}>{b.text}</span>}
              </For>
            </div>
          </Show>
          <Show when={parsed().kind === "entity"}>
            <FlowJumpButton relPath={props.relPath} />
          </Show>
        </div>
      </div>

      {/* VALUES FILE VIEW */}
      <Show when={parsed().kind === "values"}>
        <div class="space-y-5">
          <Show when={parsed().values.length > 5 || parsed().rejections.length > 5}>
            <div class="relative max-w-xs">
              <Search class="pointer-events-none absolute top-1.5 left-2.5 h-3.5 w-3.5 text-[var(--vscode-fg-muted)]" />
              <input
                type="text"
                value={valueFilter()}
                onInput={(e) => setValueFilter(e.currentTarget.value)}
                placeholder="Filter values or rejections..."
                class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1 pr-2.5 pl-8 font-mono text-[11.5px] text-white outline-none focus:border-[var(--vscode-accent)]"
              />
            </div>
          </Show>

          <Show
            when={isDiff() && unchangedFilteredValues().length > 0 && valueFilter().trim().length === 0}
            fallback={
              <Show when={filteredValues().length > 0}>
                <section class="space-y-4">
                  <For each={filteredValues()}>
                    {(v) => (
                      <ValueDiffBlock
                        val={v}
                        relPath={props.relPath}
                        origin={symbolOrigin()}
                        highlighted={targetSymbol() === v.name}
                      />
                    )}
                  </For>
                </section>
              </Show>
            }
          >
            <Show when={changedFilteredValues().length > 0}>
              <section class="space-y-4">
                <For each={changedFilteredValues()}>
                  {(v) => (
                    <ValueDiffBlock
                      val={v}
                      relPath={props.relPath}
                      origin={symbolOrigin()}
                    />
                  )}
                </For>
              </section>
            </Show>

            <section class="space-y-3 border-t border-[var(--vscode-border)] pt-3">
              <button
                type="button"
                onClick={() => setShowUnchangedValues((v) => !v)}
                class="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)] hover:text-white"
              >
                <Show
                  when={showUnchangedValues()}
                  fallback={<ChevronRight class="h-3.5 w-3.5" />}
                >
                  <ChevronDown class="h-3.5 w-3.5" />
                </Show>
                <span>
                  Unchanged Values ({unchangedFilteredValues().length})
                </span>
              </button>
              <Show when={showUnchangedValues()}>
                <div class="space-y-4">
                  <For each={unchangedFilteredValues()}>
                    {(v) => (
                      <ValueDiffBlock
                        val={v}
                        relPath={props.relPath}
                        origin={symbolOrigin()}
                        highlighted={targetSymbol() === v.name}
                      />
                    )}
                  </For>
                </div>
              </Show>
            </section>
          </Show>

          <Show when={filteredDtos().length > 0}>
            <section class="space-y-2 border-t border-[var(--vscode-border)] pt-4">
              <button
                type="button"
                onClick={() => setDtosOpen((v) => !v)}
                class="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)] hover:text-white"
              >
                <Show
                  when={dtosOpen() || isDiff() || valueFilter().length > 0}
                  fallback={<ChevronRight class="h-3.5 w-3.5" />}
                >
                  <ChevronDown class="h-3.5 w-3.5" />
                </Show>
                <span>Data Transfer Objects ({filteredDtos().length})</span>
              </button>

              <Show when={dtosOpen() || isDiff() || valueFilter().length > 0}>
                <div class="space-y-1">
                  <For each={filteredDtos()}>
                    {(dto) => (
                      <div
                        id={`sym-${dto.name}`}
                        class={`scroll-mt-4 rounded transition-colors ${
                          targetSymbol() === dto.name
                            ? "border-l-2 border-[#0078d4] bg-[#0078d4]/[0.09] pl-1"
                            : ""
                        }`}
                      >
                        <EventRow
                          ev={{ ...dto, applyEffect: undefined }}
                          relPath={props.relPath}
                          origin={symbolOrigin()}
                        />
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </section>
          </Show>

          <Show when={filteredRejections().length > 0}>
            <section class="space-y-2 border-t border-[var(--vscode-border)] pt-4">
              <button
                type="button"
                onClick={() => setRejectionsOpen((v) => !v)}
                class="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)] hover:text-white"
              >
                <Show when={rejectionsOpen() || valueFilter().length > 0} fallback={<ChevronRight class="h-3.5 w-3.5" />}>
                  <ChevronDown class="h-3.5 w-3.5" />
                </Show>
                <span>Rejections ({filteredRejections().length})</span>
              </button>

              <Show when={rejectionsOpen() || valueFilter().length > 0}>
                <div class="divide-y divide-[var(--vscode-border)]/40 rounded border border-[var(--vscode-border)] bg-[#181818]">
                  <For each={filteredRejections()}>
                    {(r) => (
                      <div
                        id={`sym-${r.name}`}
                        class={`scroll-mt-4 px-3 py-1.5 font-mono text-[11.5px] transition-colors ${
                          targetSymbol() === r.name
                            ? "border-l-2 border-[#0078d4] bg-[#0078d4]/[0.1]"
                            : ""
                        }`}
                      >
                        <div class="flex flex-wrap items-baseline justify-between gap-2">
                          <SymbolText
                            text={r.name}
                            relPath={props.relPath}
                            origin={symbolOrigin()}
                            class="text-[#e2c08d]"
                          />
                          <Show when={r.meta.includes("fatal")}>
                            <span class="rounded bg-[#f85149]/15 px-1 text-[10px] text-[#ffa198]">
                              fatal
                            </span>
                          </Show>
                        </div>
                        <Show when={r.variants.length > 0}>
                          <div class="mt-0.5 flex flex-wrap gap-x-3 gap-y-0.5 pl-2 text-[11px] text-[var(--vscode-fg-muted)]">
                            <For each={r.variants}>
                              {(vr) => <span>{vr.split("=>")[0].trim()}</span>}
                            </For>
                          </div>
                        </Show>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </section>
          </Show>
        </div>
      </Show>

      {/* ENTITY FILE VIEW */}
      <Show when={parsed().kind === "entity"}>
        {/* 1. Lifecycle State-Transition Graph (always uses full base+diff context when available) */}
        <Show when={lifecycleSource().transitions.length > 0 || lifecycleSource().events.length > 0}>
          <section id="entity-lifecycle-graph" class="scroll-mt-4 space-y-2">
            <div class="flex items-center justify-between text-[11px] text-[var(--vscode-fg-muted)]">
              <div class="flex items-center gap-2">
                <span class="font-semibold uppercase tracking-wider">Lifecycle</span>
                <Show when={selectedCmd()}>
                  {(sc) => (
                    <button
                      type="button"
                      onClick={() => setSelectedCmd(null)}
                      class="inline-flex items-center gap-1 rounded border border-[#0078d4]/45 bg-[#0078d4]/15 px-1.5 py-[0.5px] font-mono text-[10px] text-[#79c0ff] hover:bg-[#0078d4]/25"
                      title="Clear highlighted command"
                    >
                      <span>{sc()}</span>
                      <span class="opacity-75">×</span>
                    </button>
                  )}
                </Show>
                <Show when={lifecycleIncompleteReason()}>
                  {(reason) => (
                    <span
                      class={
                        lifecycleSource().transitionsPartial
                          ? "rounded border border-[var(--vscode-border-strong)] bg-white/[0.03] px-1.5 py-[0.5px] font-mono text-[10px] font-normal text-[var(--vscode-fg-muted)]"
                          : "rounded border border-[#cca700]/30 bg-[#cca700]/10 px-1.5 py-[0.5px] font-mono text-[10px] font-normal text-[#e2c08d]/90"
                      }
                      title={reason()}
                    >
                      {lifecycleSource().transitionsPartial ? "may be partial" : "incomplete"}
                    </span>
                  )}
                </Show>
              </div>
              <div class="flex items-center gap-3 font-mono text-[10.5px]">
                <Show when={isDiff()}>
                  <span class="text-[#7ee787]">+ added</span>
                  <span class="text-[#ffa198]">- removed</span>
                </Show>
                <span class="flex items-center gap-1" title="Initial / emitted on create">
                  <span class="text-[#4ec9b0]">●</span>
                  <span>create</span>
                </span>
                <Show when={lifecycleSource().terminals.length > 0}>
                  <span>◎ terminal</span>
                </Show>
              </div>
            </div>
            <EntityTransitionGraph
              title={lifecycleSource().name}
              events={lifecycleSource().events}
              transitions={lifecycleSource().transitions}
              terminals={lifecycleSource().terminals}
              createSpec={lifecycleSource().createSpec}
              highlightedCommand={activeCmd()}
              onHoverCommand={setHoveredCmd}
              onSelectCommand={scrollToCommand}
            />
          </section>
        </Show>

        {/* 2. Data Fields (shown in full context in both Atlas and Review modes) */}
        <Show when={parsed().fields.length > 0}>
          <section class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Fields ({parsed().fields.length})
            </div>
            <DataFieldList
              fields={parsed().fields}
              relPath={props.relPath}
              origin={symbolOrigin()}
            />
          </section>
        </Show>

        {/* 2b. Snapshot Fields (if entity has a persisted snapshot struct) */}
        <Show when={parsed().snapshotFields.length > 0}>
          <section class="space-y-1.5">
            <div class="flex items-baseline gap-2 text-[11px] text-[var(--vscode-fg-muted)]">
              <span class="font-semibold uppercase tracking-wider">
                Snapshot ({parsed().snapshotFields.length})
              </span>
              <Show when={parsed().snapshotName}>
                {(sn) => <span class="font-mono text-[10.5px] text-[#4ec9b0]/80">{sn()}</span>}
              </Show>
            </div>
            <DataFieldList
              fields={parsed().snapshotFields}
              relPath={props.relPath}
              origin={symbolOrigin()}
            />
          </section>
        </Show>

        {/* 3. Events */}
        <Show when={parsed().events.length > 0}>
          <section class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Events ({parsed().events.length})
            </div>
            <div class="space-y-1">
              <For each={parsed().events}>
                {(ev) => (
                  <EventRow
                    ev={ev}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                )}
              </For>
            </div>
          </section>
        </Show>

        {/* 4. Creation (snapshot mode, or diff mode if present in hunk) */}
        <Show when={parsed().createSpec}>
          {(cr) => {
            const changedNeeds = () => {
              const order: Record<string, number> = { removed: 0, added: 1, modified: 2 };
              return cr()
                .needsFields.filter((f) => (f.status ?? "unchanged") !== "unchanged")
                .sort(
                  (a, b) =>
                    (order[a.status ?? "modified"] ?? 9) -
                    (order[b.status ?? "modified"] ?? 9),
                );
            };
            const unchangedNeeds = () =>
              cr().needsFields.filter((f) => (f.status ?? "unchanged") === "unchanged");
            const [showAllNeeds, setShowAllNeeds] = createSignal(false);

            const pairedEmits = createMemo(() => {
              const list = cr().emits;
              const out: {
                eventName: string;
                cond: string;
                status: "added" | "removed" | "modified" | "unchanged";
                payloadDiff: ParsedApplyAssignment[];
              }[] = [];
              const consumed = new Set<number>();

              const extractBraced = (payload: string): string[] => {
                const start = payload.indexOf("{");
                const end = payload.lastIndexOf("}");
                if (start === -1 || end <= start) return [];
                const inner = payload.slice(start + 1, end);
                const parts: string[] = [];
                let depth = 0;
                let s = 0;
                for (let k = 0; k < inner.length; k++) {
                  const ch = inner[k];
                  if (ch === "(" || ch === "<" || ch === "[" || ch === "{") depth++;
                  else if (ch === ")" || ch === ">" || ch === "]" || ch === "}") depth = Math.max(0, depth - 1);
                  else if (ch === "," && depth === 0) {
                    const part = inner.slice(s, k).trim();
                    if (part) parts.push(part);
                    s = k + 1;
                  }
                }
                const tail = inner.slice(s).trim();
                if (tail) parts.push(tail);
                return parts;
              };

              for (let i = 0; i < list.length; i++) {
                if (consumed.has(i)) continue;
                const em = list[i];
                const whenIdx = em.payload.indexOf("when ");
                const cond = whenIdx !== -1 ? em.payload.slice(whenIdx).trim() : "";
                if (em.status === "removed") {
                  const pairIdx = list.findIndex(
                    (o, j) =>
                      j > i &&
                      !consumed.has(j) &&
                      o.status === "added" &&
                      o.eventName === em.eventName,
                  );
                  if (pairIdx !== -1) {
                    consumed.add(pairIdx);
                    const pe = list[pairIdx];
                    const pw = pe.payload.indexOf("when ");
                    const oldParts = extractBraced(em.payload);
                    const newParts = extractBraced(pe.payload);
                    const oldSet = new Set(oldParts);
                    const newSet = new Set(newParts);
                    const payloadDiff: ParsedApplyAssignment[] = [
                      ...oldParts
                        .filter((t) => !newSet.has(t))
                        .map((text) => ({ text, status: "removed" as const })),
                      ...newParts
                        .filter((t) => !oldSet.has(t))
                        .map((text) => ({ text, status: "added" as const })),
                    ];
                    out.push({
                      eventName: pe.eventName,
                      cond: pw !== -1 ? pe.payload.slice(pw).trim() : "",
                      status: "modified",
                      payloadDiff,
                    });
                    continue;
                  }
                }
                out.push({ eventName: em.eventName, cond, status: em.status, payloadDiff: [] });
              }
              return out;
            });

            return (
              <section id="cmd-create" class="space-y-2 scroll-mt-4">
                <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                  Create
                </div>
                <div
                  id={`sym-${cr().name}`}
                  onMouseEnter={() => setHoveredCmd("create")}
                  onMouseLeave={() => setHoveredCmd(null)}
                  onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
                    if (window.getSelection()?.toString()) return;
                    if ((e.target as HTMLElement | null)?.closest("button, a, input")) return;
                    focusCommandInGraph("create");
                  }}
                  class={`cursor-pointer scroll-mt-4 border-l-2 py-1.5 pl-3 transition-colors ${
                    targetSymbol() === cr().name
                      ? "border-[#0078d4] bg-[#0078d4]/[0.08]"
                      : activeCmd() === "create"
                        ? "border-[#4ec9b0] bg-[#4ec9b0]/[0.07]"
                        : "border-[#4ec9b0]/60"
                  }`}
                >
                  <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="font-mono text-[12.5px] font-semibold text-[#4ec9b0]">
                      <SymbolText
                        text={cr().name}
                        relPath={props.relPath}
                        origin={symbolOrigin()}
                      />
                    </div>
                    <Show when={unchangedNeeds().length > 0}>
                      <button
                        type="button"
                        onClick={() => setShowAllNeeds((v) => !v)}
                        class="inline-flex items-center gap-1 rounded px-1.5 py-[1px] font-mono text-[10.5px] text-[var(--vscode-fg-subtle)] transition hover:bg-white/[0.06] hover:text-[var(--vscode-fg)]"
                      >
                        <Show when={showAllNeeds()} fallback={<ChevronRight class="h-3 w-3" />}>
                          <ChevronDown class="h-3 w-3" />
                        </Show>
                        <span>
                          {showAllNeeds()
                            ? "hide inputs"
                            : changedNeeds().length > 0
                              ? `${unchangedNeeds().length} unchanged inputs`
                              : `${unchangedNeeds().length} inputs`}
                        </span>
                      </button>
                    </Show>
                  </div>

                  <div class="mt-1.5 space-y-2 text-[12px]">
                    <Show when={changedNeeds().length > 0 || showAllNeeds()}>
                      <div class="grid grid-cols-[92px_1fr] items-start gap-2">
                        <span class="pt-1 font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
                          needs
                        </span>
                        <div class="space-y-1">
                          <Show when={changedNeeds().length > 0}>
                            <div class="space-y-0.5">
                              <For each={changedNeeds()}>
                                {(f) => (
                                  <EventFieldRow
                                    field={f}
                                    relPath={props.relPath}
                                    origin={symbolOrigin()}
                                  />
                                )}
                              </For>
                            </div>
                          </Show>
                          <Show when={showAllNeeds() && unchangedNeeds().length > 0}>
                            <div
                              class={`grid gap-x-5 gap-y-0.5 sm:grid-cols-2 ${
                                changedNeeds().length > 0
                                  ? "border-t border-[var(--vscode-border)]/45 pt-1.5"
                                  : ""
                              }`}
                            >
                              <For each={unchangedNeeds()}>
                                {(f) => (
                                  <EventFieldRow
                                    field={f}
                                    relPath={props.relPath}
                                    origin={symbolOrigin()}
                                  />
                                )}
                              </For>
                            </div>
                          </Show>
                        </div>
                      </div>
                    </Show>

                    <Show when={cr().guards.length > 0}>
                      <div class="grid grid-cols-[92px_1fr] items-start gap-2">
                        <span class="pt-1 font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
                          guards
                        </span>
                        <div class="space-y-1">
                          <For each={cr().guards}>
                            {(g) => (
                              <GuardRow
                                guard={g}
                                relPath={props.relPath}
                                origin={symbolOrigin()}
                              />
                            )}
                          </For>
                        </div>
                      </div>
                    </Show>

                    <Show when={pairedEmits().length > 0}>
                      <div class="grid grid-cols-[92px_1fr] items-start gap-2">
                        <span class="pt-0.5 font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
                          emits
                        </span>
                        <div class="space-y-1.5">
                          <div class="flex flex-wrap gap-1.5 font-mono text-[11.5px]">
                            <For each={pairedEmits()}>
                              {(em) => (
                                <span
                                  class={`inline-flex items-baseline gap-1.5 rounded-[3px] border px-1.5 py-[1px] ${
                                    em.status === "added"
                                      ? "border-[#3fb950]/50 bg-[#2ea043]/10 text-[#7ee787]"
                                      : em.status === "removed"
                                        ? "border-[#f85149]/50 bg-[#f85149]/10 text-[#ffa198] line-through"
                                        : em.status === "modified"
                                          ? "border-[#cca700]/50 bg-[#cca700]/10 text-[#e2c08d]"
                                          : "border-[var(--vscode-border-strong)] bg-[#181818] text-[#4ec9b0]"
                                  }`}
                                  title={em.cond || undefined}
                                >
                                  <span>
                                    {em.status === "added"
                                      ? `+ ${em.eventName}`
                                      : em.status === "removed"
                                        ? `- ${em.eventName}`
                                        : em.status === "modified"
                                          ? `~ ${em.eventName}`
                                          : em.eventName}
                                  </span>
                                  <Show when={em.cond}>
                                    <span class="text-[10px] text-[var(--vscode-fg-muted)]">
                                      {em.cond}
                                    </span>
                                  </Show>
                                </span>
                              )}
                            </For>
                          </div>

                          <For each={pairedEmits().filter((em) => em.payloadDiff.length > 0)}>
                            {(em) => (
                              <div class="space-y-0.5">
                                <For each={em.payloadDiff}>
                                  {(item) => (
                                    <ApplyAssignmentRow
                                      item={item}
                                      relPath={props.relPath}
                                      origin={symbolOrigin()}
                                    />
                                  )}
                                </For>
                              </div>
                            )}
                          </For>
                        </div>
                      </div>
                    </Show>
                  </div>
                </div>
              </section>
            );
          }}
        </Show>

        {/* 5. Commands */}
        <Show when={parsed().commands.length > 0}>
          <section class="space-y-2.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Commands ({parsed().commands.length})
            </div>
            <div class="space-y-4">
              <For each={parsed().commands}>
                {(cmd) => (
                  <CommandBlock
                    cmd={cmd}
                    highlighted={activeCmd() === cmd.name}
                    onHover={setHoveredCmd}
                    onFocusInGraph={focusCommandInGraph}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                )}
              </For>
            </div>
          </section>
        </Show>

        {/* 6. Assertions (if present) */}
        <Show when={parsed().assertions.length > 0}>
          <section class="space-y-2.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Assertions ({parsed().assertions.length})
            </div>
            <div class="space-y-3">
              <For each={parsed().assertions}>
                {(cmd) => (
                  <CommandBlock
                    cmd={cmd}
                    highlighted={false}
                    onHover={() => undefined}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                )}
              </For>
            </div>
          </section>
        </Show>

        {/* 7. Functions / Queries */}
        <Show when={parsed().functions.length > 0}>
          <section class="space-y-1.5">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              Functions ({parsed().functions.length})
            </div>
            <div class="space-y-1.5">
              <For each={parsed().functions}>
                {(fn) => (
                  <FunctionRow
                    fn={fn}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                )}
              </For>
            </div>
          </section>
        </Show>
      </Show>
    </div>
  );
}
