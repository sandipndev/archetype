export interface SourceLoc {
  file: string;
  start_line: number;
  end_line: number;
}

export interface SpecDiffBlock {
  id: string;
  category: string;
  crate_name: string;
  title: string;
  change: "added" | "removed" | "modified" | "unchanged" | string;
  before: string;
  after: string;
  base_loc: SourceLoc | null;
  head_loc: SourceLoc | null;
}

// ── DomainAtlas IR (mirrors crates/ir/src/lib.rs 1:1) ──────────────────────

export type Layer = "ingress" | "app" | "domain" | "lib" | "adapter" | "unknown";
export type Visibility = "pub" | "pub_crate" | "pub_super" | "private";
export type ValueKind = "struct" | "enum";

export interface DomainAtlas {
  repo_name: string;
  git_ref: string;
  crates: Record<string, CrateModel>;
  plans?: Record<string, ProcessPlanModel>;
  migrations?: MigrationSchema;
  warnings: ParserWarning[];
}

export interface CrateModel {
  name: string;
  path: string;
  layer: Layer;
  entities: Record<string, EntityModel>;
  values?: Record<string, ValueObjectModel>;
  services?: Record<string, ServiceModel>;
  effects?: Record<string, EffectModel>;
  entrypoints?: Record<string, EntrypointModel>;
  ledger_templates?: Record<string, LedgerTemplateModel>;
  velocity_limits?: Record<string, VelocityLimitModel>;
}

export interface EntityModel {
  name: string;
  vis: Visibility;
  id_type: string | null;
  event_enum: string | null;
  snapshot_type: string | null;
  fields: FieldModel[];
  nested: NestedChildModel[];
  events: EventVariantModel[];
  created_by: CreationModel | null;
  commands: Record<string, EntityMethodModel>;
  factories: Record<string, EntityMethodModel>;
  guards: Record<string, EntityMethodModel>;
  event_order: EventTransition[];
  event_order_incomplete?: boolean;
  hydration: Record<string, FieldChange[]>;
  queries: Record<string, EntityQueryModel>;
  ordering?: string | null;
  used_by: EntityCaller[];
  public_events: EntityPublicEvent[];
  persistence: EntityPersistenceModel | null;
  contracts: CreusotContract[];
}

export interface FieldModel {
  name: string;
  ty: string;
  vis: Visibility;
  is_optional: boolean;
  is_default: boolean;
}

export interface NestedChildModel {
  field: string;
  child_type: string;
  soft_delete: boolean;
}

export interface CreationModel {
  builder_struct: string;
  fields: CreationFieldModel[];
  guards: GuardRule[];
  initial_events: EmittedEvent[];
}

export interface CreationFieldModel {
  name: string;
  ty: string;
  is_optional: boolean;
  is_start_fn: boolean;
  has_default: boolean;
}

export interface EntityMethodModel {
  name: string;
  vis: Visibility;
  params: ParamModel[];
  return_type: string;
  idempotent_if: IdempotencyRule[];
  guards: GuardRule[];
  emitted_events: EmittedEvent[];
  mutated_fields: FieldChange[];
  contracts: CreusotContract[];
}

export interface EntityQueryModel {
  name: string;
  vis: Visibility;
  params: ParamModel[];
  return_type: string;
  rule: string;
}

export interface IdempotencyRule {
  already_applied: string;
  resets_on?: string | null;
  snapshot?: string | null;
}

export interface ParamModel {
  name: string;
  ty: string;
}

export interface GuardRule {
  condition: string;
  rejection: string;
  via_helper?: string | null;
  is_fault?: boolean;
}

export interface EmittedEvent {
  variant: string;
  fields: EventFieldValue[];
  condition: string | null;
}

export interface EventFieldValue {
  name: string;
  value: string;
}

export interface FieldChange {
  field: string;
  op: string;
  value: string;
}

export interface EventTransition {
  from: string;
  to: string;
  via: string;
  condition?: string | null;
}

export interface CreusotContract {
  fn_name: string;
  kind: string;
  expr: string;
}

export interface EventVariantModel {
  name: string;
  fields: ParamModel[];
}

export interface EntityCaller {
  caller_crate: string;
  caller_kind: string;
  caller_name: string;
  method: string;
}

