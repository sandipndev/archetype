import { For, Show, createMemo, createSignal } from "solid-js";
import { Check, Copy, Menu, Moon, Sun, X } from "lucide-solid";
import { formatEmittedFields, formatFieldChanges } from "./atlasIndex";
import {
  ArchetypeRawLine,
  FnSignature,
  GithubSourceLink,
  HighlightedSpans,
  SourceCodeViewer,
  SourceDiffViewer,
  summarizeCommandTransitions,
  summarizeMethodRules,
} from "./CodeWidgets";
import {
  formatRustCode,
  formatSql,
  normalizeRustSpacing,
  tokenizeRust,
  tokenizeSql,
} from "./formatCode";
import { computeLineDiff } from "./lcsDiff";
import { SourceMapIndex } from "./sourceLinks";
import {
  type ChangeKind,
  type DomainAtlas,
  type DomainDiff,
  type EffectModel,
  type EntityCaller,
  type EntityMethodModel,
  type EntityModel,
  type EntityPublicEvent,
  type EntityQueryModel,
  type EntrypointModel,
  type EventTransition,
  type EventVariantModel,
  type FieldModel,
  type GuardRule,
  type IdempotencyRule,
  type LedgerPostingEntry,
  type LedgerTemplateModel,
  type ParamModel,
  type ProcessPlanModel,
  type RepoCustomFnModel,
  type ServiceCallStep,
  type ServiceMethodModel,
  type ServiceModel,
  type SqlTableModel,
  type UiPayload,
  type ValueMethodModel,
  type ValueObjectModel,
  type VelocityLimitModel,
  visStr,
} from "./types";

function RustInline(props: { code: string }) {
  const spans = createMemo(() => tokenizeRust(normalizeRustSpacing(props.code)));
  return (
    <span class="mono">
      <HighlightedSpans spans={spans()} />
    </span>
  );
}

function RustBlock(props: { code: string; bg?: string }) {
  const spans = createMemo(() => tokenizeRust(formatRustCode(props.code)));
  return (
    <pre class="code-pre" style={{ background: props.bg }}>
      <HighlightedSpans spans={spans()} />
    </pre>
  );
}

function FormattedCodeDiff(props: {
  before: string;
  after: string;
  lang: "rust" | "sql";
}) {
  const ops = createMemo(() => {
    const b = props.lang === "sql" ? formatSql(props.before) : formatRustCode(props.before);
    const a = props.lang === "sql" ? formatSql(props.after) : formatRustCode(props.after);
    return computeLineDiff(b, a);
  });

  return (
    <div class="code-viewer">
      <div class="code-viewer-scroll is-wrapped">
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
              <div class="code-row" style={{ background: bg }}>
                <span
                  class="code-sign border-r"
                  style={{ background: gutterBg, color: signColor }}
                >
                  {sign}
                </span>
                <span class="code-text">
                  <HighlightedSpans spans={spans} />
                </span>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}

function ChangeBadge(props: { kind: ChangeKind; label?: string }) {
  const style = () => {
    if (props.kind === "added") {
      return { sym: "+", bg: "var(--add-badge-bg)", fg: "var(--add-badge-fg)" };
    }
    if (props.kind === "removed") {
      return { sym: "−", bg: "var(--del-badge-bg)", fg: "var(--del-badge-fg)" };
    }
    return { sym: "~", bg: "var(--mod-badge-bg)", fg: "var(--mod-badge-fg)" };
  };
  return (
    <span
      class="inline-flex items-center justify-center px-1.5 py-0.5 rounded mono text-[10.5px] font-bold shrink-0"
      style={{ background: style().bg, color: style().fg }}
    >
      {props.label ?? style().sym}
    </span>
  );
}

function deepEq(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

interface ChangedEntityEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: EntityModel | null;
  after: EntityModel | null;
}

interface ChangedValueEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: ValueObjectModel | null;
  after: ValueObjectModel | null;
}

interface ChangedServiceEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: ServiceModel | null;
  after: ServiceModel | null;
}

interface ChangedEffectEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: EffectModel | null;
  after: EffectModel | null;
}

interface ChangedEntrypointEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: EntrypointModel | null;
  after: EntrypointModel | null;
}

interface ChangedPlanEntry {
  kind: ChangeKind;
  name: string;
  before: ProcessPlanModel | null;
  after: ProcessPlanModel | null;
}

interface ChangedLedgerTplEntry {
  kind: ChangeKind;
  crateName: string;
  code: string;
  key: string;
  before: LedgerTemplateModel | null;
  after: LedgerTemplateModel | null;
}

interface ChangedVelocityEntry {
  kind: ChangeKind;
  crateName: string;
  name: string;
  key: string;
  before: VelocityLimitModel | null;
  after: VelocityLimitModel | null;
}

interface ChangedTableEntry {
  kind: ChangeKind;
  name: string;
  before: SqlTableModel | null;
  after: SqlTableModel | null;
}

function parseEntityOrValueKey(nodeId: string): { crateName: string; name: string } | null {
  const colon = nodeId.indexOf(":");
  if (colon === -1) return null;
  const rest = nodeId.slice(colon + 1);
  const parts = rest.split("::");
  if (parts.length < 2) return null;
  return { crateName: parts[0], name: parts[1] };
}

function computeChangedEntries(
  diff: DomainDiff,
  base: DomainAtlas,
  head: DomainAtlas,
) {
  const entMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.entities) {
    const parsed = parseEntityOrValueKey(item.node_id);
    if (!parsed) continue;
    const key = `${parsed.crateName}::${parsed.name}`;
    const isWhole = item.node_id === `entity:${key}`;
    const prev = entMap.get(key);
    if (!prev) {
      entMap.set(key, {
        crateName: parsed.crateName,
        name: parsed.name,
        kind: isWhole ? item.kind : "modified",
      });
    } else if (isWhole) {
      prev.kind = item.kind;
    }
  }

  const entities: ChangedEntityEntry[] = Array.from(entMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.entities[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.entities[info.name] ?? null),
    }));

  const valMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.values ?? []) {
    const parsed = parseEntityOrValueKey(item.node_id);
    if (!parsed) continue;
    const key = `${parsed.crateName}::${parsed.name}`;
    const isWhole = item.node_id === `value:${key}`;
    const prev = valMap.get(key);
    if (!prev) {
      valMap.set(key, {
        crateName: parsed.crateName,
        name: parsed.name,
        kind: isWhole ? item.kind : "modified",
      });
    } else if (isWhole) {
      prev.kind = item.kind;
    }
  }

  const values: ChangedValueEntry[] = Array.from(valMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.values?.[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.values?.[info.name] ?? null),
    }));

  const svcMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.services ?? []) {
    const parsed = parseEntityOrValueKey(item.node_id);
    if (!parsed) continue;
    const key = `${parsed.crateName}::${parsed.name}`;
    const isWhole = item.node_id === `service:${key}`;
    const prev = svcMap.get(key);
    if (!prev) {
      svcMap.set(key, {
        crateName: parsed.crateName,
        name: parsed.name,
        kind: isWhole ? item.kind : "modified",
      });
    } else if (isWhole) {
      prev.kind = item.kind;
    }
  }

  const services: ChangedServiceEntry[] = Array.from(svcMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.services?.[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.services?.[info.name] ?? null),
    }));

  const effMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.effects ?? []) {
    const parsed = parseEntityOrValueKey(item.node_id);
    if (!parsed) continue;
    const key = `${parsed.crateName}::${parsed.name}`;
    const isWhole = item.node_id === `effect:${key}`;
    const prev = effMap.get(key);
    if (!prev) {
      effMap.set(key, {
        crateName: parsed.crateName,
        name: parsed.name,
        kind: isWhole ? item.kind : "modified",
      });
    } else if (isWhole) {
      prev.kind = item.kind;
    }
  }

  const effects: ChangedEffectEntry[] = Array.from(effMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.effects?.[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.effects?.[info.name] ?? null),
    }));

  const epMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.entrypoints ?? []) {
    const parsed = parseEntityOrValueKey(item.node_id);
    if (!parsed) continue;
    const key = `${parsed.crateName}::${parsed.name}`;
    epMap.set(key, {
      crateName: parsed.crateName,
      name: parsed.name,
      kind: item.kind,
    });
  }

  const entrypoints: ChangedEntrypointEntry[] = Array.from(epMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.entrypoints?.[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.entrypoints?.[info.name] ?? null),
    }));

  const planMap = new Map<string, ChangeKind>();
  for (const item of diff.plans ?? []) {
    if (item.node_id.startsWith("plan::")) {
      const pname = item.node_id.slice("plan::".length);
      planMap.set(pname, item.kind);
    }
  }

  const plans: ChangedPlanEntry[] = Array.from(planMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([name, kind]) => ({
      kind,
      name,
      before: kind === "added" ? null : (base.plans?.[name] ?? null),
      after: kind === "removed" ? null : (head.plans?.[name] ?? null),
    }));

  const ledgerTplMap = new Map<string, { crateName: string; code: string; kind: ChangeKind }>();
  const velocityMap = new Map<string, { crateName: string; name: string; kind: ChangeKind }>();
  for (const item of diff.ledger ?? []) {
    if (item.node_id.startsWith("ledger_tpl:")) {
      const parsed = parseEntityOrValueKey(item.node_id);
      if (parsed) {
        const key = `${parsed.crateName}::${parsed.name}`;
        ledgerTplMap.set(key, { crateName: parsed.crateName, code: parsed.name, kind: item.kind });
      }
    } else if (item.node_id.startsWith("velocity:")) {
      const parsed = parseEntityOrValueKey(item.node_id);
      if (parsed) {
        const key = `${parsed.crateName}::${parsed.name}`;
        velocityMap.set(key, { crateName: parsed.crateName, name: parsed.name, kind: item.kind });
      }
    }
  }

  const ledgerTemplates: ChangedLedgerTplEntry[] = Array.from(ledgerTplMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      code: info.code,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.ledger_templates?.[info.code] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.ledger_templates?.[info.code] ?? null),
    }));

  const velocityLimits: ChangedVelocityEntry[] = Array.from(velocityMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, info]) => ({
      kind: info.kind,
      crateName: info.crateName,
      name: info.name,
      key,
      before:
        info.kind === "added"
          ? null
          : (base.crates[info.crateName]?.velocity_limits?.[info.name] ?? null),
      after:
        info.kind === "removed"
          ? null
          : (head.crates[info.crateName]?.velocity_limits?.[info.name] ?? null),
    }));

  const tblMap = new Map<string, ChangeKind>();
  for (const item of diff.migrations ?? []) {
    if (item.node_id.startsWith("table::")) {
      const tname = item.node_id.slice("table::".length);
      tblMap.set(tname, item.kind);
    }
  }

  const tables: ChangedTableEntry[] = Array.from(tblMap.entries())
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([name, kind]) => ({
      kind,
      name,
      before: kind === "added" ? null : (base.migrations?.tables?.[name] ?? null),
      after: kind === "removed" ? null : (head.migrations?.tables?.[name] ?? null),
    }));

  return {
    entities,
    values,
    services,
    effects,
    entrypoints,
    plans,
    ledgerTemplates,
    velocityLimits,
    tables,
  };
}

function keyGuard(g: GuardRule): string {
  return `${g.is_fault ? "fault" : "reject"}|${g.rejection}|${g.condition}|${g.via_helper ?? ""}`;
}
function keyIdem(i: IdempotencyRule): string {
  return `${i.already_applied}|${i.resets_on ?? ""}|${i.snapshot ?? ""}`;
}
function keyCaller(c: EntityCaller): string {
  return `${c.caller_crate}|${c.caller_kind}|${c.caller_name}|${c.method}`;
}
function keyPub(p: EntityPublicEvent): string {
  return `${p.source_event}|${p.guard ?? ""}|${p.target_event}|${p.channel}`;
}
function keyTransition(t: EventTransition): string {
  return `${t.from}->${t.to}|${t.via}|${t.condition ?? ""}`;
}

