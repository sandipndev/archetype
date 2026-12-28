import { createEffect, createMemo, createSignal, onCleanup, Show } from "solid-js";
import {
  AlertCircle,
  CheckCircle2,
  GitBranch,
  GitPullRequest,
  Loader2,
  Play,
  RefreshCw,
} from "@/components/icons";
import { api, type JobRecord } from "@/lib/api";

export type CompileMode = "review" | "atlas";

interface CompileFormProps {
  compact?: boolean;
  onCompiled: (kind: CompileMode, id: string) => void;
  onJobChange?: () => void;
}

interface DetectedTarget {
  mode: CompileMode;
  badge: string;
}

function detectTargetFromUrl(raw: string): DetectedTarget {
  const s = raw.trim();
  if (!s) return { mode: "review", badge: "" };

  const clean = s.split("?")[0] ?? s;

  // PR URL or owner/repo#123
  if (
    /\/pulls?\/\d+/i.test(clean) ||
    (!clean.startsWith("http") && /^[^/\s]+\/[^#\s]+#\d+$/.test(clean))
  ) {
    return { mode: "review", badge: "PR Diff" };
  }

  // Compare URL or explicit a..b / a...b range
  if (clean.includes("/compare/") || clean.includes("..")) {
    return { mode: "review", badge: "Compare Diff" };
  }

  // Commit URL or owner/repo@<sha>
  if (
    /\/commits?\/[0-9a-f]{6,40}/i.test(clean) ||
    (!clean.startsWith("http") && /@[0-9a-f]{7,40}$/i.test(clean))
  ) {
    return { mode: "review", badge: "Commit Diff" };
  }

  // Repo / branch / tree URL
  return { mode: "atlas", badge: "Repo" };
}

const PHASE_LABELS: Record<JobRecord["status"], string> = {
  queued: "Queued",
  fetching: "Fetching from GitHub...",
  compiling: "Indexing domain architecture & flows...",
  ready: "Ready",
  failed: "Failed",
};

export function CompileForm(props: CompileFormProps) {
  const [url, setUrl] = createSignal("");
  const [force, setForce] = createSignal(false);
  const [submitting, setSubmitting] = createSignal(false);
  const [job, setJob] = createSignal<JobRecord | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [elapsedSec, setElapsedSec] = createSignal(0);

  const detected = createMemo(() => detectTargetFromUrl(url()));

  const isRunning = () => {
    const j = job();
    return (
      submitting() ||
      (j !== null &&
        (j.status === "queued" ||
          j.status === "fetching" ||
          j.status === "compiling"))
    );
  };

  createEffect(() => {
    const j = job();
    if (!j || j.status === "ready" || j.status === "failed") return;

    const startMs = Date.now();
    const tick = window.setInterval(() => {
      setElapsedSec(Math.floor((Date.now() - startMs) / 1000));
    }, 500);

    const poll = window.setInterval(async () => {
      try {
        const updated = await api.getJob(j.job_id);
        setJob(updated);
        if (updated.status === "ready" && updated.result_id) {
          window.clearInterval(poll);
          window.clearInterval(tick);
          props.onCompiled(updated.kind, updated.result_id);
        } else if (updated.status === "failed") {
          window.clearInterval(poll);
          window.clearInterval(tick);
          setError(updated.error || "Indexing failed");
          props.onJobChange?.();
        }
      } catch (e) {
        window.clearInterval(poll);
        window.clearInterval(tick);
        setError(e instanceof Error ? e.message : String(e));
      }
    }, 450);

    onCleanup(() => {
      window.clearInterval(poll);
      window.clearInterval(tick);
    });
  });

  const handleSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    const trimmed = url().trim();
    if (!trimmed || isRunning()) return;

    const target = detectTargetFromUrl(trimmed);
    setError(null);
    setElapsedSec(0);
    setSubmitting(true);
    try {
      const resp =
        target.mode === "review"
          ? await api.compileReview(trimmed, "", force())
          : await api.compileAtlas(trimmed, "", force());
      setJob(resp.job);
      props.onJobChange?.();
      if (resp.job.status === "ready" && resp.job.result_id) {
        props.onCompiled(resp.job.kind, resp.job.result_id);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form onSubmit={handleSubmit} class="space-y-2.5">
      {/* Unified Link Input */}
      <div class={props.compact ? "space-y-2" : "flex flex-col gap-2 sm:flex-row"}>
        <div class="relative min-w-0 flex-1">
          <input
            type="text"
            value={url()}
            onInput={(e) => setUrl(e.currentTarget.value)}
            placeholder="Paste GitHub PR, commit, compare, or repo link..."
            disabled={isRunning()}
            class="w-full rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] py-1.5 pr-24 pl-2.5 font-mono text-[12px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)] disabled:opacity-50"
          />
          <Show when={detected().badge}>
            <span
              class={`pointer-events-none absolute top-1/2 right-2 inline-flex -translate-y-1/2 items-center gap-1 rounded px-1.5 py-[1px] font-mono text-[10px] font-medium ${
                detected().mode === "review"
                  ? "bg-[#893ca8]/25 text-[#d89ce0]"
                  : "bg-[#007acc]/25 text-[#75beff]"
              }`}
            >
              <Show
                when={detected().mode === "review"}
                fallback={<GitBranch class="h-2.5 w-2.5" />}
              >
                <GitPullRequest class="h-2.5 w-2.5" />
              </Show>
              <span>{detected().badge}</span>
            </span>
          </Show>
        </div>

        <button
          type="submit"
          disabled={!url().trim() || isRunning()}
          class={`inline-flex items-center justify-center gap-1.5 rounded bg-[var(--vscode-accent)] px-4 py-1.5 text-[12px] font-medium text-white transition hover:bg-[var(--vscode-accent-hover)] disabled:cursor-not-allowed disabled:opacity-50 ${
            props.compact ? "w-full" : "shrink-0"
          }`}
        >
          <Show
            when={isRunning()}
            fallback={
              <>
                <Play class="h-3.5 w-3.5 fill-current" />
                <span>Start</span>
              </>
            }
          >
            <Loader2 class="h-3.5 w-3.5 animate-spin" />
            <span>Indexing...</span>
          </Show>
        </button>
      </div>

      {/* Subtle Re-index toggle */}
      <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--vscode-fg-muted)]">
        <span class="font-mono text-[10.5px] opacity-80">
          Auto-detects PRs, commits, compares &amp; repos · re-indexes on new commits
        </span>
        <label class="flex cursor-pointer items-center gap-1.5 hover:text-[var(--vscode-fg)]">
          <input
            type="checkbox"
            checked={force()}
            onChange={(e) => setForce(e.currentTarget.checked)}
            class="h-3 w-3 accent-[var(--vscode-accent)]"
          />
          <RefreshCw class="h-3 w-3" />
          <span>Force re-index</span>
        </label>
      </div>

      {/* Active Job Progress */}
      <Show when={job() && job()!.status !== "failed" ? job() : null}>
        {(j) => (
          <div
            class={`flex items-center justify-between rounded border px-2.5 py-1.5 text-[11.5px] ${
              j().status === "ready"
                ? "border-[#3fb950]/40 bg-[#3fb950]/10 text-[#3fb950]"
                : "border-[var(--vscode-accent)]/40 bg-[var(--vscode-accent)]/10 text-[#9cdcfe]"
            }`}
          >
            <span class="flex items-center gap-2 truncate">
              <Show
                when={j().status === "ready"}
                fallback={<Loader2 class="h-3.5 w-3.5 shrink-0 animate-spin" />}
              >
                <CheckCircle2 class="h-3.5 w-3.5 shrink-0" />
              </Show>
              <span class="truncate">
                {j().status === "ready"
                  ? `Ready${j().cached ? " (cached)" : ""}`
                  : PHASE_LABELS[j().status]}
              </span>
            </span>
            <Show when={j().status !== "ready"}>
              <span class="shrink-0 font-mono text-[11px] opacity-80">
                {elapsedSec()}s
              </span>
            </Show>
          </div>
        )}
      </Show>

      {/* Error */}
      <Show when={error()}>
        {(err) => (
          <div class="flex items-start gap-2 rounded border border-[#f14c4c]/40 bg-[#f14c4c]/10 px-2.5 py-2 text-[11.5px] text-[#f8a1a1]">
            <AlertCircle class="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#f14c4c]" />
            <pre class="whitespace-pre-wrap break-all font-mono">{err()}</pre>
          </div>
        )}
      </Show>
    </form>
  );
}