export interface EntityPublicEvent {
  source_event: string;
  guard: string | null;
  target_event: string;
  channel: string;
}

export interface EntityPersistenceModel {
  repo_name: string;
  tbl_prefix: string | null;
  tbl?: string | null;
  events_tbl?: string | null;
  in_op_only: boolean;
  forgettable: boolean;
  soft_delete?: boolean;
  snapshot?: boolean;
  post_persist_hook: string | null;
  columns: RepoColumnModel[];
  custom_fns?: Record<string, RepoCustomFnModel>;
}

export interface RepoCustomFnModel {
  name: string;
  vis: Visibility;
  params: ParamModel[];
  return_type: string;
  sql_queries?: RepoSqlQuery[];
  body?: string | null;
}

export interface RepoSqlQuery {
  sql: string;
  args?: string[];
}

export interface RepoColumnModel {
  name: string;
  ty: string | null;
  scope: string | null;
  find_by: boolean;
  list_by: boolean;
  list_for: boolean;
  immutable: boolean;
  nullable?: boolean;
  parent?: boolean;
  virtual_expr?: string | null;
}

export interface ValueObjectModel {
  name: string;
  vis: Visibility;
  kind: ValueKind;
  fields?: FieldModel[];
  variants?: EventVariantModel[];
  constructors?: Record<string, ValueMethodModel>;
  commands?: Record<string, ValueMethodModel>;
  assertions?: Record<string, ValueMethodModel>;
  functions?: Record<string, ValueMethodModel>;
  ordering?: string | null;
  used_by?: string[];
}

export interface ValueMethodModel {
  name: string;
  vis: Visibility;
  params: ParamModel[];
  return_type: string;
  idempotent_if?: IdempotencyRule[];
  guards?: GuardRule[];
  mutated_fields?: FieldChange[];
  body?: string | null;
}

export type ServiceKind = "orchestrator" | "aggregate";
export type ServiceDepKind = "repo" | "service" | "ledger" | "job_spawner" | "other";
export type ServiceCtxKind = "write" | "query" | "io" | "caller" | "none";
export type ServiceStepKind =
  | "entity_create"
  | "entity_command"
  | "entity_guard"
  | "entity_query"
  | "repo_op"
  | "service_call"
  | "ledger_call"
  | "job_spawn"
  | "sub_effect_call"
  | "wake"
  | "external_io";

export interface ServiceDepModel {
  field: string;
  ty: string;
  kind: ServiceDepKind;
  target_crate?: string | null;
  target_entity?: string | null;
}

export interface ServiceCallStep {
  kind: ServiceStepKind;
  target_crate?: string | null;
  target: string;
  method: string;
}

export interface ServiceMethodModel {
  name: string;
  vis: Visibility;
  ctx_kind: ServiceCtxKind;
  params?: ParamModel[];
  return_type: string;
  rejection?: string | null;
  scope_bounds?: string[];
  grants?: string[];
  steps?: ServiceCallStep[];
  called_by?: EntityCaller[];
}

export interface ServiceModel {
  name: string;
  vis: Visibility;
  kind: ServiceKind;
  dependencies?: ServiceDepModel[];
  operations?: Record<string, ServiceMethodModel>;
  queries?: Record<string, ServiceMethodModel>;
}

export type EffectHostKind =
  | "synchronous"
  | "job"
  | "sweep"
  | "subscription"
  | "keyed_subscription"
  | "inbox"
  | "resident"
  | "batch"
  | "sub_effect"
  | "unregistered";

export type EffectIo = "db_only" | "with_io";
export type EffectPause = "never_pauses" | "may_pause";
export type EffectStageKind = "tx" | "io";

export interface EffectHostMeta {
  queue?: string | null;
  key?: string | null;
  dedup_key?: string | null;
  max_concurrent?: string | null;
  sweep_struct?: string | null;
  sweep_item?: string | null;
  sweep_shard?: string | null;
}

export interface EffectAuthz {
  kind: string;
  object?: string | null;
  action?: string | null;
  actor?: string | null;
}

export interface EffectStage {
  kind: EffectStageKind;
  authz?: EffectAuthz[];
  steps?: ServiceCallStep[];
}

export interface EffectTrigger {
  trigger_struct: string;
  subscriber?: string | null;
  events?: string[];
}

