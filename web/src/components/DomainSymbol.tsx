import { Match, Switch } from "solid-js";
import type { FlowNodeKind } from "@/lib/api";
import type { PillarKey } from "@/lib/pillars";

export type DomainSymbolKind =
  | FlowNodeKind
  | "db"
  | "crates"
  | "graphql";

export function pillarToSymbolKind(pillar: PillarKey): DomainSymbolKind {
  switch (pillar) {
    case "entities":
      return "entity";
    case "services":
      return "service_op";
    case "effects":
      return "effect";
    case "jobs":
      return "job";
    case "events":
      return "public_event";
    case "db":
      return "db";
    case "accounting":
      return "ledger";
    case "graphql":
      return "gql_mutation";
    case "crates":
      return "crates";
  }
}

/**
 * Single source of truth for all domain vector glyphs (16x16 coordinate space).
 * Used identically across BPMN canvas, Graph canvas, FlowTracePane, FlowSidebar, and File Explorer.
 */
function DomainSymbolPrimitives(props: { kind: DomainSymbolKind; color: string }) {
  return (
    <Switch>
      {/* Ingress Start Event (GraphQL Mutation / Query / HTTP Route): Play trigger */}
      <Match
        when={
          props.kind === "gql_mutation" ||
          props.kind === "gql_query" ||
          props.kind === "http_route" ||
          props.kind === "graphql"
        }
      >
        <path
          d="M 4.5 2.8 L 13.2 8 L 4.5 13.2 Z"
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.5"
          stroke-linejoin="round"
        />
      </Match>

      {/* Subscription / End Event: Concentric target rings */}
      <Match when={props.kind === "gql_subscription"}>
        <circle
          cx={8}
          cy={8}
          r={5.8}
          fill="none"
          stroke={props.color}
          stroke-width="1.6"
        />
        <circle
          cx={8}
          cy={8}
          r={2.5}
          fill={props.color}
          fill-opacity="0.35"
          stroke={props.color}
          stroke-width="1.2"
        />
      </Match>

      {/* Effect: Crisp lightning bolt */}
      <Match when={props.kind === "effect"}>
        <path
          d="M 9.4 1.6 L 3.8 8.7 L 7.8 8.7 L 6.6 14.4 L 12.2 7.3 L 8.2 7.3 Z"
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.4"
          stroke-linejoin="round"
        />
      </Match>

      {/* Service / ServiceOp: Crisp gear / cog */}
      <Match when={props.kind === "service_op"}>
        <circle
          cx={8}
          cy={8}
          r={2.7}
          fill={props.color}
          fill-opacity="0.16"
          stroke={props.color}
          stroke-width="1.45"
        />
        <path
          d="M 8 1.6 V 3.6 M 8 12.4 V 14.4 M 1.6 8 H 3.6 M 12.4 8 H 14.4 M 3.5 3.5 L 4.9 4.9 M 11.1 11.1 L 12.5 12.5 M 12.5 3.5 L 11.1 4.9 M 4.9 11.1 L 3.5 12.5"
          fill="none"
          stroke={props.color}
          stroke-width="1.45"
          stroke-linecap="round"
        />
      </Match>

      {/* Entity: Data Store Cylinder */}
      <Match when={props.kind === "entity"}>
        <ellipse
          cx={8}
          cy={4}
          rx={5.3}
          ry={2.1}
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.4"
        />
        <path
          d="M 2.7 4 V 12 A 5.3 2.1 0 0 0 13.3 12 V 4"
          fill="none"
          stroke={props.color}
          stroke-width="1.4"
        />
      </Match>

      {/* Public Event: Message Envelope */}
      <Match when={props.kind === "public_event"}>
        <rect
          x={2}
          y={3.6}
          width={12}
          height={8.8}
          rx={1.5}
          fill={props.color}
          fill-opacity="0.14"
          stroke={props.color}
          stroke-width="1.4"
        />
        <path
          d="M 2.5 4.4 L 8 8.9 L 13.5 4.4"
          fill="none"
          stroke={props.color}
          stroke-width="1.35"
          stroke-linejoin="round"
        />
      </Match>

      {/* Job / Sweep: Clock / Timer */}
      <Match when={props.kind === "job"}>
        <circle
          cx={8}
          cy={8}
          r={5.8}
          fill={props.color}
          fill-opacity="0.14"
          stroke={props.color}
          stroke-width="1.45"
        />
        <path
          d="M 8 4.4 V 8 L 10.8 9.6"
          fill="none"
          stroke={props.color}
          stroke-width="1.45"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </Match>

      {/* Ledger / Accounting: Double-entry ledger book */}
      <Match when={props.kind === "ledger"}>
        <rect
          x={2.5}
          y={2.2}
          width={11}
          height={11.6}
          rx={1.5}
          fill={props.color}
          fill-opacity="0.14"
          stroke={props.color}
          stroke-width="1.4"
        />
        <path
          d="M 8 2.4 V 13.6 M 4.6 6 H 6.6 M 9.4 6 H 11.4 M 4.6 9.6 H 6.6 M 9.4 9.6 H 11.4"
          fill="none"
          stroke={props.color}
          stroke-width="1.25"
          stroke-linecap="round"
        />
      </Match>

      {/* External IO: Outbound Send Arrow */}
      <Match when={props.kind === "io"}>
        <path
          d="M 11.8 9.2 V 12.6 A 1 1 0 0 1 10.8 13.6 H 3.4 A 1 1 0 0 1 2.4 12.6 V 5.2 A 1 1 0 0 1 3.4 4.2 H 6.8"
          fill="none"
          stroke={props.color}
          stroke-width="1.35"
          stroke-linecap="round"
        />
        <path
          d="M 6.8 9.2 L 13.4 2.6 M 9.2 2.6 H 13.4 V 6.8"
          fill="none"
          stroke={props.color}
          stroke-width="1.5"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </Match>

      {/* Process Plan: Staged DAG */}
      <Match when={props.kind === "plan"}>
        <rect
          x={1.8}
          y={2.4}
          width={4.6}
          height={4.2}
          rx={1}
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.35"
        />
        <rect
          x={9.6}
          y={9.4}
          width={4.6}
          height={4.2}
          rx={1}
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.35"
        />
        <path
          d="M 6.4 4.5 H 11.9 V 9.4 M 4.1 6.6 V 11.5 H 9.6"
          fill="none"
          stroke={props.color}
          stroke-width="1.3"
          stroke-linejoin="round"
        />
      </Match>

      {/* Database: Stacked discs */}
      <Match when={props.kind === "db"}>
        <ellipse
          cx={8}
          cy={3.8}
          rx={5.3}
          ry={2}
          fill={props.color}
          fill-opacity="0.2"
          stroke={props.color}
          stroke-width="1.35"
        />
        <path
          d="M 2.7 3.8 V 12.2 A 5.3 2 0 0 0 13.3 12.2 V 3.8 M 2.7 8 A 5.3 2 0 0 0 13.3 8"
          fill="none"
          stroke={props.color}
          stroke-width="1.35"
        />
      </Match>

      {/* Crates: 3D Package Cube */}
      <Match when={props.kind === "crates"}>
        <path
          d="M 8 1.8 L 13.6 5 V 11 L 8 14.2 L 2.4 11 V 5 Z"
          fill={props.color}
          fill-opacity="0.16"
          stroke={props.color}
          stroke-width="1.35"
          stroke-linejoin="round"
        />
        <path
          d="M 2.6 5.1 L 8 8.1 L 13.4 5.1 M 8 8.1 V 14"
          fill="none"
          stroke={props.color}
          stroke-width="1.25"
        />
      </Match>
    </Switch>
  );
}

/** Standalone HTML-level SVG symbol (for sidebars, headers, badges, FlowTracePane). */
export function DomainSymbol(props: {
  kind: DomainSymbolKind;
  color: string;
  size?: number;
  class?: string;
}) {
  const s = () => props.size ?? 13;
  return (
    <svg
      width={s()}
      height={s()}
      viewBox="0 0 16 16"
      class={`shrink-0 ${props.class ?? ""}`}
      aria-hidden="true"
    >
      <DomainSymbolPrimitives kind={props.kind} color={props.color} />
    </svg>
  );
}

/** Inline SVG `<g>` symbol (for embedding directly inside BPMN & Graph `<svg>` canvases). */
export function DomainSymbolSvg(props: {
  kind: DomainSymbolKind;
  color: string;
  x: number;
  y: number;
  size?: number;
}) {
  const sc = () => (props.size ?? 12) / 16;
  return (
    <g transform={`translate(${props.x}, ${props.y}) scale(${sc()})`}>
      <DomainSymbolPrimitives kind={props.kind} color={props.color} />
    </g>
  );
}
