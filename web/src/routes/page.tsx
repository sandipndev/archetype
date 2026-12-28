import { createEffect } from "solid-js";
import { createFileRoute, useNavigate } from "@tanstack/solid-router";
import { Boxes } from "@/components/icons";
import { CompileForm } from "@/components/CompileForm";
import { useWorkbench } from "@/lib/workbench";

function WelcomePage() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  createEffect(() => {
    wb.setActiveSpec(null);
    wb.setActiveDiffPath(null);
  });

  return (
    <div class="flex h-full items-center justify-center overflow-y-auto p-6">
      <div class="w-full max-w-[640px] space-y-6">
        <div class="space-y-1.5">
          <div class="flex items-center gap-2 text-[var(--vscode-fg-bright)]">
            <Boxes class="h-5 w-5 text-[var(--vscode-accent)]" />
            <h1 class="text-[17px] font-semibold tracking-tight">Archetype</h1>
          </div>
          <p class="text-[12.5px] text-[var(--vscode-fg-muted)]">
            Paste a GitHub PR, commit, compare, or repository link to inspect
            its domain model and flows.
          </p>
        </div>

        <div class="rounded-md border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] p-4">
          <CompileForm
            onCompiled={(kind, id) => {
              wb.setActiveView("explorer");
              if (kind === "atlas") {
                wb.setWorkspaceMode("atlas");
                wb.setActiveAtlasId(id);
                void navigate({
                  to: "/atlases/$atlasId",
                  params: { atlasId: id },
                });
              } else {
                wb.setWorkspaceMode("review");
                wb.setActiveReviewId(id);
                void navigate({
                  to: "/reviews/$reviewId",
                  params: { reviewId: id },
                });
              }
            }}
          />
        </div>

        <div class="flex flex-wrap items-center justify-center gap-x-5 gap-y-1.5 text-[11px] text-[var(--vscode-fg-muted)]">
          <ShortcutChip keys="⌘P" desc="Quick Open" />
          <ShortcutChip keys="⌘⇧P" desc="Commands" />
          <ShortcutChip keys="⌘B" desc="Sidebar" />
          <ShortcutChip keys="⌘J" desc="Panel" />
        </div>
      </div>
    </div>
  );
}

function ShortcutChip(props: { keys: string; desc: string }) {
  return (
    <span class="inline-flex items-center gap-1.5">
      <kbd class="rounded border border-[var(--vscode-border-strong)] bg-[var(--vscode-sidebar)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--vscode-fg)]">
        {props.keys}
      </kbd>
      <span>{props.desc}</span>
    </span>
  );
}

export const Route = createFileRoute("/")({
  component: WelcomePage,
});