export interface PlanPhaseModel {
  name: string;
  blocking: boolean;
  effect_crate?: string | null;
  effect?: string | null;
  after?: string[];
}

export interface ProcessPlanModel {
  name: string;
  crate_name: string;
  orchestrator_crate?: string | null;
  orchestrator_effect?: string | null;
  phases?: PlanPhaseModel[];
}

export type EntrypointKind =
  | "gql_query"
  | "gql_mutation"
  | "gql_subscription"
  | "http_route";

export interface EntrypointModel {
  name: string;
  kind: EntrypointKind;
  params?: ParamModel[];
  return_type: string;
  steps?: ServiceCallStep[];
  events?: string[];
}

export interface LedgerPostingEntry {
  direction: string;
  layer: string;
  account: string;
  units?: string | null;
  currency?: string | null;
  entry_type?: string | null;
}

export interface LedgerTemplateModel {
  code: string;
  side?: string | null;
  entity_type?: string | null;
  journal?: string | null;
  effective?: string | null;
  entries?: LedgerPostingEntry[];
  posted_by?: EntityCaller[];
}

export interface VelocityLimitModel {
  name: string;
  layer: string;
  direction: string;
  amount: string;
  condition?: string | null;
}

export interface EffectModel {
  name: string;
  effect_name?: string | null;
  vis: Visibility;
  host: EffectHostKind;
  host_meta?: EffectHostMeta | null;
  io: EffectIo;
  pause: EffectPause;
  inherits?: string | null;
  args?: string | null;
  done?: string | null;
  rejection?: string | null;
  scope_bounds?: string[];
  stages?: EffectStage[];
  triggered_by?: EffectTrigger[];
  called_by?: EntityCaller[];
}

export interface MigrationSchema {
  tables?: Record<string, SqlTableModel>;
  enums?: Record<string, SqlEnumModel>;
  objects?: Record<string, SqlObjectModel>;
}

export interface SqlTableModel {
  name: string;
  crate_name: string;
  file: string;
  columns?: SqlColumnModel[];
  constraints?: string[];
  indexes?: SqlIndexModel[];
  partition_by?: string | null;
}

export interface SqlColumnModel {
  name: string;
  definition: string;
}

export interface SqlIndexModel {
  name: string;
  unique: boolean;
  columns: string;
  include?: string | null;
  where_clause?: string | null;
}

export interface SqlEnumModel {
  name: string;
  crate_name: string;
  file: string;
  variants: string[];
}

export interface SqlObjectModel {
  kind: string;
  name: string;
  crate_name: string;
  file: string;
  definition: string;
}

export interface ParserWarning {
  hook: string;
  crate_name: string;
  message: string;
  file: string | null;
}

export type ChangeKind = "added" | "removed" | "modified";

export interface DiffItem {
  kind: ChangeKind;
  node_id: string;
  crate_name: string;
  summary: string;
  details: string[];
}

export interface DomainDiff {
  repo_name: string;
  base_ref: string;
  head_ref: string;
  entities: DiffItem[];
  values?: DiffItem[];
  services?: DiffItem[];
  effects?: DiffItem[];
  entrypoints?: DiffItem[];
  plans?: DiffItem[];
  ledger?: DiffItem[];
  migrations?: DiffItem[];
  warnings: string[];
}

export interface UiPayload {
  mode: "atlas" | "diff";
  repo_name: string;
  base_ref: string | null;
  head_ref: string;
  repo_root: string | null;
  github_url: string | null;
  base_sha?: string | null;
  head_sha: string | null;
  raw_text: string;
  blocks: SpecDiffBlock[];
  atlas?: DomainAtlas;
  base_atlas?: DomainAtlas;
  diff?: DomainDiff;
  sourcemap?: Record<string, SourceLoc>;
  base_sourcemap?: Record<string, SourceLoc>;
  sources?: Record<string, string>;
  base_sources?: Record<string, string>;
}

export function visStr(v: Visibility | string): string {
  switch (v) {
    case "pub":
      return "pub";
    case "pub_crate":
      return "pub(crate)";
    case "pub_super":
      return "pub(super)";
    case "private":
    case "priv":
      return "priv";
    default:
      return v;
  }
}
