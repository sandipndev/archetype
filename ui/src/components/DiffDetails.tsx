import { For, Show } from "solid-js";
import { parseDetailLine } from "../helpers";

interface Props {
  details: string[];
  compact?: boolean;
}

export function DiffDetails(props: Props) {
  return (
    <Show when={props.details.length > 0}>
      <div class={`mt-2 overflow-hidden rounded-md border bg-[var(--background)] divide-y font-mono ${props.compact ? "text-[11px]" : "text-xs"}`}>
        <For each={props.details}>
          {(raw) => {
            const p = parseDetailLine(raw);
            const rowBg =
              p.sign === "add"
                ? "bg-[var(--success-soft)]/70"
                : p.sign === "remove"
                  ? "bg-[var(--destructive-soft)]/70"
                  : p.sign === "change"
                    ? "bg-[var(--info-soft)]/50"
                    : "bg-[var(--sidebar)]/60";
            const gutterColor =
              p.sign === "add"
                ? "text-[var(--success)]"
                : p.sign === "remove"
                  ? "text-[var(--destructive)]"
                  : p.sign === "change"
                    ? "text-[var(--info)]"
                    : "text-[var(--muted-foreground)]";
            const gutterChar =
              p.sign === "add" ? "+" : p.sign === "remove" ? "−" : p.sign === "change" ? "~" : "•";

            return (
              <div class={`flex items-start gap-2.5 px-3 py-1.5 leading-relaxed ${rowBg}`}>
                <span class={`w-3 shrink-0 select-none text-center font-bold ${gutterColor}`}>
                  {gutterChar}
                </span>
                <div class="min-w-0 flex-1 break-words">
                  <Show when={p.tag}>
                    <span
                      class={`mr-2 inline-block rounded px-1.5 py-0.25 text-[10px] font-semibold uppercase tracking-wide ${
                        p.tag === "reject"
                          ? "bg-[var(--destructive)]/12 text-[var(--destructive)]"
                          : p.tag === "idempotent_if"
                            ? "bg-[var(--info)]/12 text-[var(--info)]"
                            : p.tag === "emit" || p.tag === "on" || p.tag === "variant"
                              ? "bg-[var(--primary)]/12 text-[var(--primary)]"
                              : "bg-[var(--muted)] text-[var(--muted-foreground)]"
                      }`}
                    >
                      {p.tag}
                    </span>
                  </Show>
                  <Show when={p.highlight}>
                    <span
                      class={`mr-2 font-semibold ${
                        p.sign === "remove"
                          ? "text-[var(--destructive)] line-through decoration-[var(--destructive)]/60"
                          : p.tag === "reject"
                            ? "text-[var(--destructive)]"
                            : "text-[var(--foreground)]"
                      }`}
                    >
                      {p.highlight}
                    </span>
                  </Show>
                  <Show when={p.transition}>
                    {(tr) => (
                      <span class="inline-flex flex-wrap items-center gap-1.5">
                        <span class="rounded bg-[var(--destructive-soft)] px-1.5 py-0.5 text-[var(--destructive)] line-through">
                          {tr().before}
                        </span>
                        <span class="text-[var(--muted-foreground)]">→</span>
                        <span class="rounded bg-[var(--success-soft)] px-1.5 py-0.5 font-semibold text-[var(--success)]">
                          {tr().after}
                        </span>
                      </span>
                    )}
                  </Show>
                  <Show when={p.body}>
                    <span
                      class={
                        p.sign === "remove"
                          ? "text-[var(--foreground)]/85"
                          : "text-[var(--foreground)]"
                      }
                    >
                      {p.body}
                    </span>
                  </Show>
                </div>
              </div>
            );
          }}
        </For>
      </div>
    </Show>
  );
}
