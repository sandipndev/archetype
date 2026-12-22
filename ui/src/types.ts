export interface SourceLoc {
  file: string;
  start_line: number;
  end_line: number;
}

export interface SourceMapEntry {
  output_line?: number | null;
  file: string;
  start_line: number;
  end_line: number;
}

export interface SourceMap {
  git_ref: string;
  entries: Record<string, SourceMapEntry>;
}

export interface DiffSourceMapEntry {
  output_line?: number | null;
  base?: SourceLoc | null;
  head?: SourceLoc | null;
}

export interface DiffSourceMap {
  base_ref: string;
  head_ref: string;
  changed_files: string[];
  entries: Record<string, DiffSourceMapEntry>;
}

export type Layer = "ingress" | "app" | "domain" | "lib" | "adapter" | "unknown";
export type Visibility = "pub" | "pub_crate" | "pub_super" | "private";
export type ChangeKind = "added" | "removed" | "modified";

export interface FieldModel {
  name: string;
  ty: string;
  vis: Visibility;
  is_default: boolean;
}

export interface NestedChildModel {
  field: string;
  child_type: string;
  soft_delete: boolean;
}

export interface CreationModel {
  builder_struct: string;
  initial_events: string[];
  start_fn_fields: string[];
}

export interface ParamModel {
  name: string;
  ty: string;
}

export interface GuardRule {
  condition: string;
  rejection: string;
}

export interface EmittedEvent {
  variant: string;
  condition?: string | null;
}

export interface CreusotContract {
  fn_name: string;
  kind: string;
  expr: string;
}

export interface EntityMethodModel {
  name: string;
  vis: Visibility;
  params: ParamModel[];
  return_type: string;
  idempotent_if: string[];
  guards: GuardRule[];
  emitted_events: EmittedEvent[];
  mutated_fields: string[];
  contracts: CreusotContract[];
}

export interface EntityModel {
  name: string;
  vis: Visibility;
  id_type?: string | null;
  event_enum?: string | null;
  snapshot_type?: string | null;
  fields: FieldModel[];
  nested: NestedChildModel[];
  created_by?: CreationModel | null;
  hydration: Record<string, string[]>;
  commands: Record<string, EntityMethodModel>;
  factories: Record<string, EntityMethodModel>;
  guards: Record<string, EntityMethodModel>;
  queries: Record<string, EntityMethodModel>;
  contracts: CreusotContract[];
}

export interface EventVariantModel {
  name: string;
  fields: ParamModel[];
}

export interface EventEnumModel {
  name: string;
  vis: Visibility;
  id_type?: string | null;
  variants: EventVariantModel[];
}

export interface RepoColumnModel {
  name: string;
  ty?: string | null;
  scope?: string | null;
  find_by: boolean;
  immutable: boolean;
}

export interface RepoModel {
  name: string;
  vis: Visibility;
  entity: string;
  id_type?: string | null;
  tbl_prefix?: string | null;
  in_op_only: boolean;
  forgettable: boolean;
  post_persist_hook?: string | null;
  columns: RepoColumnModel[];
}

export interface EventProjection {
  source_event: string;
  guard?: string | null;
  target_event: string;
}

export interface PublisherModel {
  name: string;
  target_event_enum?: string | null;
  channel: string;
  mappings: EventProjection[];
}

export interface AuthzCheck {
  kind: string;
  object?: string | null;
  action?: string | null;
  actor?: string | null;
}

export interface EffectModel {
  name: string;
  struct_name: string;
  vis: Visibility;
  io_cap: string;
  pause_cap: string;
  authority_cap: string;
  args_type: string;
  done_type: string;
  error_type: string;
  hosts: string[];
  queue_expr?: string | null;
  dedup_key_expr?: string | null;
  phases: string[];
  called_services: string[];
  spawned_effects: string[];
  authz_mints: AuthzCheck[];
  uses_io_permit: boolean;
  inline_calls: string[];
}

export interface TriggerEventMatch {
  event_enum?: string | null;
  variant: string;
  filter?: string | null;
}

export interface TriggerModel {
  subscriber: string;
  struct_name: string;
  channel: string;
  matched_events: TriggerEventMatch[];
  collapse_key?: string | null;
  target_effect?: string | null;
}

export interface SweepModel {
  name: string;
  struct_name: string;
  args_type: string;
  item_type: string;
  shard_type: string;
  error_type: string;
}

export interface LedgerPurposeModel {
  name: string;
  vis: Visibility;
  normal_balance: string;
  entity_account: boolean;
  balance_sheet_side: string;
}

export interface LedgerLegModel {
  account: string;
  direction: string;
  layer: string;
  amount?: string | null;
}

export interface LedgerTemplateModel {
  code: string;
  kind: string;
  entity_type?: string | null;
  accounts_type?: string | null;
  description?: string | null;
  legs: LedgerLegModel[];
}

export interface RejectionCodeEntry {
  variant?: string | null;
  code: string;
  description?: string | null;
}

export interface LiftEdge {
  source: string;
  unhandled_fatal: boolean;
}

export interface RejectionModel {
  name: string;
  vis: Visibility;
  is_leaf: boolean;
  codes: RejectionCodeEntry[];
  composes: string[];
  delegates: string[];
  lifts: LiftEdge[];
}

export interface ServiceMethodModel {
  name: string;
  vis: Visibility;
  is_async: boolean;
  ctx_kind?: string | null;
  return_type: string;
  authz_checks: AuthzCheck[];
  scopes: string[];
  steps: string[];
  uses_io_permit: boolean;
  ledger_posts: string[];
}

