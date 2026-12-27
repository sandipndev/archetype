import { createRootRoute, Link, Outlet, type ErrorComponentProps } from "@tanstack/solid-router";
import { AlertTriangle, FileQuestion, RefreshCw } from "@/components/icons";
import { WorkbenchProvider } from "@/lib/workbench";
import { WorkbenchLayout } from "@/shell/WorkbenchLayout";

function ErrorView(props: ErrorComponentProps) {
  return (
    <div class="flex h-full flex-col items-center justify-center p-8">
      <div class="w-full max-w-2xl rounded border border-[#f14c4c]/40 bg-[var(--vscode-sidebar)] p-5">
        <div class="flex items-center justify-between gap-3">
          <div class="flex items-center gap-2 text-[#f14c4c]">
            <AlertTriangle class="h-4 w-4" />
            <span class="text-[14px] font-semibold">Route Render Error</span>
          </div>
          <button
            type="button"
            onClick={() => props.reset()}
            class="inline-flex items-center gap-1 rounded bg-[var(--vscode-accent)] px-2.5 py-1 text-[11.5px] text-white hover:bg-[var(--vscode-accent-hover)]"
          >
            <RefreshCw class="h-3 w-3" />
            <span>Retry</span>
          </button>
        </div>
        <pre class="mt-3 overflow-auto rounded border border-[var(--vscode-border)] bg-[var(--vscode-bg)] p-3 font-mono text-[11.5px] text-[#f8a1a1]">
          {props.error instanceof Error
            ? `${props.error.message}\n\n${props.error.stack ?? ""}`
            : String(props.error)}
        </pre>
      </div>
    </div>
  );
}

function NotFoundView() {
  return (
    <div class="flex h-full flex-col items-center justify-center p-8 text-center">
      <FileQuestion class="h-10 w-10 text-[var(--vscode-fg-muted)]" />
      <h1 class="mt-3 text-[15px] font-semibold text-[var(--vscode-fg-bright)]">
        Path Not Found
      </h1>
      <p class="mt-1 max-w-md text-[12.5px] text-[var(--vscode-fg-muted)]">
        The requested workspace path does not match any Repo, Spec, or Review route.
      </p>
      <Link
        to="/"
        class="mt-4 rounded bg-[var(--vscode-accent)] px-3 py-1.5 text-[12px] font-medium text-white hover:bg-[var(--vscode-accent-hover)]"
      >
        Return to Welcome
      </Link>
    </div>
  );
}

function RootComponent() {
  return (
    <WorkbenchProvider>
      <WorkbenchLayout>
        <Outlet />
      </WorkbenchLayout>
    </WorkbenchProvider>
  );
}

export const Route = createRootRoute({
  component: RootComponent,
  notFoundComponent: NotFoundView,
  errorComponent: ErrorView,
});
