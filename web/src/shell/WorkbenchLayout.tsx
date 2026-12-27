import { createSignal, Show, type ParentProps } from "solid-js";
import { useWorkbench } from "@/lib/workbench";
import { ActivityBar } from "./ActivityBar";
import { BottomPanel } from "./BottomPanel";
import { CommandPalette } from "./CommandPalette";
import { Sidebar } from "./Sidebar";
import { StatusBar } from "./StatusBar";
import { TabBar } from "./TabBar";
import { TitleBar } from "./TitleBar";

export function WorkbenchLayout(props: ParentProps) {
  const wb = useWorkbench();
  const [draggingSidebar, setDraggingSidebar] = createSignal(false);
  const [draggingBottom, setDraggingBottom] = createSignal(false);

  const startSidebarResize = (e: MouseEvent) => {
    e.preventDefault();
    setDraggingSidebar(true);
    const startX = e.clientX;
    const startW = wb.sidebarWidth();

    const onMove = (ev: MouseEvent) => {
      const next = Math.max(210, Math.min(480, startW + (ev.clientX - startX)));
      wb.setSidebarWidth(next);
    };
    const onUp = () => {
      setDraggingSidebar(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const startBottomResize = (e: MouseEvent) => {
    e.preventDefault();
    setDraggingBottom(true);
    const startY = e.clientY;
    const startH = wb.bottomPanelHeight();

    const onMove = (ev: MouseEvent) => {
      const next = Math.max(130, Math.min(480, startH - (ev.clientY - startY)));
      wb.setBottomPanelHeight(next);
    };
    const onUp = () => {
      setDraggingBottom(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  return (
    <div class="flex h-full w-full flex-col overflow-hidden bg-[var(--vscode-bg)] text-[var(--vscode-fg)]">
      <TitleBar />

      <div class="flex min-h-0 flex-1 overflow-hidden">
        <ActivityBar />

        <Show when={wb.sidebarOpen()}>
          <Sidebar />
          <div
            data-dragging={draggingSidebar()}
            onMouseDown={startSidebarResize}
            class="vscode-sash-v w-[3px] shrink-0 bg-transparent"
            title="Drag to resize sidebar"
          />
        </Show>

        {/* Main Editor Column */}
        <div class="flex min-w-0 flex-1 flex-col overflow-hidden bg-[var(--vscode-bg)]">
          <TabBar />

          <main class="min-h-0 flex-1 overflow-hidden">{props.children}</main>

          <Show when={wb.bottomPanelOpen()}>
            <div
              data-dragging={draggingBottom()}
              onMouseDown={startBottomResize}
              class="vscode-sash-h h-[3px] shrink-0 bg-transparent"
              title="Drag to resize bottom panel"
            />
            <BottomPanel />
          </Show>
        </div>
      </div>

      <StatusBar />
      <CommandPalette />
    </div>
  );
}
