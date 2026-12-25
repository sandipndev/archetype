import { For, Show } from "solid-js";
import type { Route } from "./atlasIndex";
import type { CallGraphNode } from "./callGraph";

function nodeColor(kind: CallGraphNode["kind"]): string {
  switch (kind) {
    case "entrypoint":
      return "var(--accent)";
    case "effect":
    case "spawn":
      return "var(--c-effect)";
    case "service":
      return "var(--c-service)";
    case "entity":
      return "var(--c-entity)";
    case "event":
      return "var(--c-event)";
    case "external_io":
      return "var(--c-warn)";
    default:
      return "var(--foreground)";
  }
}

function TreeNode(props: {
  node: CallGraphNode;
  direction: "up" | "down";
  depth: number;
  onNavigate: (r: Route) => void;
}) {
  const arrow = () => (props.direction === "up" ? "◄" : "▸");
  return (
    <div class="cg-node" style={{ "margin-left": props.depth > 0 ? "14px" : "0px" }}>
      <div
        class={`cg-row ${props.node.isAsync ? "is-async" : ""}`}
      >
        <span class="cg-arrow">{arrow()}</span>
        <span class="rule-tag shrink-0">{props.node.badge}</span>
        <div class="min-w-0 flex-1 flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 mono text-[11px] sm:text-[11.5px]">
          <Show when={props.node.crateName}>
            <span class="text-[var(--subtle)] text-[10.5px]">{props.node.crateName}::</span>
          </Show>
          <Show
            when={props.node.route}
            fallback={
              <span class="font-medium break-words" style={{ color: nodeColor(props.node.kind) }}>
                {props.node.label}
              </span>
            }
          >
            {(r) => (
              <button
                type="button"
                class="font-semibold hover:underline cursor-pointer text-left break-words"
                style={{ color: nodeColor(props.node.kind) }}
                onClick={() => props.onNavigate(r())}
              >
                {props.node.label}
              </button>
            )}
          </Show>
          <Show when={props.node.sublabel}>
            <span class="text-[10.5px] text-[var(--subtle)] break-words">
              {props.node.sublabel}
            </span>
          </Show>
        </div>
      </div>

      <Show when={props.node.authz && props.node.authz.length > 0}>
        <div class="ml-5 mt-0.5 mb-1 flex flex-wrap gap-1">
          <For each={props.node.authz}>
            {(a) => <span class="cg-authz-pill">{a}</span>}
          </For>
        </div>
      </Show>

      <Show when={props.node.children.length > 0}>
        <div class={`cg-children ${props.node.isAsync ? "is-async" : ""}`}>
          <For each={props.node.children}>
            {(child) => (
              <TreeNode
                node={child}
                direction={props.direction}
                depth={props.depth + 1}
                onNavigate={props.onNavigate}
              />
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

export function CallGraphTree(props: {
  nodes: CallGraphNode[];
  direction: "up" | "down";
  onNavigate: (r: Route) => void;
  emptyText?: string;
}) {
  return (
    <Show
      when={props.nodes.length > 0}
      fallback={
        <div class="mono text-[11px] text-[var(--subtle)] py-1">
          {props.emptyText ?? "no edges"}
        </div>
      }
    >
      <div class="cg-tree">
        <For each={props.nodes}>
          {(node) => (
            <TreeNode
              node={node}
              direction={props.direction}
              depth={0}
              onNavigate={props.onNavigate}
            />
          )}
        </For>
      </div>
    </Show>
  );
}
