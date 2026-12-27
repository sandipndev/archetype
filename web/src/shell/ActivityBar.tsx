import { Show } from "solid-js";
import { useNavigate } from "@tanstack/solid-router";
import {
  Files,
  GitPullRequest,
  Home,
  Network,
  Play,
  Search,
  Terminal,
} from "@/components/icons";
import { useWorkbench, type ActivityView } from "@/lib/workbench";

interface ActivityButtonProps {
  view?: ActivityView;
  active?: boolean;
  label: string;
  badge?: number;
  onClick: () => void;
  children: any;
}

function ActivityButton(props: ActivityButtonProps) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      title={props.label}
      class={`relative flex h-12 w-12 items-center justify-center transition ${
        props.active
          ? "text-[var(--vscode-fg-bright)]"
          : "text-[var(--vscode-fg-muted)] hover:text-[var(--vscode-fg-bright)]"
      }`}
    >
      <Show when={props.active}>
        <span class="absolute left-0 top-1 bottom-1 w-[2px] bg-[var(--vscode-accent)]" />
      </Show>
      {props.children}
      <Show when={props.badge && props.badge > 0}>
        <span class="absolute right-1.5 bottom-2 flex h-4 min-w-[16px] items-center justify-center rounded-full bg-[var(--vscode-accent)] px-1 font-mono text-[10px] font-semibold text-white">
          {props.badge}
        </span>
      </Show>
    </button>
  );
}

export function ActivityBar() {
  const wb = useWorkbench();
  const navigate = useNavigate();

  const isViewActive = (v: ActivityView) =>
    wb.sidebarOpen() && wb.activeView() === v;

  const reviewCount = () => wb.history().reviews.length;

  return (
    <aside class="flex w-[48px] shrink-0 select-none flex-col justify-between border-r border-[var(--vscode-border)] bg-[var(--vscode-sidebar)]">
      <div class="flex flex-col items-center">
        <ActivityButton
          view="explorer"
          active={isViewActive("explorer")}
          label="Explorer (⌘⇧E)"
          onClick={() => wb.toggleActivityView("explorer")}
        >
          <Files class="h-[20px] w-[20px] stroke-[1.6]" />
        </ActivityButton>

        <ActivityButton
          view="search"
          active={isViewActive("search")}
          label="Search Specs & Rust Source Map (⌘⇧F)"
          onClick={() => wb.toggleActivityView("search")}
        >
          <Search class="h-[20px] w-[20px] stroke-[1.6]" />
        </ActivityButton>

        <ActivityButton
          view="reviews"
          active={isViewActive("reviews")}
          label="PR & Commit Reviews"
          badge={reviewCount()}
          onClick={() => wb.toggleActivityView("reviews")}
        >
          <GitPullRequest class="h-[20px] w-[20px] stroke-[1.6]" />
        </ActivityButton>

        <ActivityButton
          view="crates"
          active={isViewActive("crates")}
          label="Workspace Crates & Architecture"
          onClick={() => {
            wb.toggleActivityView("crates");
            const id = wb.activeAtlasId();
            if (id) {
              void navigate({
                to: "/atlases/$atlasId/crates",
                params: { atlasId: id },
              });
            }
          }}
        >
          <Network class="h-[20px] w-[20px] stroke-[1.6]" />
        </ActivityButton>

        <ActivityButton
          view="compile"
          active={isViewActive("compile")}
          label="Compile Repo / PR"
          onClick={() => {
            wb.toggleActivityView("compile");
          }}
        >
          <Play class="h-[20px] w-[20px] stroke-[1.6]" />
        </ActivityButton>
      </div>

      <div class="flex flex-col items-center pb-1">
        <ActivityButton
          label="MCP & Server Panel (⌘J)"
          active={wb.bottomPanelOpen() && wb.bottomTab() === "mcp"}
          onClick={() => {
            if (wb.bottomPanelOpen() && wb.bottomTab() === "mcp") {
              wb.setBottomPanelOpen(false);
            } else {
              wb.setBottomTab("mcp");
              wb.setBottomPanelOpen(true);
            }
          }}
        >
          <Terminal class="h-[19px] w-[19px] stroke-[1.6]" />
        </ActivityButton>

        <ActivityButton
          label="Welcome / Home"
          onClick={() => void navigate({ to: "/" })}
        >
          <Home class="h-[19px] w-[19px] stroke-[1.6]" />
        </ActivityButton>
      </div>
    </aside>
  );
}
