export interface HealthResponse {
  status: string;
  version: string;
  has_gh_token: boolean;
  cached_atlases: number;
  cached_reviews: number;
}

export interface AtlasStats {
  entity_files: number;
  value_files: number;
  db_files: number;
  accounting_files: number;
  event_files: number;
  job_files: number;
  effect_files: number;
  service_files: number;
  graphql_files: number;
  total_files: number;
  total_bytes: number;
}

export interface AtlasMeta {
  id: string;
  owner: string;
  repo: string;
  git_ref: string;
  sha: string;
  github_url?: string;
  created_at: string;
  compile_ms: number;
  stats: AtlasStats;
}

export interface CrateEntry {
  name: string;
  path: string;
  layer: string;
  workspace_deps?: string[];
  external_deps?: Record<string, string>;
}

export interface ReverseEdges {
  entity_used_by?: Record<string, string[]>;
  service_called_by?: Record<string, string[]>;
  effect_called_by?: Record<string, string[]>;
  template_posted_by?: Record<string, string[]>;
  job_spawned_by?: Record<string, string[]>;
}

export interface AtlasIndex {
  repo: string;
  git_ref: string;
  stats: AtlasStats;
  crates?: Record<string, CrateEntry>;
  files: Record<string, string[]>;
  reverse_edges?: ReverseEdges;
}

export interface SourceMapNode {
  spec?: string;
  src?: {
    file: string;
    start_line: number;
    end_line: number;
  };
}

export interface AtlasSourceMap {
  git_ref?: string;
  nodes?: Record<string, SourceMapNode>;
}

export interface SourceMatch {
  node_id: string;
  side?: string;
  spec?: string;
  file: string;
  start_line: number;
  end_line: number;
  github_permalink?: string;
}

export interface ReviewSummary {
  repo_files_total: number;
  repo_files_prod: number;
  repo_files_excluded: number;
  migrations_changed: number;
  spec_files_total: number;
  spec_files_added: number;
  spec_files_removed: number;
  spec_files_modified: number;
  unchanged_pillars: string[];
  high_alerts: number;
  warn_alerts: number;
  info_alerts: number;
}

export interface ReviewMeta {
  id: string;
  owner: string;
  repo: string;
  base_sha: string;
  head_sha: string;
  has_base?: boolean;
  pr_number?: number;
  title?: string;
  body?: string;
  github_url?: string;
  created_at: string;
  compile_ms: number;
  summary: ReviewSummary;
}

export interface SpecFileDiff {
  rel_path: string;
  pillar: string;
  change: "new" | "changed" | "removed";
  added_lines: number;
  removed_lines: number;
  diff_body: string;
}

export interface RadarAlert {
  severity: "high" | "warn" | "info";
  code: string;
  message: string;
}

export interface ResolvedStacks {
  api_stacks: [string, string[]][];
  trigger_stacks: string[];
  plan_chains: string[];
  unchanged_contracts: Record<string, string[]>;
}

export interface PrReviewBundle {
  repo: string;
  base_ref: string;
  head_ref: string;
  summary: ReviewSummary;
  spec_diffs: SpecFileDiff[];
  stacks: ResolvedStacks;
  radar: RadarAlert[];
}

export interface JobRecord {
  job_id: string;
  kind: "atlas" | "review";
  input: string;
  status: "queued" | "fetching" | "compiling" | "ready" | "failed";
  cached: boolean;
  result_id?: string;
  error?: string;
  started_at: string;
  finished_at?: string;
}

export interface HistoryResponse {
  atlases: AtlasMeta[];
  reviews: ReviewMeta[];
}

export type FlowNodeKind =
  | "gql_mutation"
  | "gql_query"
  | "gql_subscription"
  | "http_route"
  | "effect"
  | "service_op"
  | "entity"
  | "public_event"
  | "job"
  | "ledger"
  | "io"
  | "plan";

export type FlowEdgeKind =
  | "calls"
  | "mutates"
  | "queries"
  | "posts_ledger"
  | "spawns"
  | "emits"
  | "consumes"
  | "external_io"
  | "plan_phase";

export type FlowDiffStatus = "added" | "removed" | "modified";

export interface FlowDiffSummary {
  changed_node_ids: string[];
  affected_root_ids: string[];
  added_nodes: number;
  removed_nodes: number;
  modified_nodes: number;
  added_edges: number;
  removed_edges: number;
}

export interface FlowNode {
  id: string;
  kind: FlowNodeKind;
  subkind?: string;
  label: string;
  crate_name: string;
  layer?: string;
  detail?: string;
  spec_path?: string;
  spec_line?: number;
  spec_hash?: string;
  diff?: FlowDiffStatus;
}

export interface FlowEdge {
  from: string;
  to: string;
  kind: FlowEdgeKind;
  async_edge: boolean;
  label?: string;
  emits_events?: string[];
  diff?: FlowDiffStatus;
}