export function DiffIde(props: {
  payload: UiPayload;
  baseAtlas: DomainAtlas;
  headAtlas: DomainAtlas;
  diff: DomainDiff;
  dark: () => boolean;
  onToggleDark: () => void;
}) {
  const headSm = createMemo(() => new SourceMapIndex(props.payload.sourcemap));
  const baseSm = createMemo(() => new SourceMapIndex(props.payload.base_sourcemap));
  const changed = createMemo(() =>
    computeChangedEntries(props.diff, props.baseAtlas, props.headAtlas),
  );

  const [tab, setTab] = createSignal<"diff" | "raw">("diff");
  const [selectedId, setSelectedId] = createSignal<string>("all");
  const [showUnchanged, setShowUnchanged] = createSignal(false);
  const [mobileMenuOpen, setMobileMenuOpen] = createSignal(false);
  const [copied, setCopied] = createSignal(false);

  const totalChanged = createMemo(
    () =>
      changed().entities.length +
      changed().services.length +
      changed().effects.length +
      changed().entrypoints.length +
      changed().plans.length +
      changed().ledgerTemplates.length +
      changed().velocityLimits.length +
      changed().values.length +
      changed().tables.length,
  );

  function ParamsList(p: { params: ParamModel[] }) {
    return (
      <For each={p.params}>
        {(param, i) => (
          <>
            <Show when={i() > 0}>, </Show>
            <span class="font-medium">{param.name}</span>
            <Show when={param.ty}>
              : <span class="text-[var(--muted-foreground)]">{normalizeRustSpacing(param.ty)}</span>
            </Show>
          </>
        )}
      </For>
    );
  }

  const copyRaw = async () => {
    try {
      await navigator.clipboard.writeText(props.payload.raw_text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = props.payload.raw_text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
    }
    setCopied(true);
    setTimeout(() => setCopied(false), 1800);
  };

  // ── Diff State Machine SVG ──────────────────────────────────────────────
  function LifecycleDiffGraph(p: { before: EntityModel | null; after: EntityModel | null }) {
    const graph = createMemo(() => {
      const bEvs = new Set((p.before?.events ?? []).map((e) => e.name));
      const aEvs = new Set((p.after?.events ?? []).map((e) => e.name));
      const allNames: string[] = [];
      for (const e of p.after?.events ?? []) if (!allNames.includes(e.name)) allNames.push(e.name);
      for (const e of p.before?.events ?? []) if (!allNames.includes(e.name)) allNames.push(e.name);

      const nodeKind = new Map<string, "added" | "removed" | "same">();
      for (const n of allNames) {
        if (!bEvs.has(n)) nodeKind.set(n, "added");
        else if (!aEvs.has(n)) nodeKind.set(n, "removed");
        else nodeKind.set(n, "same");
      }

      const bTrans = new Set((p.before?.event_order ?? []).map(keyTransition));
      const aTrans = new Set((p.after?.event_order ?? []).map(keyTransition));

      const rawTransitions: Array<{ tr: EventTransition; status: "added" | "removed" | "same" }> =
        [];
      for (const tr of p.after?.event_order ?? []) {
        rawTransitions.push({ tr, status: bTrans.has(keyTransition(tr)) ? "same" : "added" });
      }
      for (const tr of p.before?.event_order ?? []) {
        if (!aTrans.has(keyTransition(tr))) {
          rawTransitions.push({ tr, status: "removed" });
        }
      }

      const edges: Array<{
        from: string;
        to: string;
        via: string;
        status: "added" | "removed" | "same";
      }> = [];
      const adj = new Map<string, string[]>();
      for (const n of allNames) adj.set(n, []);
      for (const item of rawTransitions) {
        const targets = item.tr.to.startsWith("[")
          ? item.tr.to
              .slice(1, -1)
              .split(",")
              .map((s) => s.trim())
          : [item.tr.to];
        let prev = item.tr.from;
        for (const t of targets) {
          edges.push({ from: prev, to: t, via: item.tr.via, status: item.status });
          if (!adj.has(prev)) adj.set(prev, []);
          adj.get(prev)!.push(t);
          prev = t;
        }
      }

      const level = new Map<string, number>();
      const root = allNames.includes("Initialized") ? "Initialized" : allNames[0];
      if (root) {
        const q = [root];
        level.set(root, 0);
        while (q.length) {
          const cur = q.shift()!;
          const d = level.get(cur)!;
          for (const nxt of adj.get(cur) ?? []) {
            if (!level.has(nxt)) {
              level.set(nxt, d + 1);
              q.push(nxt);
            }
          }
        }
      }
      for (const n of allNames) if (!level.has(n)) level.set(n, 1);

      const byLevel = new Map<number, string[]>();
      for (const [n, lv] of level) {
        const arr = byLevel.get(lv) ?? [];
        arr.push(n);
        byLevel.set(lv, arr);
      }

      const colW = 215;
      const rowH = 54;
      const boxW = 158;
      const boxH = 30;
      const pos = new Map<string, { x: number; y: number }>();
      let maxCols = 1;
      let maxRows = 1;
      for (const [lv, arr] of byLevel) {
        maxCols = Math.max(maxCols, lv + 1);
        maxRows = Math.max(maxRows, arr.length);
        arr.forEach((n, i) => pos.set(n, { x: 20 + lv * colW, y: 20 + i * rowH }));
      }

      return {
        allNames,
        nodeKind,
        rawTransitions,
        edges,
        pos,
        boxW,
        boxH,
        width: Math.max(440, 40 + maxCols * colW),
        height: Math.max(108, 40 + maxRows * rowH),
      };
    });

    const g = graph();
    const changedTrans = () => g.rawTransitions.filter((x) => x.status !== "same");

    return (
      <Show when={g.rawTransitions.length > 0}>
        <div class="rounded-md border bg-[var(--surface)] p-2.5 overflow-x-auto mb-2.5">
          <div class="flex flex-wrap items-center gap-1.5 mb-2 mono text-[11px]">
            <For each={changedTrans()}>
              {(item) => (
                <span class={`transition-pill ${item.status === "added" ? "added" : "removed"}`}>
                  <span>{item.status === "added" ? "+" : "−"}</span>
                  <span>
                    {item.tr.from} → {item.tr.to} ({item.tr.via})
                  </span>
                </span>
              )}
            </For>
          </div>
          <svg width={g.width} height={g.height} viewBox={`0 0 ${g.width} ${g.height}`}>
            <defs>
              <marker id="d-arr-same" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
                <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--subtle)" />
              </marker>
              <marker id="d-arr-add" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
                <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--add-fg)" />
              </marker>
              <marker id="d-arr-del" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
                <path d="M 0 1 L 10 5 L 0 9 z" fill="var(--del-fg)" />
              </marker>
            </defs>
            <For each={g.edges}>
              {(ed) => {
                const p1 = g.pos.get(ed.from);
                const p2 = g.pos.get(ed.to);
                if (!p1 || !p2) return null;
                const stroke =
                  ed.status === "added"
                    ? "var(--add-fg)"
                    : ed.status === "removed"
                      ? "var(--del-fg)"
                      : "var(--border-strong)";
                const marker =
                  ed.status === "added"
                    ? "url(#d-arr-add)"
                    : ed.status === "removed"
                      ? "url(#d-arr-del)"
                      : "url(#d-arr-same)";
                const offset = ed.status === "removed" ? -7 : ed.status === "added" ? 7 : 0;
                const x1 = p1.x + g.boxW;
                const y1 = p1.y + g.boxH / 2 + offset;
                const x2 = p2.x;
                const y2 = p2.y + g.boxH / 2 + offset;
                const dx = Math.max(36, Math.abs(x2 - x1) * 0.45);
                const d =
                  ed.from === ed.to
                    ? `M${x1},${y1 - 5} C${x1 + 24},${y1 - 20} ${x1 + 24},${y1 + 20} ${x1},${y1 + 5}`
                    : x2 >= x1
                      ? `M${x1},${y1} C${x1 + dx},${y1} ${x2 - dx},${y2} ${x2},${y2}`
                      : `M${p1.x + g.boxW / 2},${p1.y} C${p1.x + g.boxW / 2},${Math.min(p1.y, p2.y) - 32} ${p2.x + g.boxW / 2},${Math.min(p1.y, p2.y) - 32} ${p2.x + g.boxW / 2},${p2.y}`;
                return (
                  <path
                    d={d}
                    fill="none"
                    stroke={stroke}
                    stroke-width={ed.status === "same" ? 1.2 : 2}
                    stroke-dasharray={ed.status === "removed" ? "5 3" : undefined}
                    opacity={ed.status === "same" ? 0.45 : 0.95}
                    marker-end={marker}
                  >
                    <title>{`${ed.status}: ${ed.from} -> ${ed.to} (via ${ed.via})`}</title>
                  </path>
                );
              }}
            </For>
            <For each={g.allNames}>
              {(n) => {
                const pos = g.pos.get(n);
                if (!pos) return null;
                const st = g.nodeKind.get(n) ?? "same";
                const fill =
                  st === "added"
                    ? "var(--add-bg)"
                    : st === "removed"
                      ? "var(--del-bg)"
                      : "var(--background)";
                const stroke =
                  st === "added"
                    ? "var(--add-fg)"
                    : st === "removed"
                      ? "var(--del-fg)"
                      : "var(--border-strong)";
                const prefix = st === "added" ? "+ " : st === "removed" ? "− " : "";
                return (
                  <g>
                    <rect
                      x={pos.x}
                      y={pos.y}
                      width={g.boxW}
                      height={g.boxH}
                      rx="5"
                      fill={fill}
                      stroke={stroke}
                      stroke-width={st === "same" ? 1.2 : 2}
                      stroke-dasharray={st === "removed" ? "4 2" : undefined}
                    />
                    <text
                      x={pos.x + 8}
                      y={pos.y + 19}
                      font-family="ui-monospace, monospace"
                      font-size="11"
                      font-weight="600"
                      fill={
                        st === "added"
                          ? "var(--add-fg)"
                          : st === "removed"
                            ? "var(--del-fg)"
                            : "var(--foreground)"
                      }
                    >
                      {`${prefix}${n}`.slice(0, 21)}
                    </text>
                  </g>
                );
              }}
            </For>
          </svg>
        </div>
      </Show>
    );
  }

  type CallerDiffItem = {
    st: "add" | "del" | "same";
    c: EntityCaller;
    idx: number;
  };

  function InlineCallerDiffStrip(p: {
    crateName: string;
    entityName: string;
    callers: CallerDiffItem[];
    showAll?: boolean;
  }) {
    const visible = () =>
      p.callers.filter((x) => p.showAll || showUnchanged() || x.st !== "same");

    return (
      <Show when={visible().length > 0}>
        <div class="px-2.5 sm:px-3 py-1.5 border-t bg-[var(--surface)]/40 flex flex-wrap items-center gap-1.5 mono text-[11px]">
          <span class="text-[var(--subtle)] text-[10.5px] shrink-0">called by</span>
          <For each={visible()}>
            {(row) => {
              const isBaseC = row.st === "del";
              const loc = isBaseC
                ? baseSm().usedBy(p.crateName, p.entityName, row.idx)
                : headSm().usedBy(p.crateName, p.entityName, row.idx);
              return (
                <span
                  class="caller-chip"
                  style={{
                    background:
                      row.st === "add"
                        ? "var(--add-bg)"
                        : row.st === "del"
                          ? "var(--del-bg)"
                          : "var(--background)",
                    color:
                      row.st === "add"
                        ? "var(--add-fg)"
                        : row.st === "del"
                          ? "var(--del-fg)"
                          : undefined,
                    "border-color":
                      row.st === "add"
                        ? "var(--add-gutter)"
                        : row.st === "del"
                          ? "var(--del-gutter)"
                          : "var(--border)",
                  }}
                >
                  <Show when={row.st !== "same"}>
                    <span class="font-bold">{row.st === "add" ? "+" : "−"}</span>
                  </Show>
                  <span class="opacity-75">{row.c.caller_crate}::</span>
                  <span class="font-semibold">{row.c.caller_name}</span>
                  <GithubSourceLink
                    payload={props.payload}
                    loc={loc}
                    isBase={isBaseC}
                    compact
                  />
                </span>
              );
            }}
          </For>
        </div>
      </Show>
    );
  }

  // ── Calm, Transition-First Command Diff Card ────────────────────────────
  function EntityMethodDiffCard(p: {
    crateName: string;
    entityName: string;
    nodeKind: "cmd" | "guard" | "factory";
    beforeEntity: EntityModel | null;
    afterEntity: EntityModel | null;
    before: EntityMethodModel | null;
    after: EntityMethodModel | null;
    roleLabel: string;
    callers: CallerDiffItem[];
  }) {
    const [rulesOpen, setRulesOpen] = createSignal(false);
    const [srcOpen, setSrcOpen] = createSignal(false);

    const kind: () => ChangeKind = () =>
      !p.before ? "added" : !p.after ? "removed" : "modified";
    const m = () => (p.after ?? p.before)!;
    const smKey = () => `${p.nodeKind}:${p.crateName}::${p.entityName}::${m().name}`;
    const baseLoc = () => baseSm().get(smKey());
    const headLoc = () => headSm().get(smKey());
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    // State transitions for this command (main focal line)
    const transitionDiffs = createMemo(() => {
      const bList = p.before
        ? summarizeCommandTransitions(p.beforeEntity?.event_order ?? [], p.before)
        : [];
      const aList = p.after
        ? summarizeCommandTransitions(p.afterEntity?.event_order ?? [], p.after)
        : [];
      const bSet = new Set(bList);
      const aSet = new Set(aList);
      const out: Array<{ st: "added" | "removed" | "same"; text: string }> = [];
      for (const t of bList) if (!aSet.has(t)) out.push({ st: "removed", text: t });
      for (const t of aList) out.push({ st: bSet.has(t) ? "same" : "added", text: t });
      return out;
    });

    const idemRows = createMemo(() => {
      const bMap = new Map((p.before?.idempotent_if ?? []).map((x) => [keyIdem(x), x]));
      const aMap = new Map((p.after?.idempotent_if ?? []).map((x) => [keyIdem(x), x]));
      const out: Array<{ st: "add" | "del" | "same"; rule: IdempotencyRule }> = [];
      for (const [k, r] of bMap) if (!aMap.has(k)) out.push({ st: "del", rule: r });
      for (const [k, r] of aMap) out.push({ st: bMap.has(k) ? "same" : "add", rule: r });
      return out;
    });

    const guardRows = createMemo(() => {
      const bMap = new Map((p.before?.guards ?? []).map((x) => [keyGuard(x), x]));
      const aMap = new Map((p.after?.guards ?? []).map((x) => [keyGuard(x), x]));
      const out: Array<{ st: "add" | "del" | "same"; rule: GuardRule }> = [];
      for (const [k, r] of bMap) if (!aMap.has(k)) out.push({ st: "del", rule: r });
      for (const [k, r] of aMap) out.push({ st: bMap.has(k) ? "same" : "add", rule: r });
      return out;
    });

    const emitRows = createMemo(() => {
      const keyE = (e: EntityMethodModel["emitted_events"][number]) =>
        `${e.variant}|${formatEmittedFields(e)}|${e.condition ?? ""}`;
      const bMap = new Map((p.before?.emitted_events ?? []).map((x) => [keyE(x), x]));
      const aMap = new Map((p.after?.emitted_events ?? []).map((x) => [keyE(x), x]));
      const out: Array<{ st: "add" | "del" | "same"; ev: EntityMethodModel["emitted_events"][number] }> =
        [];
      for (const [k, ev] of bMap) if (!aMap.has(k)) out.push({ st: "del", ev });
      for (const [k, ev] of aMap) out.push({ st: bMap.has(k) ? "same" : "add", ev });
      return out;
    });

    const rulesSummaryLabel = createMemo(() => {
      if (kind() === "modified") {
        const parts: string[] = [];
        const idemDiff = idemRows().filter((r) => r.st !== "same").length;
        const guardDiff = guardRows().filter((r) => r.st !== "same").length;
        const emitDiff = emitRows().filter((r) => r.st !== "same").length;
        if (idemDiff) parts.push(`~ ${idemDiff} idem`);
        if (guardDiff) parts.push(`~ ${guardDiff} guard`);
        if (emitDiff) parts.push(`~ ${emitDiff} emit`);
        return parts.length ? parts.join(" · ") : "Rules";
      }
      const base = summarizeMethodRules(m());
      return base.length ? base.join(" · ") : "Rules";
    });

    const hasRules = () =>
      idemRows().length > 0 || guardRows().length > 0 || emitRows().length > 0;

    const sigChanged = () =>
      p.before &&
      p.after &&
      (p.before.vis !== p.after.vis ||
        !deepEq(p.before.params, p.after.params) ||
        p.before.return_type !== p.after.return_type);

    return (
      <div
        class="rounded-md border bg-[var(--background)] overflow-hidden"
        style={{
          "border-left":
            kind() === "added"
              ? "3px solid var(--add-fg)"
              : kind() === "removed"
                ? "3px solid var(--del-fg)"
                : "3px solid var(--border-strong)",
        }}
      >
        {/* Signature Row (Calm, stacked on mobile) */}
        <div class="fn-card-head">
          <FnSignature
            prefix={
              <>
                <ChangeBadge kind={kind()} />
                <span class="text-[var(--subtle)] text-[11px]">{p.roleLabel}</span>
              </>
            }
            vis={visStr(m().vis)}
            name={m().name}
            nameColor={kind() === "removed" ? "var(--del-fg)" : "var(--foreground)"}
            nameStrike={kind() === "removed"}
            params={m().params}
            returnType={m().return_type}
          />
          <div class="fn-card-actions">
            <Show when={kind() === "removed"}>
              <GithubSourceLink payload={props.payload} loc={baseLoc()} isBase />
            </Show>
            <Show when={kind() !== "removed"}>
              <GithubSourceLink payload={props.payload} loc={headLoc()} />
            </Show>
          </div>
        </div>

        <Show when={sigChanged()}>
          <div
            class="px-3 py-1 border-b mono text-[11.5px]"
            style={{ background: "var(--del-bg)", color: "var(--del-fg)" }}
          >
            − {visStr(p.before!.vis)} fn {p.before!.name}(
            {p.before!.params.map((x) => `${x.name}: ${x.ty}`).join(", ")}) -&gt;{" "}
            {p.before!.return_type}
          </div>
        </Show>

        {/* Main Focal Row: State Transitions + Quiet Collapsible Triggers */}
        <div class="px-3 py-2 flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-1.5 min-w-0">
            <For
              each={transitionDiffs()}
              fallback={
                <span class="mono text-[11px] text-[var(--subtle)]">no event transition</span>
              }
            >
              {(tr) => (
                <span
                  class={`transition-pill ${tr.st === "added" ? "added" : tr.st === "removed" ? "removed" : ""}`}
                >
                  <Show when={tr.st !== "same"}>
                    <span>{tr.st === "added" ? "+" : "−"}</span>
                  </Show>
                  <span>{tr.text}</span>
                </span>
              )}
            </For>
          </div>

          <div class="flex flex-wrap items-center gap-1.5 shrink-0">
            <Show when={hasRules()}>
              <button
                type="button"
                class={`disclosure-btn ${rulesOpen() ? "open" : ""}`}
                onClick={() => setRulesOpen((v) => !v)}
              >
                <span>{rulesOpen() ? "▾" : "▸"}</span>
                <span>{rulesSummaryLabel()}</span>
              </button>
            </Show>
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{kind() === "modified" ? "Source diff" : "Source"}</span>
              </button>
            </Show>
          </div>
        </div>

        {/* Inline Callers Diff Strip */}
        <InlineCallerDiffStrip
          crateName={p.crateName}
          entityName={p.entityName}
          callers={p.callers}
          showAll={kind() !== "modified"}
        />

        {/* Collapsible Rules (Calm Monochrome + Diff Tints Only) */}
        <Show when={rulesOpen() && hasRules()}>
          <div class="px-3 py-2.5 border-t bg-[var(--surface)]/50 flex flex-col gap-1.5">
            <For
              each={idemRows().filter(
                (r) => kind() !== "modified" || showUnchanged() || r.st !== "same",
              )}
            >
              {(row) => (
                <div
                  class="rule-row rounded px-1.5 py-0.5"
                  style={{
                    background:
                      row.st === "add"
                        ? "var(--add-bg)"
                        : row.st === "del"
                          ? "var(--del-bg)"
                          : undefined,
                  }}
                >
                  <span class="rule-tag">
                    {row.st === "add" ? "+ idem" : row.st === "del" ? "− idem" : "idempotent"}
                  </span>
                  <div class="min-w-0 break-words flex flex-wrap gap-x-1.5">
                    <RustInline code={row.rule.already_applied} />
                    <Show when={row.rule.resets_on}>
                      <span class="text-[var(--subtle)]">resets_on:</span>
                      <RustInline code={row.rule.resets_on!} />
                    </Show>
                  </div>
                </div>
              )}
            </For>

            <For
              each={guardRows().filter(
                (r) => kind() !== "modified" || showUnchanged() || r.st !== "same",
              )}
            >
              {(row) => {
                const g = row.rule;
                const gk = g.is_fault ? "fault" : "reject";
                return (
                  <div
                    class="rule-row rounded px-1.5 py-0.5"
                    style={{
                      background:
                        row.st === "add"
                          ? "var(--add-bg)"
                          : row.st === "del"
                            ? "var(--del-bg)"
                            : undefined,
                    }}
                  >
                    <span class="rule-tag">
                      {row.st === "add" ? `+ ${gk}` : row.st === "del" ? `− ${gk}` : gk}
                    </span>
                    <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5">
                      <span class="font-semibold text-[var(--foreground)]">{g.rejection}</span>
                      <span class="text-[var(--subtle)]">when</span>
                      <RustInline code={g.condition} />
                      <Show when={g.via_helper}>
                        <span class="d-badge">via {g.via_helper}</span>
                      </Show>
                    </div>
                  </div>
                );
              }}
            </For>

            <For
              each={emitRows().filter(
                (r) => kind() !== "modified" || showUnchanged() || r.st !== "same",
              )}
            >
              {(row) => (
                <div
                  class="rule-row rounded px-1.5 py-0.5"
                  style={{
                    background:
                      row.st === "add"
                        ? "var(--add-bg)"
                        : row.st === "del"
                          ? "var(--del-bg)"
                          : undefined,
                  }}
                >
                  <span class="rule-tag">
                    {row.st === "add" ? "+ emit" : row.st === "del" ? "− emit" : "emit"}
                  </span>
                  <div class="min-w-0 break-words flex flex-wrap items-baseline gap-x-1.5">
                    <span class="font-semibold text-[var(--foreground)]">{row.ev.variant}</span>
                    <Show when={row.ev.fields.length > 0}>
                      <RustInline code={formatEmittedFields(row.ev)} />
                    </Show>
                    <Show when={row.ev.condition}>
                      <span class="text-[var(--subtle)]">when</span>
                      <RustInline code={row.ev.condition!} />
                    </Show>
                  </div>
                </div>
              )}
            </For>

            <Show
              when={
                kind() !== "removed" &&
                (p.after?.mutated_fields.length ?? 0) > 0 &&
                !deepEq(p.before?.mutated_fields, p.after?.mutated_fields)
              }
            >
              <div class="rule-row px-1.5 py-0.5">
                <span class="rule-tag">mut</span>
                <RustInline code={formatFieldChanges(p.after!.mutated_fields)} />
              </div>
            </Show>
          </div>
        </Show>

        {/* Collapsible Actual Rust Source / Source Diff */}
        <Show when={srcOpen() && hasSrc()}>
          <div class="p-2.5 border-t bg-[var(--background)]">
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={(headSrc() ? headLoc() : baseLoc())?.start_line}
                />
              }
            >
              <SourceDiffViewer
                before={baseSrc()!}
                after={headSrc()!}
                baseStartLine={baseLoc()?.start_line}
                headStartLine={headLoc()?.start_line}
              />
            </Show>
          </div>
        </Show>
      </div>
    );
  }

  // ── Query Diff Card (with collapsible Source diff + inline callers) ─────
  function QueryDiffCard(p: {
    crateName: string;
    entityName: string;
    before: EntityQueryModel | null;
    after: EntityQueryModel | null;
    callers: CallerDiffItem[];
  }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const kind: () => ChangeKind = () =>
      !p.before ? "added" : !p.after ? "removed" : "modified";
    const bodyChanged = () =>
      !p.before || !p.after || !deepEq(p.before, p.after);
    const q = () => (p.after ?? p.before)!;
    const smKey = () => `query:${p.crateName}::${p.entityName}::${q().name}`;
    const baseLoc = () => baseSm().get(smKey());
    const headLoc = () => headSm().get(smKey());
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;

    return (
      <div
        class="rounded-md border overflow-hidden"
        style={{
          "border-left":
            kind() === "added"
              ? "3px solid var(--add-fg)"
              : kind() === "removed"
                ? "3px solid var(--del-fg)"
                : "3px solid var(--border-strong)",
        }}
      >
        <div class="fn-card-head">
          <FnSignature
            prefix={<ChangeBadge kind={kind()} />}
            vis={visStr(q().vis)}
            name={q().name}
            params={q().params}
            returnType={q().return_type}
          />
          <div class="fn-card-actions">
            <Show when={baseSrc() || headSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{kind() === "modified" ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={kind() === "removed" ? baseLoc() : headLoc()}
              isBase={kind() === "removed"}
            />
          </div>
        </div>
        <Show when={bodyChanged() || srcOpen()}>
          <div class="p-2.5">
            <Show
              when={srcOpen() && (baseSrc() || headSrc())}
              fallback={
                <Show
                  when={p.before && p.after}
                  fallback={
                    <RustBlock
                      code={q().rule}
                      bg={kind() === "added" ? "var(--add-bg)" : "var(--del-bg)"}
                    />
                  }
                >
                  <FormattedCodeDiff before={p.before!.rule} after={p.after!.rule} lang="rust" />
                </Show>
              }
            >
              <Show
                when={baseSrc() && headSrc()}
                fallback={
                  <SourceCodeViewer
                    code={(headSrc() ?? baseSrc())!}
                    startLine={(headSrc() ? headLoc() : baseLoc())?.start_line}
                  />
                }
              >
                <SourceDiffViewer
                  before={baseSrc()!}
                  after={headSrc()!}
                  baseStartLine={baseLoc()?.start_line}
                  headStartLine={headLoc()?.start_line}
                />
              </Show>
            </Show>
          </div>
        </Show>
        <InlineCallerDiffStrip
          crateName={p.crateName}
          entityName={p.entityName}
          callers={p.callers}
          showAll={kind() !== "modified"}
        />
      </div>
    );
  }

  // ── Repo Custom Fn Diff Card (with collapsible Source diff) ─────────────
  function RepoFnDiffCard(p: {
    crateName: string;
    entityName: string;
    before: RepoCustomFnModel | null;
    after: RepoCustomFnModel | null;
  }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const kind: () => ChangeKind = () =>
      !p.before ? "added" : !p.after ? "removed" : "modified";
    const fn = () => (p.after ?? p.before)!;
    const smKey = () => `repo_fn:${p.crateName}::${p.entityName}::${fn().name}`;
    const baseLoc = () => baseSm().get(smKey());
    const headLoc = () => headSm().get(smKey());
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const bSql = () => p.before?.sql_queries?.[0];
    const aSql = () => p.after?.sql_queries?.[0];

    return (
      <div
        class="rounded-md border overflow-hidden"
        style={{
          "border-left":
            kind() === "added"
              ? "3px solid var(--add-fg)"
              : kind() === "removed"
                ? "3px solid var(--del-fg)"
                : "3px solid var(--border-strong)",
        }}
      >
        <div class="fn-card-head">
          <FnSignature
            prefix={
              <>
                <ChangeBadge kind={kind()} />
                <span class="text-[var(--subtle)] text-[11px]">repo fn</span>
              </>
            }
            vis={visStr(fn().vis)}
            name={fn().name}
            params={fn().params}
            returnType={fn().return_type}
          />
          <div class="fn-card-actions">
            <Show when={baseSrc() || headSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{kind() === "modified" ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={kind() === "removed" ? baseLoc() : headLoc()}
              isBase={kind() === "removed"}
            />
          </div>
        </div>
        <div class="p-2.5 flex flex-col gap-2">
          <Show
            when={srcOpen() && (baseSrc() || headSrc())}
            fallback={
              <Show
                when={bSql() && aSql()}
                fallback={
                  <Show
                    when={p.before?.body && p.after?.body}
                    fallback={
                      <RustBlock code={aSql()?.sql ?? bSql()?.sql ?? fn().body ?? ""} />
                    }
                  >
                    <FormattedCodeDiff
                      before={p.before!.body!}
                      after={p.after!.body!}
                      lang="rust"
                    />
                  </Show>
                }
              >
                <FormattedCodeDiff before={bSql()!.sql} after={aSql()!.sql} lang="sql" />
                <div class="flex flex-wrap gap-1.5">
                  <For each={aSql()!.args ?? []}>
                    {(arg, i) => {
                      const prevArg = bSql()!.args?.[i()];
                      const added = prevArg !== arg;
                      return (
                        <span
                          class="d-badge"
                          style={{
                            background: added ? "var(--add-bg)" : undefined,
                            color: added ? "var(--add-fg)" : undefined,
                            "border-color": added ? "var(--add-gutter)" : undefined,
                          }}
                        >
                          {added ? "+ " : ""}${i() + 1} = {normalizeRustSpacing(arg)}
                        </span>
                      );
                    }}
                  </For>
                </div>
              </Show>
            }
          >
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={(headSrc() ? headLoc() : baseLoc())?.start_line}
                />
              }
            >
              <SourceDiffViewer
                before={baseSrc()!}
                after={headSrc()!}
                baseStartLine={baseLoc()?.start_line}
                headStartLine={headLoc()?.start_line}
              />
            </Show>
          </Show>
        </div>
      </div>
    );
  }

  // ── Full Entity Diff Section ────────────────────────────────────────────
  function EntityDiffSection(p: { entry: ChangedEntityEntry }) {
    const b = () => p.entry.before;
    const a = () => p.entry.after;
    const ent = () => (a() ?? b())!;
    const isBaseOnly = () => p.entry.kind === "removed";
    const entLoc = () =>
      isBaseOnly()
        ? baseSm().entity(p.entry.crateName, p.entry.name)
        : headSm().entity(p.entry.crateName, p.entry.name);

    const fieldDiffs = createMemo(() => {
      const bm = new Map((b()?.fields ?? []).map((f) => [f.name, f]));
      const am = new Map((a()?.fields ?? []).map((f) => [f.name, f]));
      const out: Array<{ st: "add" | "del" | "mod" | "same"; b?: FieldModel; a?: FieldModel }> = [];
      for (const f of a()?.fields ?? []) {
        const bf = bm.get(f.name);
        if (!bf) out.push({ st: "add", a: f });
        else if (!deepEq(bf, f)) out.push({ st: "mod", b: bf, a: f });
        else out.push({ st: "same", a: f });
      }
      for (const f of b()?.fields ?? []) {
        if (!am.has(f.name)) out.push({ st: "del", b: f });
      }
      return out;
    });
    const hasFieldDiff = () => fieldDiffs().some((x) => x.st !== "same");

    const eventDiffs = createMemo(() => {
      const bm = new Map((b()?.events ?? []).map((e) => [e.name, e]));
      const am = new Map((a()?.events ?? []).map((e) => [e.name, e]));
      const out: Array<{ st: "add" | "del" | "mod" | "same"; ev: EventVariantModel }> = [];
      for (const ev of a()?.events ?? []) {
        const bev = bm.get(ev.name);
        if (!bev) out.push({ st: "add", ev });
        else if (!deepEq(bev, ev)) out.push({ st: "mod", ev });
        else out.push({ st: "same", ev });
      }
      for (const ev of b()?.events ?? []) {
        if (!am.has(ev.name)) out.push({ st: "del", ev });
      }
      return out;
    });
    const hasLifecycleDiff = () =>
      eventDiffs().some((x) => x.st !== "same") ||
      !deepEq(b()?.event_order ?? [], a()?.event_order ?? []) ||
      !deepEq(b()?.hydration ?? {}, a()?.hydration ?? {});

    // Diff used_by grouped by target method so each card displays its own callers inline
    const callerDiffsByMethod = createMemo(() => {
      const bm = new Map((b()?.used_by ?? []).map((c, i) => [keyCaller(c), { c, i }]));
      const am = new Map((a()?.used_by ?? []).map((c, i) => [keyCaller(c), { c, i }]));
      const byMethod = new Map<string, CallerDiffItem[]>();
      const push = (m: string, item: CallerDiffItem) => {
        const arr = byMethod.get(m) ?? [];
        arr.push(item);
        byMethod.set(m, arr);
      };
      for (const [k, v] of bm) if (!am.has(k)) push(v.c.method, { st: "del", c: v.c, idx: v.i });
      for (const [k, v] of am)
        push(v.c.method, { st: bm.has(k) ? "same" : "add", c: v.c, idx: v.i });
      return byMethod;
    });

    const methodHasCallerDiff = (name: string) =>
      (callerDiffsByMethod().get(name) ?? []).some((x) => x.st !== "same");

    const methodDiffs = createMemo(() => {
      const collect = (
        nodeKind: "cmd" | "guard" | "factory",
        roleLabel: string,
        bRec: Record<string, EntityMethodModel>,
        aRec: Record<string, EntityMethodModel>,
      ) => {
        const names = Array.from(new Set([...Object.keys(bRec), ...Object.keys(aRec)])).sort();
        const items: Array<{
          nodeKind: "cmd" | "guard" | "factory";
          roleLabel: string;
          name: string;
          before: EntityMethodModel | null;
          after: EntityMethodModel | null;
        }> = [];
        for (const n of names) {
          const bm = bRec[n] ?? null;
          const am = aRec[n] ?? null;
          if (bm && am && deepEq(bm, am) && !methodHasCallerDiff(n)) continue;
          items.push({ nodeKind, roleLabel, name: n, before: bm, after: am });
        }
        return items;
      };
      return [
        ...collect("cmd", "cmd", b()?.commands ?? {}, a()?.commands ?? {}),
        ...collect("guard", "fn", b()?.guards ?? {}, a()?.guards ?? {}),
        ...collect("factory", "create", b()?.factories ?? {}, a()?.factories ?? {}),
      ];
    });

    const queryDiffs = createMemo(() => {
      const bRec = b()?.queries ?? {};
      const aRec = a()?.queries ?? {};
      const out: Array<{
        name: string;
        before: EntityQueryModel | null;
        after: EntityQueryModel | null;
      }> = [];
      for (const n of Array.from(new Set([...Object.keys(bRec), ...Object.keys(aRec)])).sort()) {
        const bq = bRec[n] ?? null;
        const aq = aRec[n] ?? null;
        if (bq && aq && deepEq(bq, aq) && !methodHasCallerDiff(n)) continue;
        out.push({ name: n, before: bq, after: aq });
      }
      return out;
    });

    const createCallerDiffs = createMemo(() =>
      (callerDiffsByMethod().get("create") ?? []).filter((x) => showUnchanged() || x.st !== "same"),
    );

    const orphanCallerDiffs = createMemo(() => {
      const covered = new Set<string>(["create"]);
      for (const k of Object.keys(b()?.commands ?? {})) covered.add(k);
      for (const k of Object.keys(a()?.commands ?? {})) covered.add(k);
      for (const k of Object.keys(b()?.guards ?? {})) covered.add(k);
      for (const k of Object.keys(a()?.guards ?? {})) covered.add(k);
      for (const k of Object.keys(b()?.factories ?? {})) covered.add(k);
      for (const k of Object.keys(a()?.factories ?? {})) covered.add(k);
      for (const k of Object.keys(b()?.queries ?? {})) covered.add(k);
      for (const k of Object.keys(a()?.queries ?? {})) covered.add(k);
      const out: CallerDiffItem[] = [];
      for (const [m, arr] of callerDiffsByMethod()) {
        if (!covered.has(m)) {
          for (const item of arr) {
            if (showUnchanged() || item.st !== "same") out.push(item);
          }
        }
      }
      return out;
    });

    const pubDiffs = createMemo(() => {
      const bm = new Map((b()?.public_events ?? []).map((x, i) => [keyPub(x), { p: x, i }]));
      const am = new Map((a()?.public_events ?? []).map((x, i) => [keyPub(x), { p: x, i }]));
      const out: Array<{ st: "add" | "del" | "same"; pub: EntityPublicEvent; idx: number }> = [];
      for (const [k, v] of bm) if (!am.has(k)) out.push({ st: "del", pub: v.p, idx: v.i });
      for (const [k, v] of am) out.push({ st: bm.has(k) ? "same" : "add", pub: v.p, idx: v.i });
      return out;
    });
    const hasPubDiff = () => pubDiffs().some((x) => x.st !== "same");

    const repoFnDiffs = createMemo(() => {
      const bRec = b()?.persistence?.custom_fns ?? {};
      const aRec = a()?.persistence?.custom_fns ?? {};
      const out: Array<{
        name: string;
        before: RepoCustomFnModel | null;
        after: RepoCustomFnModel | null;
      }> = [];
      for (const n of Array.from(new Set([...Object.keys(bRec), ...Object.keys(aRec)])).sort()) {
        const bf = bRec[n] ?? null;
        const af = aRec[n] ?? null;
        if (bf && af && deepEq(bf, af)) continue;
        out.push({ name: n, before: bf, after: af });
      }
      return out;
    });
    const repoColsChanged = () =>
      !deepEq(b()?.persistence?.columns ?? [], a()?.persistence?.columns ?? []);

    return (
      <article class="mb-6 rounded-lg border bg-[var(--background)] overflow-hidden">
        <header class="flex flex-wrap items-start justify-between gap-2 sm:gap-3 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="min-w-0">
            <div class="flex items-center flex-wrap gap-2 mono">
              <ChangeBadge kind={p.entry.kind} />
              <span class="text-[14px] font-semibold" style={{ color: "var(--c-kw)" }}>
                {visStr(ent().vis)} entity
              </span>
              <span
                class="text-[18px] font-bold tracking-tight break-all"
                style={{ color: "var(--c-entity)" }}
              >
                {ent().name}
              </span>
            </div>
            <div class="flex flex-wrap items-center gap-1.5 mt-1.5">
              <span class="d-badge">{p.entry.crateName}</span>
              <Show when={ent().id_type}>
                <span class="d-badge">id: {ent().id_type}</span>
              </Show>
              <Show when={ent().event_enum}>
                <span class="d-badge">events: {ent().event_enum}</span>
              </Show>
            </div>
          </div>
          <GithubSourceLink payload={props.payload} loc={entLoc()} isBase={isBaseOnly()} />
        </header>

        <div class="p-2.5 sm:p-4 flex flex-col gap-4 sm:gap-5">
          <Show when={hasFieldDiff() || showUnchanged()}>
            <section>
              <div class="font-bold text-[13px] pb-1 mb-2 border-b">State</div>
              <div class="sig-block">
                <For each={fieldDiffs().filter((x) => showUnchanged() || x.st !== "same")}>
                  {(row) => {
                    const f = (row.a ?? row.b)!;
                    const bg =
                      row.st === "add"
                        ? "var(--add-bg)"
                        : row.st === "del"
                          ? "var(--del-bg)"
                          : undefined;
                    return (
                      <div class="px-1.5 rounded" style={{ background: bg }}>
                        <span class="font-bold mr-1.5">
                          {row.st === "add" ? "+" : row.st === "del" ? "−" : row.st === "mod" ? "~" : " "}
                        </span>
                        <span style={{ color: "var(--c-kw)" }}>{visStr(f.vis)}</span>{" "}
                        <span class="font-medium">{f.name}</span>:{" "}
                        <span class="text-[var(--muted-foreground)]">{f.ty}</span>
                      </div>
                    );
                  }}
                </For>
              </div>
            </section>
          </Show>

          <Show when={hasLifecycleDiff()}>
            <section>
              <div class="font-bold text-[13px] pb-1 mb-2 border-b">Events &amp; Lifecycle</div>
              <LifecycleDiffGraph before={b()} after={a()} />
              <Show when={eventDiffs().some((x) => x.st !== "same") || showUnchanged()}>
                <div class="d-table-wrap">
                  <table class="d-table">
                    <thead>
                      <tr>
                        <th></th>
                        <th>Event</th>
                        <th>Payload</th>
                        <th>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={eventDiffs().filter((x) => showUnchanged() || x.st !== "same")}>
                        {(row) => {
                          const bg =
                            row.st === "add"
                              ? "var(--add-bg)"
                              : row.st === "del"
                                ? "var(--del-bg)"
                                : undefined;
                          const isBaseEv = row.st === "del";
                          const loc = isBaseEv
                            ? baseSm().event(p.entry.crateName, p.entry.name, row.ev.name)
                            : headSm().event(p.entry.crateName, p.entry.name, row.ev.name);
                          return (
                            <tr style={{ background: bg }}>
                              <td class="w-6 mono font-bold text-center">
                                {row.st === "add" ? "+" : row.st === "del" ? "−" : row.st === "mod" ? "~" : "·"}
                              </td>
                              <td class="mono font-bold">{row.ev.name}</td>
                              <td class="mono text-[var(--muted-foreground)]">
                                <For
                                  each={row.ev.fields}
                                  fallback={<span class="text-[var(--subtle)]">—</span>}
                                >
                                  {(f, i) => (
                                    <>
                                      <Show when={i() > 0}>, </Show>
                                      <span class="text-[var(--foreground)]">{f.name}</span>: {f.ty}
                                    </>
                                  )}
                                </For>
                              </td>
                              <td>
                                <GithubSourceLink
                                  payload={props.payload}
                                  loc={loc}
                                  isBase={isBaseEv}
                                  compact
                                />
                              </td>
                            </tr>
                          );
                        }}
                      </For>
                    </tbody>
                  </table>
                </div>
              </Show>
            </section>
          </Show>

          <Show when={createCallerDiffs().length > 0}>
            <section>
              <div class="font-bold text-[13px] pb-1 mb-2 border-b">Create</div>
              <div class="rounded-md border overflow-hidden">
                <InlineCallerDiffStrip
                  crateName={p.entry.crateName}
                  entityName={p.entry.name}
                  callers={callerDiffsByMethod().get("create") ?? []}
                />
              </div>
            </section>
          </Show>

          <Show when={methodDiffs().length > 0}>
            <section>
              <div class="flex items-center gap-2 font-bold text-[13px] pb-1 mb-2 border-b">
                <span>Commands &amp; Methods</span>
                <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                  {methodDiffs().length}
                </span>
              </div>
              <div class="flex flex-col gap-2">
                <For each={methodDiffs()}>
                  {(md) => (
                    <EntityMethodDiffCard
                      crateName={p.entry.crateName}
                      entityName={p.entry.name}
                      nodeKind={md.nodeKind}
                      roleLabel={md.roleLabel}
                      beforeEntity={b()}
                      afterEntity={a()}
                      before={md.before}
                      after={md.after}
                      callers={callerDiffsByMethod().get(md.name) ?? []}
                    />
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={queryDiffs().length > 0}>
            <section>
              <div class="flex items-center gap-2 font-bold text-[13px] pb-1 mb-2 border-b">
                <span>Queries</span>
                <span class="mono text-[11px] font-medium text-[var(--subtle)]">
                  {queryDiffs().length}
                </span>
              </div>
              <div class="flex flex-col gap-2">
                <For each={queryDiffs()}>
                  {(qd) => (
                    <QueryDiffCard
                      crateName={p.entry.crateName}
                      entityName={p.entry.name}
                      before={qd.before}
                      after={qd.after}
                      callers={callerDiffsByMethod().get(qd.name) ?? []}
                    />
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={orphanCallerDiffs().length > 0}>
            <section>
              <div class="font-bold text-[13px] pb-1 mb-2 border-b">Other Callers</div>
              <InlineCallerDiffStrip
                crateName={p.entry.crateName}
                entityName={p.entry.name}
                callers={orphanCallerDiffs()}
              />
            </section>
          </Show>

          <Show when={hasPubDiff()}>
            <section>
              <div class="font-bold text-[13px] pb-1 mb-2 border-b">Publishes</div>
              <div class="d-table-wrap">
                <table class="d-table">
                  <thead>
                    <tr>
                      <th></th>
                      <th>Source Event</th>
                      <th>Published Event</th>
                      <th>Channel</th>
                      <th>Source</th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={pubDiffs().filter((x) => showUnchanged() || x.st !== "same")}>
                      {(row) => {
                        const isBaseP = row.st === "del";
                        const loc = isBaseP
                          ? baseSm().publishes(
                              p.entry.crateName,
                              p.entry.name,
                              row.idx,
                              row.pub.target_event,
                              row.pub.source_event,
                            )
                          : headSm().publishes(
                              p.entry.crateName,
                              p.entry.name,
                              row.idx,
                              row.pub.target_event,
                              row.pub.source_event,
                            );
                        return (
                          <tr
                            style={{
                              background:
                                row.st === "add"
                                  ? "var(--add-bg)"
                                  : row.st === "del"
                                    ? "var(--del-bg)"
                                    : undefined,
                            }}
                          >
                            <td class="w-6 mono font-bold text-center">
                              {row.st === "add" ? "+" : row.st === "del" ? "−" : "·"}
                            </td>
                            <td class="mono">{row.pub.source_event}</td>
                            <td class="mono font-semibold">{row.pub.target_event}</td>
                            <td>
                              <span class="d-badge">{row.pub.channel}</span>
                            </td>
                            <td>
                              <GithubSourceLink
                                payload={props.payload}
                                loc={loc}
                                isBase={isBaseP}
                                compact
                              />
                            </td>
                          </tr>
                        );
                      }}
                    </For>
                  </tbody>
                </table>
              </div>
            </section>
          </Show>

          <Show when={repoFnDiffs().length > 0 || repoColsChanged()}>
            <section>
              <div class="flex items-center gap-2 font-bold text-[13px] pb-1 mb-2 border-b">
                <span>Persistence</span>
                <Show when={ent().persistence}>
                  <span class="d-badge">{ent().persistence!.repo_name}</span>
                </Show>
              </div>
              <div class="flex flex-col gap-2">
                <For each={repoFnDiffs()}>
                  {(rf) => (
                    <RepoFnDiffCard
                      crateName={p.entry.crateName}
                      entityName={p.entry.name}
                      before={rf.before}
                      after={rf.after}
                    />
                  )}
                </For>
              </div>
            </section>
          </Show>
        </div>
      </article>
    );
  }

  // ── Value Object Diff Card ──────────────────────────────────────────────
  function ValueDiffSection(p: { entry: ChangedValueEntry }) {
    const b = () => p.entry.before;
    const a = () => p.entry.after;
    const val = () => (a() ?? b())!;
    const isBaseOnly = () => p.entry.kind === "removed";
    const loc = () =>
      isBaseOnly()
        ? baseSm().value(p.entry.crateName, p.entry.name)
        : headSm().value(p.entry.crateName, p.entry.name);

    const variantDiffs = createMemo(() => {
      const bm = new Map((b()?.variants ?? []).map((v) => [v.name, v]));
      const am = new Map((a()?.variants ?? []).map((v) => [v.name, v]));
      const out: Array<{ st: "add" | "del" | "mod" | "same"; vr: EventVariantModel }> = [];
      for (const vr of a()?.variants ?? []) {
        const bv = bm.get(vr.name);
        if (!bv) out.push({ st: "add", vr });
        else if (!deepEq(bv, vr)) out.push({ st: "mod", vr });
        else out.push({ st: "same", vr });
      }
      for (const vr of b()?.variants ?? []) {
        if (!am.has(vr.name)) out.push({ st: "del", vr });
      }
      return out;
    });

    const fieldDiffs = createMemo(() => {
      const bm = new Map((b()?.fields ?? []).map((f) => [f.name, f]));
      const am = new Map((a()?.fields ?? []).map((f) => [f.name, f]));
      const out: Array<{ st: "add" | "del" | "mod" | "same"; f: FieldModel }> = [];
      for (const f of a()?.fields ?? []) {
        const bf = bm.get(f.name);
        if (!bf) out.push({ st: "add", f });
        else if (!deepEq(bf, f)) out.push({ st: "mod", f });
        else out.push({ st: "same", f });
      }
      for (const f of b()?.fields ?? []) {
        if (!am.has(f.name)) out.push({ st: "del", f });
      }
      return out;
    });

    const methodDiffs = createMemo(() => {
      const collect = (
        bRec: Record<string, ValueMethodModel>,
        aRec: Record<string, ValueMethodModel>,
      ) => {
        const out: Array<{ name: string; b: ValueMethodModel | null; a: ValueMethodModel | null }> =
          [];
        for (const n of Array.from(new Set([...Object.keys(bRec), ...Object.keys(aRec)])).sort()) {
          const bm = bRec[n] ?? null;
          const am = aRec[n] ?? null;
          if (bm && am && deepEq(bm, am)) continue;
          out.push({ name: n, b: bm, a: am });
        }
        return out;
      };
      return [
        ...collect(b()?.constructors ?? {}, a()?.constructors ?? {}),
        ...collect(b()?.commands ?? {}, a()?.commands ?? {}),
        ...collect(b()?.assertions ?? {}, a()?.assertions ?? {}),
        ...collect(b()?.functions ?? {}, a()?.functions ?? {}),
      ];
    });

    return (
      <article class="mb-6 rounded-lg border bg-[var(--background)] overflow-hidden">
        <header class="flex flex-wrap items-start justify-between gap-2 sm:gap-3 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div>
            <div class="flex items-center flex-wrap gap-2 mono">
              <ChangeBadge kind={p.entry.kind} />
              <span class="text-[14px] font-semibold" style={{ color: "var(--c-kw)" }}>
                {visStr(val().vis)} {val().kind}
              </span>
              <span
                class="text-[18px] font-bold tracking-tight"
                style={{ color: "var(--c-value)" }}
              >
                {val().name}
              </span>
            </div>
            <div class="flex flex-wrap items-center gap-1.5 mt-1.5">
              <span class="d-badge">{p.entry.crateName}</span>
            </div>
          </div>
          <GithubSourceLink payload={props.payload} loc={loc()} isBase={isBaseOnly()} />
        </header>

        <div class="p-2.5 sm:p-4 flex flex-col gap-3 sm:gap-4">
          <div class="sig-block">
            <div>
              <span style={{ color: "var(--c-kw)" }}>
                {visStr(val().vis)} {val().kind}
              </span>{" "}
              <span style={{ color: "var(--c-value)", "font-weight": 600 }}>{val().name}</span>{" "}
              {"{"}
            </div>
            <Show
              when={val().kind === "enum"}
              fallback={
                <For each={fieldDiffs()}>
                  {(row) => (
                    <div
                      class="pl-3 rounded"
                      style={{
                        background:
                          row.st === "add"
                            ? "var(--add-bg)"
                            : row.st === "del"
                              ? "var(--del-bg)"
                              : undefined,
                        color:
                          row.st === "add"
                            ? "var(--add-fg)"
                            : row.st === "del"
                              ? "var(--del-fg)"
                              : undefined,
                      }}
                    >
                      <span class="inline-block w-4 font-bold">
                        {row.st === "add" ? "+" : row.st === "del" ? "−" : row.st === "mod" ? "~" : " "}
                      </span>
                      <span style={{ color: "var(--c-kw)" }}>{visStr(row.f.vis)}</span>{" "}
                      <span class="font-medium">{row.f.name}</span>: {row.f.ty},
                    </div>
                  )}
                </For>
              }
            >
              <For each={variantDiffs()}>
                {(row) => (
                  <div
                    class="pl-3 rounded"
                    style={{
                      background:
                        row.st === "add"
                          ? "var(--add-bg)"
                          : row.st === "del"
                            ? "var(--del-bg)"
                            : undefined,
                      color:
                        row.st === "add"
                          ? "var(--add-fg)"
                          : row.st === "del"
                            ? "var(--del-fg)"
                            : undefined,
                    }}
                  >
                    <span class="inline-block w-4 font-bold">
                      {row.st === "add" ? "+" : row.st === "del" ? "−" : row.st === "mod" ? "~" : " "}
                    </span>
                    <span class="font-medium">{row.vr.name}</span>,
                  </div>
                )}
              </For>
            </Show>
            <div>{"}"}</div>
          </div>

          <Show when={methodDiffs().length > 0}>
            <div class="flex flex-col gap-2">
              <For each={methodDiffs()}>
                {(md) => {
                  const kind: ChangeKind = !md.b ? "added" : !md.a ? "removed" : "modified";
                  const m = (md.a ?? md.b)!;
                  return (
                    <div class="rounded border overflow-hidden">
                      <div class="fn-card-head">
                        <FnSignature
                          prefix={<ChangeBadge kind={kind} />}
                          vis={visStr(m.vis)}
                          name={m.name}
                          params={m.params}
                          returnType={m.return_type}
                        />
                      </div>
                      <Show when={md.b?.body && md.a?.body}>
                        <div class="p-2">
                          <FormattedCodeDiff before={md.b!.body!} after={md.a!.body!} lang="rust" />
                        </div>
                      </Show>
                      <Show when={(!md.b?.body || !md.a?.body) && m.body}>
                        <div class="p-2">
                          <RustBlock code={m.body!} />
                        </div>
                      </Show>
                    </div>
                  );
                }}
              </For>
            </div>
          </Show>
        </div>
      </article>
    );
  }

  // ── SQL Table Diff Card ─────────────────────────────────────────────────
  function TableDiffSection(p: { entry: ChangedTableEntry }) {
    const b = () => p.entry.before;
    const a = () => p.entry.after;
    const t = () => (a() ?? b())!;
    const bCols = new Map((b()?.columns ?? []).map((c) => [c.name, c.definition]));
    const aCols = new Map((a()?.columns ?? []).map((c) => [c.name, c.definition]));
    const colRows = Array.from(new Set([...bCols.keys(), ...aCols.keys()])).map((name) => {
      const bv = bCols.get(name);
      const av = aCols.get(name);
      const st = !bv ? "add" : !av ? "del" : bv !== av ? "mod" : "same";
      return { name, bv, av, st };
    });

    return (
      <article class="mb-6 rounded-lg border bg-[var(--background)] overflow-hidden">
        <header class="flex flex-wrap items-center justify-between gap-2 px-4 py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono">
            <ChangeBadge kind={p.entry.kind} />
            <span style={{ color: "var(--c-kw)" }}>table</span>
            <span class="text-[17px] font-bold" style={{ color: "var(--c-sql)" }}>
              {t().name}
            </span>
          </div>
          <GithubSourceLink
            payload={props.payload}
            loc={
              p.entry.kind === "removed"
                ? baseSm().table(t().name)
                : headSm().table(t().name)
            }
            isBase={p.entry.kind === "removed"}
          />
        </header>
        <div class="p-4">
          <div class="d-table-wrap">
            <table class="d-table">
              <thead>
                <tr>
                  <th></th>
                  <th>Column</th>
                  <th>Definition</th>
                </tr>
              </thead>
              <tbody>
                <For each={colRows.filter((r) => showUnchanged() || r.st !== "same")}>
                  {(r) => (
                    <tr
                      style={{
                        background:
                          r.st === "add"
                            ? "var(--add-bg)"
                            : r.st === "del"
                              ? "var(--del-bg)"
                              : undefined,
                      }}
                    >
                      <td class="w-6 mono font-bold text-center">
                        {r.st === "add" ? "+" : r.st === "del" ? "−" : r.st === "mod" ? "~" : "·"}
                      </td>
                      <td class="mono font-semibold">{r.name}</td>
                      <td class="mono">{r.av ?? r.bv}</td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </div>
      </article>
    );
  }

  function formatStepKey(st: ServiceCallStep): string {
    return `${st.kind}|${st.target_crate ?? ""}|${st.target}|${st.method}`;
  }

  function ServiceMethodDiffCard(p: {
    crateName: string;
    serviceName: string;
    nodeKind: "svc_op" | "svc_query";
    name: string;
    before: ServiceMethodModel | null;
    after: ServiceMethodModel | null;
  }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const kind = (): ChangeKind =>
      !p.before ? "added" : !p.after ? "removed" : "modified";
    const cur = () => p.after ?? p.before!;
    const smKey = () => `${p.nodeKind}:${p.crateName}::${p.serviceName}::${p.name}`;
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    const stepDiff = createMemo(() => {
      const bSteps = p.before?.steps ?? [];
      const aSteps = p.after?.steps ?? [];
      const bSet = new Set(bSteps.map(formatStepKey));
      const aSet = new Set(aSteps.map(formatStepKey));
      const out: Array<{ st: "add" | "del" | "same"; step: ServiceCallStep }> = [];
      for (const s of bSteps) {
        if (!aSet.has(formatStepKey(s))) out.push({ st: "del", step: s });
      }
      for (const s of aSteps) {
        out.push({ st: bSet.has(formatStepKey(s)) ? "same" : "add", step: s });
      }
      return out;
    });

    const sigChanged = () =>
      Boolean(
        p.before &&
          p.after &&
          (p.before.ctx_kind !== p.after.ctx_kind ||
            p.before.return_type !== p.after.return_type ||
            !deepEq(p.before.params ?? [], p.after.params ?? [])),
      );

    return (
      <div class="rounded-md border bg-[var(--background)] overflow-hidden">
        <div class="fn-card-head">
          <FnSignature
            prefix={<ChangeBadge kind={kind()} />}
            vis={visStr(cur().vis)}
            name={p.name}
            nameColor={kind() === "removed" ? "var(--del-fg)" : "var(--c-service)"}
            nameStrike={kind() === "removed"}
            params={cur().params ?? []}
            returnType={cur().return_type}
          />
          <div class="fn-card-actions">
            <span class="d-badge">{cur().ctx_kind}</span>
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{p.before && p.after ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={
                kind() === "removed"
                  ? baseSm().serviceMethod(p.nodeKind, p.crateName, p.serviceName, p.name)
                  : headSm().serviceMethod(p.nodeKind, p.crateName, p.serviceName, p.name)
              }
              isBase={kind() === "removed"}
            />
          </div>
        </div>

        <div class="px-3 py-2 flex flex-col gap-1.5">
          <Show when={sigChanged()}>
            <div class="mono text-[11px] rounded border px-2 py-1" style={{ background: "var(--del-bg)" }}>
              − ({(p.before?.params ?? []).map((x) => `${x.name}: ${x.ty}`).join(", ")}) -&gt;{" "}
              {p.before?.return_type} [{p.before?.ctx_kind}]
            </div>
          </Show>
          <Show when={(p.before?.rejection ?? null) !== (p.after?.rejection ?? null)}>
            <div class="flex flex-wrap items-center gap-2 mono text-[11.5px]">
              <span class="rule-tag">reject</span>
              <Show when={p.before?.rejection}>
                <span class="px-1.5 py-0.5 rounded" style={{ background: "var(--del-bg)" }}>
                  − {p.before!.rejection}
                </span>
              </Show>
              <Show when={p.after?.rejection}>
                <span class="px-1.5 py-0.5 rounded" style={{ background: "var(--add-bg)" }}>
                  + {p.after!.rejection}
                </span>
              </Show>
            </div>
          </Show>
          <Show when={stepDiff().length > 0}>
            <div class="flex flex-col gap-0.5 mono text-[11.5px]">
              <For each={stepDiff().filter((r) => showUnchanged() || r.st !== "same" || kind() !== "modified")}>
                {(r) => (
                  <div
                    class="flex items-baseline gap-2 px-1.5 py-0.5 rounded"
                    style={{
                      background:
                        r.st === "add"
                          ? "var(--add-bg)"
                          : r.st === "del"
                            ? "var(--del-bg)"
                            : undefined,
                    }}
                  >
                    <span class="w-3 font-bold text-center shrink-0">
                      {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                    </span>
                    <span class="rule-tag shrink-0">{r.step.kind.replace(/_/g, " ")}</span>
                    <span class="min-w-0 break-words">
                      <Show when={r.step.target_crate}>
                        <span class="text-[var(--subtle)]">{r.step.target_crate}::</span>
                      </Show>
                      <strong>{r.step.target}</strong>::{r.step.method}
                    </span>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </div>

        <Show when={(cur().called_by?.length ?? 0) > 0}>
          <div class="px-2.5 sm:px-3 py-1.5 border-t bg-[var(--surface)]/40 flex flex-wrap items-center gap-1.5 mono text-[11px]">
            <span class="text-[var(--subtle)] text-[10.5px]">called by</span>
            <For each={cur().called_by}>
              {(u) => (
                <span class="caller-chip">
                  {u.caller_crate}::{u.caller_name}
                </span>
              )}
            </For>
          </div>
        </Show>

        <Show when={srcOpen() && hasSrc()}>
          <div class="px-3 py-2.5 border-t bg-[var(--background)]">
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={
                    (kind() === "removed"
                      ? baseSm().serviceMethod(p.nodeKind, p.crateName, p.serviceName, p.name)
                      : headSm().serviceMethod(p.nodeKind, p.crateName, p.serviceName, p.name)
                    )?.start_line ?? 1
                  }
                />
              }
            >
              <SourceDiffViewer before={baseSrc()!} after={headSrc()!} />
            </Show>
          </div>
        </Show>
      </div>
    );
  }

  function ServiceDiffSection(p: { entry: ChangedServiceEntry }) {
    const s = () => p.entry.after ?? p.entry.before!;
    const opNames = createMemo(() => {
      const set = new Set<string>([
        ...Object.keys(p.entry.before?.operations ?? {}),
        ...Object.keys(p.entry.after?.operations ?? {}),
      ]);
      return Array.from(set)
        .sort()
        .filter((n) => {
          if (showUnchanged() || p.entry.kind !== "modified") return true;
          return !deepEq(
            p.entry.before?.operations?.[n] ?? null,
            p.entry.after?.operations?.[n] ?? null,
          );
        });
    });
    const queryNames = createMemo(() => {
      const set = new Set<string>([
        ...Object.keys(p.entry.before?.queries ?? {}),
        ...Object.keys(p.entry.after?.queries ?? {}),
      ]);
      return Array.from(set)
        .sort()
        .filter((n) => {
          if (showUnchanged() || p.entry.kind !== "modified") return true;
          return !deepEq(
            p.entry.before?.queries?.[n] ?? null,
            p.entry.after?.queries?.[n] ?? null,
          );
        });
    });

    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              service
            </span>
            <span class="text-[16px] font-bold" style={{ color: "var(--c-service)" }}>
              {p.entry.name}
            </span>
            <span class="d-badge">{s().kind}</span>
            <span class="d-badge">{p.entry.crateName}</span>
          </div>
          <GithubSourceLink
            payload={props.payload}
            loc={
              p.entry.kind === "removed"
                ? baseSm().service(p.entry.crateName, p.entry.name)
                : headSm().service(p.entry.crateName, p.entry.name)
            }
            isBase={p.entry.kind === "removed"}
          />
        </header>
        <div class="p-2.5 sm:p-4 flex flex-col gap-3 sm:gap-4">
          <Show when={opNames().length > 0}>
            <div class="flex flex-col gap-2">
              <div class="mono text-[11px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Operations ({opNames().length})
              </div>
              <For each={opNames()}>
                {(n) => (
                  <ServiceMethodDiffCard
                    crateName={p.entry.crateName}
                    serviceName={p.entry.name}
                    nodeKind="svc_op"
                    name={n}
                    before={p.entry.before?.operations?.[n] ?? null}
                    after={p.entry.after?.operations?.[n] ?? null}
                  />
                )}
              </For>
            </div>
          </Show>
          <Show when={queryNames().length > 0}>
            <div class="flex flex-col gap-2">
              <div class="mono text-[11px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Queries ({queryNames().length})
              </div>
              <For each={queryNames()}>
                {(n) => (
                  <ServiceMethodDiffCard
                    crateName={p.entry.crateName}
                    serviceName={p.entry.name}
                    nodeKind="svc_query"
                    name={n}
                    before={p.entry.before?.queries?.[n] ?? null}
                    after={p.entry.after?.queries?.[n] ?? null}
                  />
                )}
              </For>
            </div>
          </Show>
        </div>
      </article>
    );
  }

  function EffectDiffSection(p: { entry: ChangedEffectEntry }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const ef = () => (p.entry.after ?? p.entry.before)!;
    const smKey = () => `effect:${p.entry.crateName}::${p.entry.name}`;
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    const fmtAuthz = (a: { kind: string; object?: string | null; action?: string | null; actor?: string | null }) =>
      a.actor
        ? `${a.kind}(${a.actor})`
        : a.object && a.action
          ? `${a.kind}(${a.object}, ${a.action})`
          : `${a.kind}(${a.object ?? a.action ?? ""})`;

    const authzDiff = createMemo(() => {
      const bList = (p.entry.before?.stages ?? []).flatMap((s) => (s.authz ?? []).map(fmtAuthz));
      const aList = (p.entry.after?.stages ?? []).flatMap((s) => (s.authz ?? []).map(fmtAuthz));
      const bSet = new Set(bList);
      const aSet = new Set(aList);
      const out: Array<{ st: "add" | "del" | "same"; text: string }> = [];
      for (const x of bList) if (!aSet.has(x)) out.push({ st: "del", text: x });
      for (const x of aList) out.push({ st: bSet.has(x) ? "same" : "add", text: x });
      return out;
    });

    const triggerDiff = createMemo(() => {
      const fmt = (t: { trigger_struct: string; subscriber?: string | null; events?: string[] }) =>
        `${(t.events && t.events.length > 0 ? t.events.join(", ") : "*")} (via ${t.trigger_struct})`;
      const bList = (p.entry.before?.triggered_by ?? []).map(fmt);
      const aList = (p.entry.after?.triggered_by ?? []).map(fmt);
      const bSet = new Set(bList);
      const aSet = new Set(aList);
      const out: Array<{ st: "add" | "del" | "same"; text: string }> = [];
      for (const x of bList) if (!aSet.has(x)) out.push({ st: "del", text: x });
      for (const x of aList) out.push({ st: bSet.has(x) ? "same" : "add", text: x });
      return out;
    });

    const stepDiff = createMemo(() => {
      const bList = (p.entry.before?.stages ?? []).flatMap((st) =>
        (st.steps ?? []).map((s) => ({ stage: st.kind, step: s })),
      );
      const aList = (p.entry.after?.stages ?? []).flatMap((st) =>
        (st.steps ?? []).map((s) => ({ stage: st.kind, step: s })),
      );
      const keyOf = (x: { stage: string; step: ServiceCallStep }) =>
        `${x.stage}|${formatStepKey(x.step)}`;
      const bSet = new Set(bList.map(keyOf));
      const aSet = new Set(aList.map(keyOf));
      const out: Array<{ st: "add" | "del" | "same"; stage: string; step: ServiceCallStep }> = [];
      for (const x of bList) if (!aSet.has(keyOf(x))) out.push({ st: "del", ...x });
      for (const x of aList) out.push({ st: bSet.has(keyOf(x)) ? "same" : "add", ...x });
      return out;
    });

    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              effect
            </span>
            <span class="text-[15px] sm:text-[16px] font-bold" style={{ color: "var(--c-effect)" }}>
              {p.entry.name}
            </span>
            <span class="d-badge effect">{ef().host}</span>
            <span class="d-badge">{ef().io}</span>
            <Show when={ef().pause === "may_pause"}>
              <span class="d-badge">may_pause</span>
            </Show>
            <span class="d-badge">{p.entry.crateName}</span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{baseSrc() && headSrc() ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={
                p.entry.kind === "removed"
                  ? baseSm().effect(p.entry.crateName, p.entry.name)
                  : headSm().effect(p.entry.crateName, p.entry.name)
              }
              isBase={p.entry.kind === "removed"}
            />
          </div>
        </header>

        <div class="p-2.5 sm:p-4 flex flex-col gap-3">
          <Show when={ef().effect_name}>
            <div class="mono text-[11px] text-[var(--muted-foreground)] break-all">
              "{ef().effect_name}"
            </div>
          </Show>
          <Show when={authzDiff().length > 0}>
            <div class="flex flex-col gap-1 mono text-[11px]">
              <div class="text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Authz
              </div>
              <For each={authzDiff().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
                {(r) => (
                  <div
                    class="px-2 py-1 rounded border break-words"
                    style={{
                      background:
                        r.st === "add"
                          ? "var(--add-bg)"
                          : r.st === "del"
                            ? "var(--del-bg)"
                            : "var(--surface)",
                    }}
                  >
                    <span class="font-bold mr-1.5">
                      {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                    </span>
                    {r.text}
                  </div>
                )}
              </For>
            </div>
          </Show>
          <Show when={triggerDiff().length > 0}>
            <div class="flex flex-col gap-1 mono text-[11px]">
              <div class="text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Triggered by
              </div>
              <For each={triggerDiff().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
                {(r) => (
                  <div
                    class="px-2 py-1 rounded border break-words"
                    style={{
                      background:
                        r.st === "add"
                          ? "var(--add-bg)"
                          : r.st === "del"
                            ? "var(--del-bg)"
                            : "var(--surface)",
                    }}
                  >
                    <span class="font-bold mr-1.5">
                      {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                    </span>
                    {r.text}
                  </div>
                )}
              </For>
            </div>
          </Show>
          <Show when={stepDiff().length > 0}>
            <div class="flex flex-col gap-1 mono text-[11.5px]">
              <div class="text-[10.5px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Steps
              </div>
              <For each={stepDiff().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
                {(r) => (
                  <div
                    class="flex items-baseline gap-1.5 px-1.5 py-0.5 rounded"
                    style={{
                      background:
                        r.st === "add"
                          ? "var(--add-bg)"
                          : r.st === "del"
                            ? "var(--del-bg)"
                            : undefined,
                    }}
                  >
                    <span class="w-3 font-bold text-center shrink-0">
                      {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                    </span>
                    <span class="rule-tag shrink-0">{r.stage}</span>
                    <span class="rule-tag shrink-0">{r.step.kind.replace(/_/g, " ")}</span>
                    <span class="sig-wrap">
                      <Show when={r.step.target_crate}>
                        <span class="text-[var(--subtle)]">{r.step.target_crate}::</span>
                      </Show>
                      <strong>{r.step.target}</strong>::{r.step.method}
                    </span>
                  </div>
                )}
              </For>
            </div>
          </Show>
          <Show when={srcOpen() && hasSrc()}>
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={
                    (p.entry.kind === "removed"
                      ? baseSm().effect(p.entry.crateName, p.entry.name)
                      : headSm().effect(p.entry.crateName, p.entry.name)
                    )?.start_line ?? 1
                  }
                />
              }
            >
              <SourceDiffViewer before={baseSrc()!} after={headSrc()!} />
            </Show>
          </Show>
        </div>
      </article>
    );
  }

  function EntrypointDiffSection(p: { entry: ChangedEntrypointEntry }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const ep = () => (p.entry.after ?? p.entry.before)!;
    const smKey = () => `entrypoint:${p.entry.crateName}::${p.entry.name}`;
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    const stepDiff = createMemo(() => {
      const bSteps = p.entry.before?.steps ?? [];
      const aSteps = p.entry.after?.steps ?? [];
      const bSet = new Set(bSteps.map(formatStepKey));
      const aSet = new Set(aSteps.map(formatStepKey));
      const out: Array<{ st: "add" | "del" | "same"; step: ServiceCallStep }> = [];
      for (const s of bSteps) if (!aSet.has(formatStepKey(s))) out.push({ st: "del", step: s });
      for (const s of aSteps) out.push({ st: bSet.has(formatStepKey(s)) ? "same" : "add", step: s });
      return out;
    });

    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              {ep().kind.replace(/_/g, " ")}
            </span>
            <span class="text-[15px] sm:text-[16px] font-bold" style={{ color: "var(--accent)" }}>
              {p.entry.name}
            </span>
            <span class="d-badge">{p.entry.crateName}</span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{baseSrc() && headSrc() ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={
                p.entry.kind === "removed"
                  ? baseSm().entrypoint(p.entry.crateName, p.entry.name)
                  : headSm().entrypoint(p.entry.crateName, p.entry.name)
              }
              isBase={p.entry.kind === "removed"}
            />
          </div>
        </header>
        <div class="p-2.5 sm:p-4 flex flex-col gap-2.5">
          <FnSignature
            vis=""
            name={p.entry.name}
            nameColor="var(--accent)"
            params={ep().params ?? []}
            returnType={ep().return_type}
          />
          <Show when={stepDiff().length > 0}>
            <div class="flex flex-col gap-1 mono text-[11.5px]">
              <For each={stepDiff().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
                {(r) => (
                  <div
                    class="flex items-baseline gap-1.5 px-1.5 py-0.5 rounded"
                    style={{
                      background:
                        r.st === "add"
                          ? "var(--add-bg)"
                          : r.st === "del"
                            ? "var(--del-bg)"
                            : undefined,
                    }}
                  >
                    <span class="w-3 font-bold text-center shrink-0">
                      {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                    </span>
                    <span class="rule-tag shrink-0">{r.step.kind.replace(/_/g, " ")}</span>
                    <span class="sig-wrap">
                      <Show when={r.step.target_crate}>
                        <span class="text-[var(--subtle)]">{r.step.target_crate}::</span>
                      </Show>
                      <strong>{r.step.target}</strong>::{r.step.method}
                    </span>
                  </div>
                )}
              </For>
            </div>
          </Show>
          <Show when={srcOpen() && hasSrc()}>
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={
                    (p.entry.kind === "removed"
                      ? baseSm().entrypoint(p.entry.crateName, p.entry.name)
                      : headSm().entrypoint(p.entry.crateName, p.entry.name)
                    )?.start_line ?? 1
                  }
                />
              }
            >
              <SourceDiffViewer before={baseSrc()!} after={headSrc()!} />
            </Show>
          </Show>
        </div>
      </article>
    );
  }

  function LedgerTemplateDiffSection(p: { entry: ChangedLedgerTplEntry }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const tpl = () => (p.entry.after ?? p.entry.before)!;
    const smKey = () => `ledger_tpl:${p.entry.crateName}::${p.entry.code}`;
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    const fmtLeg = (e: LedgerPostingEntry) => {
      const dir = e.direction === "DEBIT" ? "DR" : e.direction === "CREDIT" ? "CR" : e.direction;
      const u = e.units ? ` (${e.units})` : "";
      const c = e.currency ? ` [${e.currency}]` : "";
      return `${dir} [${e.layer}] ${e.account}${u}${c}`;
    };

    const legRows = createMemo(() => {
      const bList = (p.entry.before?.entries ?? []).map(fmtLeg);
      const aList = (p.entry.after?.entries ?? []).map(fmtLeg);
      const bSet = new Set(bList);
      const aSet = new Set(aList);
      const out: Array<{ st: "add" | "del" | "same"; text: string }> = [];
      for (const x of bList) if (!aSet.has(x)) out.push({ st: "del", text: x });
      for (const x of aList) out.push({ st: bSet.has(x) ? "same" : "add", text: x });
      return out;
    });

    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              tx_template
            </span>
            <span class="text-[15px] sm:text-[16px] font-bold">{p.entry.code}</span>
            <Show when={tpl().side}>
              <span class="d-badge">{tpl().side}</span>
            </Show>
            <span class="d-badge">{p.entry.crateName}</span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{baseSrc() && headSrc() ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={
                p.entry.kind === "removed"
                  ? baseSm().ledgerTemplate(p.entry.crateName, p.entry.code)
                  : headSm().ledgerTemplate(p.entry.crateName, p.entry.code)
              }
              isBase={p.entry.kind === "removed"}
            />
          </div>
        </header>
        <div class="p-2.5 sm:p-4 flex flex-col gap-1.5 mono text-[11.5px]">
          <For each={legRows().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
            {(r) => (
              <div
                class="px-2 py-1 rounded border break-words"
                style={{
                  background:
                    r.st === "add"
                      ? "var(--add-bg)"
                      : r.st === "del"
                        ? "var(--del-bg)"
                        : "var(--surface)",
                }}
              >
                <span class="font-bold mr-1.5">
                  {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                </span>
                {r.text}
              </div>
            )}
          </For>
          <Show when={srcOpen() && hasSrc()}>
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={
                    (p.entry.kind === "removed"
                      ? baseSm().ledgerTemplate(p.entry.crateName, p.entry.code)
                      : headSm().ledgerTemplate(p.entry.crateName, p.entry.code)
                    )?.start_line ?? 1
                  }
                />
              }
            >
              <SourceDiffViewer before={baseSrc()!} after={headSrc()!} />
            </Show>
          </Show>
        </div>
      </article>
    );
  }

  function VelocityLimitDiffSection(p: { entry: ChangedVelocityEntry }) {
    const fmt = (v: VelocityLimitModel) =>
      `${v.direction} [${v.layer}] <= ${v.amount}${v.condition ? ` (${v.condition})` : ""}`;
    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              velocity_limit
            </span>
            <span class="text-[15px] sm:text-[16px] font-bold">{p.entry.name}</span>
            <span class="d-badge">{p.entry.crateName}</span>
          </div>
          <GithubSourceLink
            payload={props.payload}
            loc={
              p.entry.kind === "removed"
                ? baseSm().velocityLimit(p.entry.crateName, p.entry.name)
                : headSm().velocityLimit(p.entry.crateName, p.entry.name)
            }
            isBase={p.entry.kind === "removed"}
          />
        </header>
        <div class="p-2.5 sm:p-4 flex flex-col gap-1 mono text-[11.5px]">
          <Show when={p.entry.before}>
            {(b) => (
              <div class="px-2 py-1 rounded border" style={{ background: "var(--del-bg)" }}>
                − {fmt(b())}
              </div>
            )}
          </Show>
          <Show when={p.entry.after}>
            {(a) => (
              <div class="px-2 py-1 rounded border" style={{ background: "var(--add-bg)" }}>
                + {fmt(a())}
              </div>
            )}
          </Show>
        </div>
      </article>
    );
  }

  function PlanDiffSection(p: { entry: ChangedPlanEntry }) {
    const [srcOpen, setSrcOpen] = createSignal(false);
    const pl = () => (p.entry.after ?? p.entry.before)!;
    const smKey = () => `plan::${p.entry.name}`;
    const baseSrc = () => props.payload.base_sources?.[smKey()] ?? null;
    const headSrc = () => props.payload.sources?.[smKey()] ?? null;
    const hasSrc = () => Boolean(baseSrc() || headSrc());

    const phaseRows = createMemo(() => {
      const fmt = (ph: {
        name: string;
        blocking: boolean;
        effect_crate?: string | null;
        effect?: string | null;
        after?: string[];
      }) => {
        const eff = ph.effect ? ` -> ${ph.effect_crate ? `${ph.effect_crate}::` : ""}${ph.effect}` : "";
        const aft = ph.after && ph.after.length > 0 ? ` after [${ph.after.join(", ")}]` : "";
        return `${ph.name} [${ph.blocking ? "blocking" : "non-blocking"}]${eff}${aft}`;
      };
      const bList = (p.entry.before?.phases ?? []).map(fmt);
      const aList = (p.entry.after?.phases ?? []).map(fmt);
      const bSet = new Set(bList);
      const aSet = new Set(aList);
      const out: Array<{ st: "add" | "del" | "same"; text: string }> = [];
      for (const x of bList) if (!aSet.has(x)) out.push({ st: "del", text: x });
      for (const x of aList) out.push({ st: bSet.has(x) ? "same" : "add", text: x });
      return out;
    });

    return (
      <article class="rounded-lg border bg-[var(--background)] overflow-hidden mb-6">
        <header class="flex flex-wrap items-center justify-between gap-2 px-3 py-2.5 sm:px-4 sm:py-3 bg-[var(--surface)] border-b">
          <div class="flex items-center gap-2 mono flex-wrap min-w-0">
            <ChangeBadge kind={p.entry.kind} />
            <span class="text-[12px]" style={{ color: "var(--c-kw)" }}>
              plan
            </span>
            <span class="text-[15px] sm:text-[16px] font-bold" style={{ color: "var(--c-effect)" }}>
              {p.entry.name}
            </span>
            <span class="d-badge">{pl().crate_name}</span>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <Show when={hasSrc()}>
              <button
                type="button"
                class={`disclosure-btn ${srcOpen() ? "open" : ""}`}
                onClick={() => setSrcOpen((v) => !v)}
              >
                <span>{srcOpen() ? "▾" : "▸"}</span>
                <span>{baseSrc() && headSrc() ? "Source diff" : "Source"}</span>
              </button>
            </Show>
            <GithubSourceLink
              payload={props.payload}
              loc={p.entry.kind === "removed" ? baseSm().plan(p.entry.name) : headSm().plan(p.entry.name)}
              isBase={p.entry.kind === "removed"}
            />
          </div>
        </header>
        <div class="p-2.5 sm:p-4 flex flex-col gap-2 mono text-[11.5px]">
          <For each={phaseRows().filter((r) => showUnchanged() || r.st !== "same" || p.entry.kind !== "modified")}>
            {(r) => (
              <div
                class="px-2 py-1 rounded border break-words"
                style={{
                  background:
                    r.st === "add"
                      ? "var(--add-bg)"
                      : r.st === "del"
                        ? "var(--del-bg)"
                        : "var(--surface)",
                }}
              >
                <span class="font-bold mr-1.5">
                  {r.st === "add" ? "+" : r.st === "del" ? "−" : "·"}
                </span>
                {r.text}
              </div>
            )}
          </For>
          <Show when={srcOpen() && hasSrc()}>
            <Show
              when={baseSrc() && headSrc()}
              fallback={
                <SourceCodeViewer
                  code={(headSrc() ?? baseSrc())!}
                  startLine={
                    (p.entry.kind === "removed"
                      ? baseSm().plan(p.entry.name)
                      : headSm().plan(p.entry.name)
                    )?.start_line ?? 1
                  }
                />
              }
            >
              <SourceDiffViewer before={baseSrc()!} after={headSrc()!} />
            </Show>
          </Show>
        </div>
      </article>
    );
  }

  return (
    <div class="ide-shell">
      {/* Top Bar (Focused on PR Diff only — no Full Atlas tab) */}
      <header class="ide-topbar">
        <button
          type="button"
          class="ide-menu-btn hidden items-center justify-center w-8 h-8 rounded border bg-[var(--background)] cursor-pointer shrink-0"
          aria-label="Open menu"
          onClick={() => setMobileMenuOpen((v) => !v)}
        >
          <Menu size={16} />
        </button>

        <div class="inline-flex items-center gap-1.5 mono font-bold text-[13px] min-w-0">
          <span class="w-2 h-2 rounded-xs bg-[var(--accent)] inline-block shrink-0" />
          <span class="truncate">{props.payload.repo_name}</span>
          <span class="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded border bg-[var(--hover-bg)] text-[10.5px] font-medium text-[var(--muted-foreground)]">
            <span>{props.payload.base_ref}</span>
            <span>→</span>
            <span>{props.payload.head_ref}</span>
          </span>
        </div>

        <div class="flex-1 min-w-1" />

        <div class="inline-flex p-0.5 rounded border bg-[var(--background)] mono text-[11.5px]">
          <button
            type="button"
            class={`px-2 py-0.5 rounded cursor-pointer ${tab() === "diff" ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold" : "text-[var(--muted-foreground)]"}`}
            onClick={() => setTab("diff")}
          >
            Diff ({totalChanged()})
          </button>
          <button
            type="button"
            class={`px-2 py-0.5 rounded cursor-pointer ${tab() === "raw" ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold" : "text-[var(--muted-foreground)]"}`}
            onClick={() => setTab("raw")}
          >
            .archetype
          </button>
        </div>

        <Show when={tab() === "diff"}>
          <button
            type="button"
            onClick={() => setShowUnchanged((v) => !v)}
            class={`hidden md:inline-flex items-center h-7 px-2 rounded border mono text-[11px] cursor-pointer ${showUnchanged() ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--background)] text-[var(--muted-foreground)]"}`}
          >
            {showUnchanged() ? "Full context" : "Changes only"}
          </button>
        </Show>

        <button
          type="button"
          onClick={copyRaw}
          class="hidden sm:inline-flex items-center gap-1 h-7 px-2 rounded border bg-[var(--background)] hover:bg-[var(--hover-bg)] mono text-[11px] cursor-pointer"
        >
          <Show when={copied()} fallback={<Copy size={12} />}>
            <Check size={12} style={{ color: "var(--add-fg)" }} />
          </Show>
          <span>{copied() ? "Copied" : "Copy LLM"}</span>
        </button>

        <button
          type="button"
          onClick={props.onToggleDark}
          title="Toggle theme"
          class="inline-flex items-center justify-center w-8 h-7 rounded border bg-[var(--background)] text-[var(--muted-foreground)] cursor-pointer shrink-0"
        >
          <Show when={props.dark()} fallback={<Moon size={14} />}>
            <Sun size={14} />
          </Show>
        </button>
      </header>

      {/* Workspace */}
      <div class="ide-workspace">
        <div
          class={`ide-drawer-backdrop ${mobileMenuOpen() ? "open lg:hidden" : ""}`}
          onClick={() => setMobileMenuOpen(false)}
        />

        {/* Left Sidebar: Changed Items */}
        <aside class={`ide-sidebar ${mobileMenuOpen() ? "mobile-open" : ""}`}>
          <div class="flex items-center justify-between px-3 py-2 border-b mono text-[11px] font-bold uppercase tracking-wider text-[var(--subtle)]">
            <span>Changed ({totalChanged()})</span>
            <button
              type="button"
              class="ide-menu-btn hidden items-center justify-center w-6 h-6 rounded border bg-[var(--background)] cursor-pointer"
              onClick={() => setMobileMenuOpen(false)}
            >
              <X size={13} />
            </button>
          </div>
          <div class="flex-1 overflow-y-auto p-1.5 flex flex-col gap-0.5">
            <button
              type="button"
              onClick={() => {
                setTab("diff");
                setSelectedId("all");
                setMobileMenuOpen(false);
              }}
              class={`flex items-center justify-between px-2 py-1.5 rounded mono text-[11.5px] cursor-pointer ${
                selectedId() === "all" && tab() === "diff"
                  ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                  : "hover:bg-[var(--hover-bg)]"
              }`}
            >
              <span>All changes</span>
              <span class="text-[10.5px] opacity-75">{totalChanged()}</span>
            </button>

            <Show when={changed().entities.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Entities ({changed().entities.length})
              </div>
              <For each={changed().entities}>
                {(e) => {
                  const id = `entity:${e.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={e.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{e.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{e.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().services.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Services ({changed().services.length})
              </div>
              <For each={changed().services}>
                {(s) => {
                  const id = `service:${s.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={s.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{s.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{s.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().effects.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Effects ({changed().effects.length})
              </div>
              <For each={changed().effects}>
                {(ef) => {
                  const id = `effect:${ef.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={ef.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{ef.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{ef.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().entrypoints.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                API ({changed().entrypoints.length})
              </div>
              <For each={changed().entrypoints}>
                {(ep) => {
                  const id = `entrypoint:${ep.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={ep.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{ep.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{ep.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().plans.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Plans ({changed().plans.length})
              </div>
              <For each={changed().plans}>
                {(pl) => {
                  const id = `plan:${pl.name}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={pl.kind} />
                      <span class="truncate">{pl.name}</span>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().ledgerTemplates.length + changed().velocityLimits.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Ledger ({changed().ledgerTemplates.length + changed().velocityLimits.length})
              </div>
              <For each={changed().ledgerTemplates}>
                {(lt) => {
                  const id = `ledger_tpl:${lt.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={lt.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{lt.code}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{lt.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
              <For each={changed().velocityLimits}>
                {(vl) => {
                  const id = `velocity:${vl.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={vl.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{vl.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{vl.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().values.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Values ({changed().values.length})
              </div>
              <For each={changed().values}>
                {(v) => {
                  const id = `value:${v.key}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={v.kind} />
                      <div class="min-w-0 flex-1">
                        <div class="truncate">{v.name}</div>
                        <div class="text-[10px] text-[var(--subtle)] truncate">{v.crateName}</div>
                      </div>
                    </button>
                  );
                }}
              </For>
            </Show>

            <Show when={changed().tables.length > 0}>
              <div class="px-2 pt-3 pb-1 text-[10px] font-bold uppercase tracking-wider text-[var(--subtle)]">
                Migrations ({changed().tables.length})
              </div>
              <For each={changed().tables}>
                {(t) => {
                  const id = `table:${t.name}`;
                  return (
                    <button
                      type="button"
                      onClick={() => {
                        setTab("diff");
                        setSelectedId(id);
                        setMobileMenuOpen(false);
                      }}
                      class={`flex items-center gap-1.5 px-2 py-1.5 rounded text-left mono text-[11.5px] cursor-pointer ${
                        selectedId() === id
                          ? "bg-[var(--accent-bg)] text-[var(--accent)] font-semibold"
                          : "hover:bg-[var(--hover-bg)]"
                      }`}
                    >
                      <ChangeBadge kind={t.kind} />
                      <span class="truncate">{t.name}</span>
                    </button>
                  );
                }}
              </For>
            </Show>
          </div>
        </aside>

        {/* Main Diff Content */}
        <main class="ide-main">
          <div class="ide-main-inner">
            <Show
              when={tab() === "diff"}
              fallback={
                <div class="rounded-md border bg-[var(--background)] overflow-hidden">
                  <div class="flex items-center justify-between px-3 py-2 bg-[var(--code-bg)] border-b mono text-[12px]">
                    <span class="font-bold">diff.archetype</span>
                    <button
                      type="button"
                      onClick={copyRaw}
                      class="inline-flex items-center gap-1 h-7 px-2.5 rounded border bg-[var(--background)] cursor-pointer text-[11.5px]"
                    >
                      <Show when={copied()} fallback={<Copy size={12} />}>
                        <Check size={12} style={{ color: "var(--add-fg)" }} />
                      </Show>
                      <span>{copied() ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                  <pre class="p-3 mono text-[11.5px] leading-relaxed overflow-x-auto m-0">
                    <For each={props.payload.raw_text.split(/\r?\n/)}>
                      {(line) => {
                        const tr = line.trimStart();
                        const bg = tr.startsWith("+ ")
                          ? "var(--add-bg)"
                          : tr.startsWith("- ")
                            ? "var(--del-bg)"
                            : undefined;
                        return (
                          <div style={{ background: bg }}>
                            <ArchetypeRawLine payload={props.payload} line={line} />
                          </div>
                        );
                      }}
                    </For>
                  </pre>
                </div>
              }
            >
              <div class="flex flex-wrap items-center gap-1.5 sm:gap-2 mb-4 pb-3 border-b mono text-[11.5px] sm:text-[12px]">
                <span class="d-badge">{changed().entities.length} entities</span>
                <Show when={changed().services.length > 0}>
                  <span class="d-badge service">{changed().services.length} services</span>
                </Show>
                <Show when={changed().effects.length > 0}>
                  <span class="d-badge effect">{changed().effects.length} effects</span>
                </Show>
                <Show when={changed().entrypoints.length > 0}>
                  <span class="d-badge">{changed().entrypoints.length} api</span>
                </Show>
                <Show when={changed().plans.length > 0}>
                  <span class="d-badge effect">{changed().plans.length} plans</span>
                </Show>
                <Show when={changed().ledgerTemplates.length + changed().velocityLimits.length > 0}>
                  <span class="d-badge">
                    {changed().ledgerTemplates.length + changed().velocityLimits.length} ledger
                  </span>
                </Show>
                <span class="d-badge">{changed().values.length} values</span>
                <span class="d-badge">{changed().tables.length} tables</span>
                <button
                  type="button"
                  onClick={() => setShowUnchanged((v) => !v)}
                  class={`md:hidden inline-flex items-center px-2 py-0.5 rounded border mono text-[10.5px] cursor-pointer ${showUnchanged() ? "bg-[var(--accent-bg)] border-[var(--accent-border)] text-[var(--accent)] font-semibold" : "bg-[var(--background)] text-[var(--muted-foreground)]"}`}
                >
                  {showUnchanged() ? "Full context" : "Changes only"}
                </button>
                <Show when={props.payload.base_ref}>
                  <span class="text-[var(--subtle)] text-[10.5px] sm:text-[11px] sm:ml-auto break-all">
                    {props.payload.base_ref} → {props.payload.head_ref}
                  </span>
                </Show>
              </div>

              <Show
                when={totalChanged() > 0}
                fallback={
                  <div class="rounded-md border p-8 text-center mono text-[12px] text-[var(--muted-foreground)]">
                    No domain or migration changes detected.
                  </div>
                }
              >
                <For
                  each={changed().entities.filter(
                    (e) => selectedId() === "all" || selectedId() === `entity:${e.key}`,
                  )}
                >
                  {(entry) => <EntityDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().services.filter(
                    (s) => selectedId() === "all" || selectedId() === `service:${s.key}`,
                  )}
                >
                  {(entry) => <ServiceDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().effects.filter(
                    (ef) => selectedId() === "all" || selectedId() === `effect:${ef.key}`,
                  )}
                >
                  {(entry) => <EffectDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().entrypoints.filter(
                    (ep) => selectedId() === "all" || selectedId() === `entrypoint:${ep.key}`,
                  )}
                >
                  {(entry) => <EntrypointDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().plans.filter(
                    (pl) => selectedId() === "all" || selectedId() === `plan:${pl.name}`,
                  )}
                >
                  {(entry) => <PlanDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().ledgerTemplates.filter(
                    (lt) => selectedId() === "all" || selectedId() === `ledger_tpl:${lt.key}`,
                  )}
                >
                  {(entry) => <LedgerTemplateDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().velocityLimits.filter(
                    (vl) => selectedId() === "all" || selectedId() === `velocity:${vl.key}`,
                  )}
                >
                  {(entry) => <VelocityLimitDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().values.filter(
                    (v) => selectedId() === "all" || selectedId() === `value:${v.key}`,
                  )}
                >
                  {(entry) => <ValueDiffSection entry={entry} />}
                </For>

                <For
                  each={changed().tables.filter(
                    (t) => selectedId() === "all" || selectedId() === `table:${t.name}`,
                  )}
                >
                  {(entry) => <TableDiffSection entry={entry} />}
                </For>
              </Show>
            </Show>
          </div>
        </main>
      </div>
    </div>
  );
}
