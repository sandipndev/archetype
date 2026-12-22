import { For, Show, createSignal } from "solid-js";
import { Check, Copy, ExternalLink, FileCode2, X } from "lucide-solid";
import type { InspectorTarget, SourceLoc, UiPayload } from "../types";
import { buildGithubUrl, buildVscodeUrl, diffBadgeClass, diffPrefix } from "../helpers";

interface Props {
  payload: UiPayload;
  target: InspectorTarget | null;
  onClose: () => void;
}

export function InspectorDrawer(props: Props) {
  const [copied, setCopied] = createSignal<string | null>(null);

  const copyText = async (txt: string) => {
    try {
      await navigator.clipboard.writeText(txt);
      setCopied(txt);
      setTimeout(() => setCopied(null), 1400);
    } catch {
      // ignore clipboard errors in restricted file:// contexts
    }
  };

  const renderLoc = (label: string, loc: SourceLoc, refOverride?: string | null) => {
    const pathStr = `${loc.file}:${loc.start_line}-${loc.end_line}`;
    const gh = buildGithubUrl(props.payload, loc, refOverride);
    const vsc = buildVscodeUrl(props.payload, loc);
    return (
      <div class="rounded-md border bg-[var(--sidebar)] p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[11px] font-semibold uppercase tracking-wide text-[var(--muted-foreground)]">
            {label}
          </span>
          <button
            type="button"
            class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] hover:bg-[var(--muted)]"
            onClick={() => copyText(pathStr)}
          >
            <Show when={copied() === pathStr} fallback={<Copy class="h-3 w-3" />}>
              <Check class="h-3 w-3 text-[var(--success)]" />
            </Show>
            Copy
          </button>
        </div>
        <div class="font-mono text-xs break-all text-[var(--foreground)]">{pathStr}</div>
        <div class="flex flex-wrap gap-2 pt-0.5">
          <Show when={vsc}>
            <a
              href={vsc!}
              class="inline-flex items-center gap-1 rounded border bg-[var(--card)] px-2 py-1 text-[11px] font-medium hover:border-[var(--primary)] hover:text-[var(--primary)]"
            >
              <FileCode2 class="h-3 w-3" />
              VS Code
            </a>
          </Show>
          <Show when={gh}>
            <a
              href={gh!}
              target="_blank"
              rel="noreferrer"
              class="inline-flex items-center gap-1 rounded border bg-[var(--card)] px-2 py-1 text-[11px] font-medium hover:border-[var(--primary)] hover:text-[var(--primary)]"
            >
              <ExternalLink class="h-3 w-3" />
              GitHub
            </a>
          </Show>
        </div>
      </div>
    );
  };

  return (
    <Show when={props.target}>
      {(t) => (
        <aside class="fixed right-0 top-12 bottom-0 z-30 w-96 max-w-full border-l bg-[var(--card)] shadow-xl flex flex-col">
          <div class="flex items-start justify-between gap-2 border-b px-4 py-3">
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <Show when={t().diffState}>
                  <span
                    class={`inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] font-mono font-semibold uppercase ${diffBadgeClass(t().diffState)}`}
                  >
                    {diffPrefix(t().diffState)} {t().diffState}
                  </span>
                </Show>
                <Show when={t().badge}>
                  <span class="rounded bg-[var(--muted)] px-1.5 py-0.5 text-[10px] font-mono text-[var(--muted-foreground)]">
                    {t().badge}
                  </span>
                </Show>
              </div>
              <h3 class="mt-1 truncate text-sm font-semibold">{t().title}</h3>
              <Show when={t().subtitle}>
                <p class="truncate text-xs text-[var(--muted-foreground)]">{t().subtitle}</p>
              </Show>
            </div>
            <button
              type="button"
              class="rounded p-1 hover:bg-[var(--muted)]"
              onClick={props.onClose}
              title="Close inspector"
            >
              <X class="h-4 w-4" />
            </button>
          </div>

          <div class="flex-1 overflow-y-auto p-4 space-y-4">
            <div>
              <div class="text-[11px] font-semibold uppercase tracking-wide text-[var(--muted-foreground)] mb-1">
                Node ID
              </div>
              <div class="rounded border bg-[var(--sidebar)] px-2.5 py-1.5 font-mono text-xs break-all">
                {t().nodeId}
              </div>
            </div>

            <Show when={t().details && t().details!.length > 0}>
              <div>
                <div class="text-[11px] font-semibold uppercase tracking-wide text-[var(--muted-foreground)] mb-1.5">
                  Details
                </div>
                <ul class="space-y-1.5">
                  <For each={t().details}>
                    {(d) => (
                      <li class="rounded border bg-[var(--sidebar)] px-2.5 py-1.5 font-mono text-xs break-words">
                        {d}
                      </li>
                    )}
                  </For>
                </ul>
              </div>
            </Show>

            <div class="space-y-2.5">
              <div class="text-[11px] font-semibold uppercase tracking-wide text-[var(--muted-foreground)]">
                Sourcemap
              </div>
              <Show
                when={t().headLoc || t().baseLoc}
                fallback={
                  <p class="text-xs text-[var(--muted-foreground)]">
                    No direct source span recorded for this node.
                  </p>
                }
              >
                <Show when={t().headLoc}>
                  {(loc) => renderLoc(props.payload.mode === "diff" ? "Head (After)" : "Source", loc())}
                </Show>
                <Show when={t().baseLoc}>
                  {(loc) => renderLoc("Base (Before)", loc(), props.payload.diff?.base_ref)}
                </Show>
              </Show>
            </div>
          </div>
        </aside>
      )}
    </Show>
  );
}