export interface PlanPhase {
  name: string;
  blocking: boolean;
  after: string[];
  target_job_id?: string;
  target_label?: string;
  diff?: FlowDiffStatus;
}

export interface ProcessPlan {
  id: string;
  name: string;
  crate_name: string;
  orchestrator?: string;
  spec_path: string;
  phases: PlanPhase[];
}

export interface FlowGraph {
  nodes: FlowNode[];
  edges: FlowEdge[];
  plans: ProcessPlan[];
  diff_summary?: FlowDiffSummary;
}

async function fetchJson<T>(url: string, init?: RequestInit): Promise<T> {
  const resp = await fetch(url, init);
  const text = await resp.text();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    if (!resp.ok) throw new Error(text || `HTTP ${resp.status}`);
    throw new Error(`Invalid JSON response from ${url}`);
  }
  if (!resp.ok) {
    const errObj = parsed as { error?: string };
    throw new Error(errObj.error || `HTTP ${resp.status}`);
  }
  return parsed as T;
}

export const api = {
  health: () => fetchJson<HealthResponse>("/health"),
  history: () => fetchJson<HistoryResponse>("/api/history"),
  listJobs: () => fetchJson<JobRecord[]>("/api/jobs"),
  getJob: (jobId: string) =>
    fetchJson<JobRecord>(`/api/jobs/${encodeURIComponent(jobId)}`),

  compileReview: (url: string, range?: string, force = false) =>
    fetchJson<{ job: JobRecord; meta?: ReviewMeta }>("/api/compile/review", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        url,
        range: range?.trim() || undefined,
        wait: false,
        force,
      }),
    }),

  compileAtlas: (url: string, gitRef?: string, force = false) =>
    fetchJson<{ job: JobRecord; meta?: AtlasMeta }>("/api/compile/atlas", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        url,
        ref: gitRef?.trim() || undefined,
        wait: false,
        force,
      }),
    }),

  getAtlas: (id: string) =>
    fetchJson<{ meta: AtlasMeta; index: AtlasIndex }>(
      `/api/atlas/${encodeURIComponent(id)}`,
    ),

  getAtlasFile: async (id: string, relPath: string): Promise<string> => {
    const encoded = relPath
      .split("/")
      .map((s) => encodeURIComponent(s))
      .join("/");
    const resp = await fetch(
      `/api/atlas/${encodeURIComponent(id)}/file/${encoded}`,
    );
    if (!resp.ok) throw new Error(`Failed to fetch ${relPath} (${resp.status})`);
    return resp.text();
  },

  getAtlasSourceMap: (id: string) =>
    fetchJson<AtlasSourceMap>(`/api/atlas/${encodeURIComponent(id)}/sourcemap`),

  getAtlasFlows: (id: string) =>
    fetchJson<FlowGraph>(`/api/atlas/${encodeURIComponent(id)}/flows`),

  lookupSource: (
    kind: "atlas" | "review",
    id: string,
    q: string,
    limit = 60,
  ) =>
    fetchJson<SourceMatch[]>(
      `/api/source/${kind}/${encodeURIComponent(id)}?q=${encodeURIComponent(q)}&limit=${limit}`,
    ),

  getReview: (id: string) =>
    fetchJson<{ meta: ReviewMeta; bundle: PrReviewBundle }>(
      `/api/review/${encodeURIComponent(id)}`,
    ),

  getReviewSpec: async (id: string): Promise<string> => {
    const resp = await fetch(`/api/review/${encodeURIComponent(id)}/spec`);
    if (!resp.ok) throw new Error(`Failed to fetch review.spec (${resp.status})`);
    return resp.text();
  },

  getReviewBase: (id: string) =>
    fetchJson<{ meta: AtlasMeta; index: AtlasIndex }>(
      `/api/review/${encodeURIComponent(id)}/base`,
    ),

  getReviewBaseFile: async (id: string, relPath: string): Promise<string> => {
    const encoded = relPath
      .split("/")
      .map((s) => encodeURIComponent(s))
      .join("/");
    const resp = await fetch(
      `/api/review/${encodeURIComponent(id)}/base/file/${encoded}`,
    );
    if (!resp.ok) throw new Error(`Failed to fetch base ${relPath} (${resp.status})`);
    return resp.text();
  },

  getReviewBaseSourceMap: (id: string) =>
    fetchJson<AtlasSourceMap>(
      `/api/review/${encodeURIComponent(id)}/base/sourcemap`,
    ),

  getReviewFlows: (id: string) =>
    fetchJson<FlowGraph>(`/api/review/${encodeURIComponent(id)}/flows`),

  getReviewBaseFlows: (id: string) =>
    fetchJson<FlowGraph>(
      `/api/review/${encodeURIComponent(id)}/base/flows`,
    ),
};
