import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import {
  AlertCircle,
  CheckCircle2,
  GitPullRequest,
  Layers,
  Loader2,
  Play,
  RefreshCw,
} from "@/components/icons";
import { api, type JobRecord } from "@/lib/api";

export type CompileMode = "review" | "atlas";

interface CompileFormProps {
  compact?: boolean;
  defaultMode?: CompileMode;
  onCompiled: (kind: CompileMode, id: string) => void;
  onJobChange?: () => void;
}

function detectModeFromUrl(raw: string): CompileMode | null {
  const s = raw.trim();
  if (!s) return null;
  if (
    s.includes("/pull/") ||
    s.includes("/commit/") ||
    s.includes("/compare/") ||
    (!s.startsWith("http") && s.includes("#")) ||
    (!s.startsWith("http") && /@[0-9a-f]{7,40}$/i.test(s))
  ) {
    return "review";
  }
  if (
    s.includes("/tree/") ||
    /^https?:\/\/github\.com\/[^/]+\/[^/]+\/?$/.test(s)
  ) {
    return "atlas";
  }
  return null;
}

const PHASE_LABELS: Record<JobRecord["status"], string> = {
  queued: "Queued",
  fetching: "Cloning / fetching from GitHub...",
  compiling: "Extracting AST & linking domain graph...",
  ready: "Ready",
  failed: "Failed",
};

export function CompileForm(props: CompileFormProps) {
  const [mode, setMode] = createSignal<CompileMode>(props.defaultMode ?? "review");
  const [url, setUrl] = createSignal("");
  const [refOrRange, setRefOrRange] = createSignal("");
  const [force, setForce] = createSignal(false);
  const [submitting, setSubmitting] = createSignal(false);
  const [job, setJob] = createSignal<JobRecord | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [elapsedSec, setElapsedSec] = createSignal(0);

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
          setError(updated.error || "Compilation failed");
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

  const handleUrlInput = (next: string) => {
    setUrl(next);
    const detected = detectModeFromUrl(next);
    if (detected) setMode(detected);
  };

  const handleSubmit = async (e: SubmitEvent) => {
    e.preventDefault();
    const trimmed = url().trim();
    if (!trimmed || isRunning()) return;

    setError(null);
    setElapsedSec(0);
    setSubmitting(true);
    try {
      const resp =
        mode() === "review"
          ? await api.compileReview(trimmed, refOrRange(), force())
          : await api.compileAtlas(trimmed, refOrRange(), force());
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
    <form onSubmit={handleSubmit} class="space-y-3">
      {/* Mode Switcher */}
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="inline-flex rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-0.5 text-[11.5px]">
          <button
            type="button"
            onClick={() => setMode("review")}
            class={`flex items-center gap-1.5 rounded-[3px] px-2.5 py-1 transition ${
              mode() === "review"
                ? "bg-[var(--vscode-accent)] text-white"
                : "text-[var(--vscode-fg-muted)] hover:text-white"
            }`}
          >
            <GitPullRequest class="h-3 w-3" />
            <span>PR / Commit</span>
          </button>
          <button
            type="button"
            onClick={() => setMode("atlas")}
            class={`flex items-center gap-1.5 rounded-[3px] px-2.5 py-1 transition ${
              mode() === "atlas"
                ? "bg-[var(--vscode-accent)] text-white"
                : "text-[var(--vscode-fg-muted)] hover:text-white"
            }`}
          >
            <Layers class="h-3 w-3" />
            <span>Repo / Commit</span>
          </button>
        </div>

        <label class="flex cursor-pointer items-center gap-1.5 text-[11.5px] text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg)]">
          <input
            type="checkbox"
            checked={force()}
            onChange={(e) => setForce(e.currentTarget.checked)}
            class="h-3.5 w-3.5 accent-[var(--vscode-accent)]"
          />
          <RefreshCw class="h-3 w-3" />
          <span>Force recompile</span>
        </label>
      </div>

      {/* Inputs */}
      <div class={props.compact ? "space-y-2" : "flex flex-col gap-2 sm:flex-row"}>
        <input
          type="text"
          value={url()}
          onInput={(e) => handleUrlInput(e.currentTarget.value)}
          placeholder={
            mode() === "review"
              ? "https://github.com/org/repo/pull/123 or org/repo#123"
              : "https://github.com/org/repo or org/repo"
          }
          disabled={isRunning()}
          class="min-w-0 flex-1 rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--vscode-fg-bright)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)] disabled:opacity-50"
        />
        <input
          type="text"
          value={refOrRange()}
          onInput={(e) => setRefOrRange(e.currentTarget.value)}
          placeholder={mode() === "review" ? "Range (a..b)" : "Ref (main)"}
          disabled={isRunning()}
          class={`rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-input)] px-2.5 py-1.5 font-mono text-[12px] text-[var(--vscode-fg)] placeholder-[var(--vscode-fg-muted)] outline-none focus:border-[var(--vscode-accent)] disabled:opacity-50 ${
            props.compact ? "w-full" : "w-full sm:w-44"
          }`}
        />
        <button
          type="submit"
          disabled={!url().trim() || isRunning()}
          class={`inline-flex items-center justify-center gap-1.5 rounded bg-[var(--vscode-accent)] px-3.5 py-1.5 text-[12px] font-medium text-white transition hover:bg-[var(--vscode-accent-hover)] disabled:cursor-not-allowed disabled:opacity-50 ${
            props.compact ? "w-full" : ""
          }`}
        >
          <Show
            when={isRunning()}
            fallback={
              <>
                <Play class="h-3.5 w-3.5 fill-current" />
                <span>Compile</span>
              </>
            }
          >
            <Loader2 class="h-3.5 w-3.5 animate-spin" />
            <span>Compiling...</span>
          </Show>
        </button>
      </div>

      {/* Job progress */}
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
                  ? `Compiled ${j().result_id}${j().cached ? " (cached)" : ""}`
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