export interface ServiceModel {
  name: string;
  vis: Visibility;
  fields: ParamModel[];
  methods: Record<string, ServiceMethodModel>;
}

export interface SurfaceMethodModel {
  name: string;
  vis: Visibility;
  return_type: string;
  delegates_to: string[];
  authz_mints: AuthzCheck[];
}

export interface SurfaceModel {
  name: string;
  vis: Visibility;
  methods: Record<string, SurfaceMethodModel>;
}

export interface DecisionPolicyModel {
  process_type: string;
  definition_struct?: string | null;
  conclusion_enum?: string | null;
  hold_enum?: string | null;
  variables: string[];
  signals: string[];
  precedence: string[];
  holds: string[];
  reason_rules: string[];
  opens_case: boolean;
}

export interface ValueInvariantModel {
  name: string;
  vis: Visibility;
  kind: string;
  rule: string;
}

export interface DomainConfigModel {
  key: string;
  ty: string;
  visibility: string;
  default_expr?: string | null;
}

export interface EscapeHatch {
  kind: string;
  detail: string;
  symbol: string;
}

export interface CrateModel {
  name: string;
  path: string;
  layer: Layer;
  deps: string[];
  outbox_markers: string[];
  entities: Record<string, EntityModel>;
  events: Record<string, EventEnumModel>;
  repos: Record<string, RepoModel>;
  publishers: Record<string, PublisherModel>;
  effects: Record<string, EffectModel>;
  triggers: Record<string, TriggerModel>;
  sweeps: Record<string, SweepModel>;
  ledger_purposes: Record<string, LedgerPurposeModel>;
  ledger_templates: Record<string, LedgerTemplateModel>;
  rejections: Record<string, RejectionModel>;
  services: Record<string, ServiceModel>;
  surfaces: Record<string, SurfaceModel>;
  policies: Record<string, DecisionPolicyModel>;
  value_invariants: Record<string, ValueInvariantModel>;
  configs: Record<string, DomainConfigModel>;
  escape_hatches: EscapeHatch[];
}

export interface CausalEdge {
  from: string;
  relation: string;
  to: string;
  condition?: string | null;
}

export interface IngressRoute {
  server_crate: string;
  op_kind: string;
  op_name: string;
  target_calls: string[];
  rejection_family?: string | null;
}

export interface PlanPhase {
  name: string;
  after: string[];
  backing?: string | null;
}

export interface PlansModel {
  eod_phases: PlanPhase[];
  pii_erasure_phases: PlanPhase[];
}

export interface ParserWarning {
  hook: string;
  crate_name: string;
  message: string;
  file?: string | null;
}

export interface DomainAtlas {
  repo_name: string;
  git_ref: string;
  active_hooks: string[];
  crates: Record<string, CrateModel>;
  causal_edges: CausalEdge[];
  routes: IngressRoute[];
  plans: PlansModel;
  warnings: ParserWarning[];
}

export interface DiffItem {
  kind: ChangeKind;
  node_id: string;
  crate_name: string;
  summary: string;
  details: string[];
}

export interface BlastRadiusItem {
  touched_node: string;
  relation: string;
  impacted_node: string;
  note: string;
}

export interface CrateDepChange {
  kind: ChangeKind;
  from_crate: string;
  to_crate: string;
}

export interface CallPathReroute {
  node_id: string;
  crate_name: string;
  display: string;
  removed_edges: string[];
  added_edges: string[];
}

export type UseCaseImpactKind = "added" | "removed" | "rerouted" | "direct" | "transitive";

export interface UseCaseImpact {
  impact: UseCaseImpactKind;
  entry_id: string;
  entry_kind: string;
  crate_name: string;
  display: string;
  summary_tags: string[];
  witness_paths: string[][];
  touched_configs: string[];
  touched_entities: string[];
}

export interface InternalLogicChange {
  node_id: string;
  crate_name: string;
  display: string;
  reached_by: string[];
}

export interface DiffGraphNode {
  id: string;
  label: string;
  component: string;
  crate_name: string;
  kind: string;
  state: string;
}

export interface DiffGraphEdge {
  from: string;
  to: string;
  label: string;
  state: string;
  is_new_crate_dep: boolean;
}

export interface CallPathDiffGraph {
  nodes: DiffGraphNode[];
  edges: DiffGraphEdge[];
}

export interface DomainDiff {
  repo_name: string;
  base_ref: string;
  head_ref: string;
  crate_deps: CrateDepChange[];
  reroutes: CallPathReroute[];
  use_cases: UseCaseImpact[];
  internal_changes: InternalLogicChange[];
  call_path_graph?: CallPathDiffGraph;
  invariants: DiffItem[];
  ledger: DiffItem[];
  events_and_effects: DiffItem[];
  boundaries_and_authz: DiffItem[];
  escape_hatches: DiffItem[];
  plans: DiffItem[];
  blast_radius: BlastRadiusItem[];
  verify_in_rust: string[];
  warnings: string[];
}

export interface UiPayload {
  mode: "atlas" | "diff";
  repo_root?: string | null;
  github_url?: string | null;
  head_sha?: string | null;
  atlas: DomainAtlas;
  base_atlas?: DomainAtlas | null;
  diff?: DomainDiff | null;
  sourcemap: SourceMap;
  diff_sourcemap?: DiffSourceMap | null;
}

export interface InspectorTarget {
  nodeId: string;
  title: string;
  subtitle?: string;
  badge?: string;
  diffState?: ChangeKind | "blast" | null;
  details?: string[];
  baseLoc?: SourceLoc | null;
  headLoc?: SourceLoc | null;
}
