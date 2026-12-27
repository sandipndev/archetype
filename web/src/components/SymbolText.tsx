import { createMemo, For } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import {
  useWorkbench,
  type ResolvedSymbolTarget,
  type SymbolOrigin,
} from "@/lib/workbench";

export function navigateToSymbol(
  navigate: ReturnType<typeof useNavigate>,
  t: ResolvedSymbolTarget,
) {
  if (t.mode === "review-diff" && t.reviewId) {
    const view = t.view === "visual" ? "visual" : "diff";
    void navigate({
      to: "/reviews/$reviewId/diff/$",
      params: { reviewId: t.reviewId, _splat: t.relPath },
      search: view === "visual" ? { view: "visual" } : { view: "diff", line: t.line },
      hash: t.hash,
    });
  } else if (t.mode === "review-base" && t.reviewId) {
    const view = t.view === "visual" ? "visual" : "spec";
    void navigate({
      to: "/reviews/$reviewId/base/$",
      params: { reviewId: t.reviewId, _splat: t.relPath },
      search: view === "visual" ? { view: "visual" } : { view: "spec", line: t.line },
      hash: t.hash,
    });
  } else if (t.atlasId) {
    const view = t.view === "visual" ? "visual" : "spec";
    void navigate({
      to: "/atlases/$atlasId/spec/$",
      params: { atlasId: t.atlasId, _splat: t.relPath },
      search: view === "visual" ? { view: "visual" } : { view: "spec", line: t.line },
      hash: t.hash,
    });
  }
}

interface SymbolTextProps {
  text: string;
  relPath: string;
  origin: SymbolOrigin;
  class?: string;
}

// Match qualified paths like `core_payments::PaymentEndpointId`, `Status::Accepted`,
// or PascalCase type identifiers like `CreditFacilityId`, `TermValues`, `AccountingDate`.
const SYMBOL_SEG_RE =
  /(\b[a-z][a-z0-9_]*::[A-Z][A-Za-z0-9_]*(?:::[A-Z][A-Za-z0-9_]*)?\b|\b[A-Z][A-Za-z0-9_]*(?:::[A-Z][A-Za-z0-9_]*)?\b)/g;

interface Segment {
  text: string;
  isCandidate: boolean;
}

function splitSymbolSegments(text: string): Segment[] {
  const out: Segment[] = [];
  let last = 0;
  SYMBOL_SEG_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = SYMBOL_SEG_RE.exec(text)) !== null) {
    if (m.index > last) {
      out.push({ text: text.slice(last, m.index), isCandidate: false });
    }
    out.push({ text: m[0], isCandidate: true });
    last = m.index + m[0].length;
  }
  if (last < text.length) {
    out.push({ text: text.slice(last), isCandidate: false });
  }
  return out;
}

export function SymbolText(props: SymbolTextProps) {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const segments = createMemo(() => splitSymbolSegments(props.text));

  return (
    <span class={props.class}>
      <For each={segments()}>
        {(seg) => {
          if (!seg.isCandidate) return <>{seg.text}</>;

          const target = createMemo(() =>
            wb.resolveSymbolTarget(seg.text, props.relPath, props.origin),
          );

          const isLinkActive = () => wb.modKeyHeld() && !!target();

          return (
            <span
              class={
                isLinkActive()
                  ? "cursor-pointer underline decoration-[#4daafc]/80 hover:text-[#4daafc]"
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
              {seg.text}
            </span>
          );
        }}
      </For>
    </span>
  );
}
