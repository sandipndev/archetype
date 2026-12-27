import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { useLocation } from "@tanstack/solid-router";
import { ChevronDown, ChevronRight, Search } from "@/components/icons";
import {
  diffTokens,
  parseEntitySpec,
  shortVariantName,
  type ParsedCommandDiff,
  type ParsedDataField,
  type ParsedEventItem,
  type ParsedFunctionDiff,
  type ParsedGuardItem,
  type ParsedValueDiff,
  type ParseMode,
} from "@/lib/entity-diff-parser";
import { EntityTransitionGraph } from "./EntityTransitionGraph";
import { SymbolText } from "./SymbolText";
import type { SymbolOrigin } from "@/lib/workbench";

interface EntityVisualDiffProps {
  relPath: string;
  content: string;
  mode: ParseMode;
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

function EventRow(props: {
  ev: ParsedEventItem;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const [expanded, setExpanded] = createSignal(props.ev.status !== "unchanged");
  const hasManyFields = () => props.ev.fields.length > 3;

  return (
    <div
      class={`rounded-[3px] px-2.5 py-1.5 font-mono text-[12px] ${
        props.ev.status === "added"
          ? "border-l-2 border-[#3fb950] bg-[#2ea043]/10"
          : props.ev.status === "removed"
            ? "border-l-2 border-[#f85149] bg-[#f85149]/10"
            : "border-l-2 border-transparent hover:bg-white/[0.02]"
      }`}
    >
      <div class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
        <span
          class={
            props.ev.status === "added"
              ? "font-medium text-[#7ee787]"
              : props.ev.status === "removed"
                ? "font-medium text-[#ffa198] line-through"
                : "text-[#4ec9b0]"
          }
        >
          {props.ev.status === "added"
            ? `+ ${props.ev.name}`
            : props.ev.status === "removed"
              ? `- ${props.ev.name}`
              : props.ev.name}
        </span>

        <Show when={props.ev.fields.length > 0}>
          <Show
            when={!hasManyFields() || expanded()}
            fallback={
              <button
                type="button"
                onClick={() => setExpanded(true)}
                class="text-[11px] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg)]"
              >
                {`{ ${props.ev.fields.length} fields }`}
              </button>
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
            <Show when={hasManyFields()}>
              <button
                type="button"
                onClick={() => setExpanded(false)}
                class="text-[10.5px] text-[var(--vscode-fg-subtle)] hover:text-[var(--vscode-fg)]"
              >
                collapse
              </button>
            </Show>
          </Show>
        </Show>
      </div>

      {/* Inline hydration effect (shown when short or expanded) */}
      <Show when={props.ev.applyEffect && (props.ev.applyEffect.length <= 95 || expanded())}>
        <div class="mt-0.5 pl-2 text-[11px] text-[var(--vscode-fg-subtle)]">
          <span class="mr-1.5 text-[#c586c0]/80">apply</span>
          <SymbolText
            text={props.ev.applyEffect!}
            relPath={props.relPath}
            origin={props.origin}
            class="text-[var(--vscode-fg-muted)]"
          />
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
                text={props.guard.condition}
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
                oldText={oldCond()}
                newText={props.guard.condition}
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
      class={`border-l-2 py-2 pl-3 transition-colors ${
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
      <div class="flex flex-wrap items-baseline gap-2 font-mono text-[12.5px]">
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
            props.cmd.status === "removed"
              ? "text-[#ffa198] line-through"
              : props.cmd.oldName || props.cmd.status === "added"
                ? "text-[#7ee787]"
                : "text-[#dcdcaa]"
          }`}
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

function FunctionRow(props: {
  fn: ParsedFunctionDiff;
  relPath: string;
  origin: SymbolOrigin;
}) {
  const [bodyOpen, setBodyOpen] = createSignal(false);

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
        <Show when={props.fn.kind && props.fn.kind !== "fn"}>
          <span
            class={`rounded px-1 text-[10px] ${
              props.fn.kind === "ctor"
                ? "bg-[#4ec9b0]/15 text-[#4ec9b0]"
                : props.fn.kind === "cmd"
                  ? "bg-[#cca700]/15 text-[#e2c08d]"
                  : props.fn.kind === "assert"
                    ? "bg-[#f85149]/15 text-[#ffa198]"
                    : "bg-[#c586c0]/15 text-[#c586c0]"
            }`}
          >
            {props.fn.kind === "ctor" ? "factory" : props.fn.kind}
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
          <SymbolText text={props.fn.signature} relPath={props.relPath} origin={props.origin} />
        </span>
      </div>
      <Show when={props.fn.body}>
        <div class="mt-0.5 pl-2 text-[11.5px] text-[var(--vscode-fg-muted)]">
          <Show
            when={props.fn.oldBody}
            fallback={
              <span
                class={
                  props.fn.status === "added"
                    ? "text-[#7ee787]/90"
                    : props.fn.status === "removed"
                      ? "text-[#ffa198]/90 line-through"
                      : "text-[var(--vscode-fg)]"
                }
              >
                ={" "}
                <SymbolText text={props.fn.body} relPath={props.relPath} origin={props.origin} />
              </span>
            }
          >
            {(oldB) => (
              <>
                <span class="mr-1 opacity-60">=</span>
                <InlineTokenDiff
                  oldText={oldB()}
                  newText={props.fn.body}
                  relPath={props.relPath}
                  origin={props.origin}
                />
              </>
            )}
          </Show>
        </div>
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
            <div class="mt-1 overflow-x-auto rounded border border-[var(--vscode-border)] bg-[#181818] py-1.5 text-[11px] leading-[1.5]">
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
              (<SymbolText text={wt()} relPath={props.relPath} origin={props.origin} class="text-[#4ec9b0]/90" />)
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
  const locationHash = useLocation({ select: (loc) => loc.hash });
  const targetSymbol = createMemo(() => {
    const raw = locationHash() || "";
    return decodeURIComponent(raw.replace(/^#/, "")).trim();
  });

  const [hoveredCmd, setHoveredCmd] = createSignal<string | null>(null);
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
      window.requestAnimationFrame(() => {
        const el = document.getElementById(`sym-${sym}`);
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
    const cmdChanged = p.commands.filter((c) => c.status !== "unchanged").length;
    const fnChanged = p.functions.filter((f) => f.status !== "unchanged").length;

    if (evAdded > 0) out.push({ text: `+${evAdded} event`, color: "#7ee787" });
    if (evRemoved > 0) out.push({ text: `-${evRemoved} event`, color: "#ffa198" });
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
    const p = parsed();
    if (p.kind !== "entity") return null;
    if (p.transitionsPartial) {
      return "Symbolic exploration hit its path budget — nearly all transitions are covered, though rare edge cases may be omitted";
    }
    if (!isDiff()) {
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

  const scrollToCommand = (cmdName: string) => {
    const el = document.getElementById(`cmd-${cmdName}`);
    if (el) el.scrollIntoView({ behavior: "smooth", block: "center" });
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
          <Show when={parsed().idType}>
            {(id) => (
              <SymbolText
                text={id()}
                relPath={props.relPath}
                origin={symbolOrigin()}
                class="text-[11.5px] text-[#4ec9b0]/80"
              />
            )}
          </Show>
          <Show when={parsed().crateName}>
            {(crate) => (
              <span class="text-[11.5px] text-[var(--vscode-fg-muted)]">
                {crate()}
              </span>
            )}
          </Show>
        </div>

        <Show when={isDiff() && deltaBadges().length > 0}>
          <div class="flex items-center gap-2 font-mono text-[11px]">
            <For each={deltaBadges()}>
              {(b) => <span style={{ color: b.color }}>{b.text}</span>}
            </For>
          </div>
        </Show>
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
                <span>DTOs ({filteredDtos().length})</span>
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
        {/* 1. Lifecycle State-Transition Graph */}
        <Show when={parsed().transitions.length > 0 || parsed().events.length > 0}>
          <section class="space-y-2">
            <div class="flex items-center justify-between text-[11px] text-[var(--vscode-fg-muted)]">
              <div class="flex items-center gap-2">
                <span class="font-semibold uppercase tracking-wider">Lifecycle</span>
                <Show when={lifecycleIncompleteReason()}>
                  {(reason) => (
                    <span
                      class={
                        parsed().transitionsPartial
                          ? "rounded border border-[var(--vscode-border-strong)] bg-white/[0.03] px-1.5 py-[0.5px] font-mono text-[10px] font-normal text-[var(--vscode-fg-muted)]"
                          : "rounded border border-[#cca700]/30 bg-[#cca700]/10 px-1.5 py-[0.5px] font-mono text-[10px] font-normal text-[#e2c08d]/90"
                      }
                      title={reason()}
                    >
                      {parsed().transitionsPartial ? "may be partial" : "incomplete"}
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
                <Show when={parsed().terminals.length > 0}>
                  <span>◎ terminal</span>
                </Show>
              </div>
            </div>
            <EntityTransitionGraph
              title={parsed().name}
              events={parsed().events}
              transitions={parsed().transitions}
              terminals={parsed().terminals}
              createSpec={parsed().createSpec}
              highlightedCommand={hoveredCmd()}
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
          {(cr) => (
            <section id="cmd-create" class="space-y-2 scroll-mt-4">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
                Create
              </div>
                <div
                  id={`sym-${cr().name}`}
                  onMouseEnter={() => setHoveredCmd("create")}
                  onMouseLeave={() => setHoveredCmd(null)}
                  class={`scroll-mt-4 border-l-2 py-1.5 pl-3 transition-colors ${
                    targetSymbol() === cr().name
                      ? "border-[#0078d4] bg-[#0078d4]/[0.08]"
                      : hoveredCmd() === "create"
                        ? "border-[#4ec9b0] bg-[#4ec9b0]/[0.07]"
                        : "border-[#4ec9b0]/60"
                  }`}
                >
                <div class="font-mono text-[12.5px] font-semibold text-[#4ec9b0]">
                  <SymbolText
                    text={cr().name}
                    relPath={props.relPath}
                    origin={symbolOrigin()}
                  />
                </div>
                <div class="mt-1.5 space-y-1.5 text-[12px]">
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
                  <Show when={cr().emits.length > 0}>
                    <div class="grid grid-cols-[92px_1fr] items-baseline gap-2">
                      <span class="font-mono text-[11px] text-[var(--vscode-fg-subtle)]">
                        emits
                      </span>
                      <div class="flex flex-wrap gap-1.5 font-mono text-[11.5px]">
                        <For each={cr().emits}>
                          {(em) => {
                            const whenIdx = em.payload.indexOf("when ");
                            const cond = whenIdx !== -1 ? em.payload.slice(whenIdx).trim() : "";
                            return (
                              <span
                                class="inline-flex items-baseline gap-1.5 rounded-[3px] border border-[var(--vscode-border-strong)] bg-[#181818] px-1.5 py-[1px] text-[#4ec9b0]"
                                title={cond || undefined}
                              >
                                <span>{em.eventName}</span>
                                <Show when={cond}>
                                  <span class="text-[10px] text-[var(--vscode-fg-muted)]">
                                    {cond}
                                  </span>
                                </Show>
                              </span>
                            );
                          }}
                        </For>
                      </div>
                    </div>
                  </Show>
                </div>
              </div>
            </section>
          )}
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
                    highlighted={hoveredCmd() === cmd.name}
                    onHover={setHoveredCmd}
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

        {/* 7. Diff-only State/Apply/Create deltas */}
        <Show
          when={
            isDiff() &&
            (parsed().changedRawFields.length > 0 ||
              parsed().apply.length > 0 ||
              parsed().changedCreateLines.length > 0)
          }
        >
          <section class="space-y-2">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-[var(--vscode-fg-muted)]">
              State &amp; Creation
            </div>
            <div class="overflow-x-auto rounded border border-[var(--vscode-border)] bg-[#181818] py-1.5 font-mono text-[11.5px] leading-[1.5]">
              <For
                each={[
                  ...parsed().changedRawFields,
                  ...parsed().apply,
                  ...parsed().changedCreateLines,
                ]}
              >
                {(ln) => (
                  <div
                    class={`whitespace-pre px-3 ${
                      ln.op === "+"
                        ? "bg-[#2ea043]/15 text-[#7ee787]"
                        : "bg-[#f85149]/15 text-[#ffa198]"
                    }`}
                  >
                    {ln.op}{" "}
                    <SymbolText
                      text={ln.text.trimStart()}
                      relPath={props.relPath}
                      origin={symbolOrigin()}
                    />
                  </div>
                )}
              </For>
            </div>
          </section>
        </Show>

        {/* 8. Functions / Queries */}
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
