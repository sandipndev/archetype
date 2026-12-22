use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub mod diff;
pub use diff::{
    BlastRadiusItem, CallPathDiffGraph, CallPathReroute, ChangeKind, CrateDepChange, DiffGraphEdge,
    DiffGraphNode, DiffItem, DiffSourceMap, DiffSourceMapEntry, DomainDiff, InternalLogicChange,
    UseCaseImpact, UseCaseImpactKind,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLoc {
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceMap {
    pub git_ref: String,
    pub entries: BTreeMap<String, SourceMapEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMapEntry {
    pub output_line: Option<usize>,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
}

impl SourceMap {
    pub fn record(&mut self, node_id: impl Into<String>, loc: SourceLoc) {
        self.entries.insert(
            node_id.into(),
            SourceMapEntry {
                output_line: None,
                file: loc.file,
                start_line: loc.start_line,
                end_line: loc.end_line,
            },
        );
    }

    pub fn set_output_line(&mut self, node_id: &str, line: usize) {
        if let Some(entry) = self.entries.get_mut(node_id) {
            entry.output_line = Some(line);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Ingress,
    App,
    Domain,
    Lib,
    Adapter,
    Unknown,
}

impl Layer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ingress => "ingress",
            Self::App => "app",
            Self::Domain => "domain",
            Self::Lib => "lib",
            Self::Adapter => "adapter",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Pub,
    PubCrate,
    PubSuper,
    Private,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pub => "pub",
            Self::PubCrate => "pub(crate)",
            Self::PubSuper => "pub(super)",
            Self::Private => "priv",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainAtlas {
    pub repo_name: String,
    pub git_ref: String,
    pub active_hooks: BTreeSet<String>,
    pub crates: BTreeMap<String, CrateModel>,
    pub public_events: BTreeMap<String, PublicEventModule>,
    pub causal_edges: Vec<CausalEdge>,
    pub routes: Vec<IngressRoute>,
    pub plans: PlansModel,
    #[serde(skip)]
    pub call_graph: CallGraph,
    pub warnings: Vec<ParserWarning>,
}

impl DomainAtlas {
    pub fn new(repo_name: String, git_ref: String) -> Self {
        Self {
            repo_name,
            git_ref,
            active_hooks: BTreeSet::new(),
            crates: BTreeMap::new(),
            public_events: BTreeMap::new(),
            causal_edges: Vec::new(),
            routes: Vec::new(),
            plans: PlansModel::default(),
            call_graph: CallGraph::default(),
            warnings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrateModel {
    pub name: String,
    pub path: String,
    pub layer: Layer,
    pub deps: BTreeSet<String>,
    pub outbox_markers: BTreeSet<String>,
    pub entities: BTreeMap<String, EntityModel>,
    pub events: BTreeMap<String, EventEnumModel>,
    pub repos: BTreeMap<String, RepoModel>,
    pub publishers: BTreeMap<String, PublisherModel>,
    pub effects: BTreeMap<String, EffectModel>,
    pub triggers: BTreeMap<String, TriggerModel>,
    pub sweeps: BTreeMap<String, SweepModel>,
    pub hosts: Vec<HostRegistration>,
    pub ledger_purposes: BTreeMap<String, LedgerPurposeModel>,
    pub ledger_templates: BTreeMap<String, LedgerTemplateModel>,
    pub rejections: BTreeMap<String, RejectionModel>,
    pub faults: BTreeMap<String, FaultModel>,
    pub services: BTreeMap<String, ServiceModel>,
    pub surfaces: BTreeMap<String, SurfaceModel>,
    pub policies: BTreeMap<String, DecisionPolicyModel>,
    pub value_invariants: BTreeMap<String, ValueInvariantModel>,
    pub configs: BTreeMap<String, DomainConfigModel>,
    pub permission_sets: BTreeMap<String, PermissionSetModel>,
    pub escape_hatches: Vec<EscapeHatch>,
}

impl CrateModel {
    pub fn new(name: String, path: String, layer: Layer) -> Self {
        Self {
            name,
            path,
            layer,
            deps: BTreeSet::new(),
            outbox_markers: BTreeSet::new(),
            entities: BTreeMap::new(),
            events: BTreeMap::new(),
            repos: BTreeMap::new(),
            publishers: BTreeMap::new(),
            effects: BTreeMap::new(),
            triggers: BTreeMap::new(),
            sweeps: BTreeMap::new(),
            hosts: Vec::new(),
            ledger_purposes: BTreeMap::new(),
            ledger_templates: BTreeMap::new(),
            rejections: BTreeMap::new(),
            faults: BTreeMap::new(),
            services: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            policies: BTreeMap::new(),
            value_invariants: BTreeMap::new(),
            configs: BTreeMap::new(),
            permission_sets: BTreeMap::new(),
            escape_hatches: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
            && self.events.is_empty()
            && self.repos.is_empty()
            && self.publishers.is_empty()
            && self.effects.is_empty()
            && self.triggers.is_empty()
            && self.sweeps.is_empty()
            && self.hosts.is_empty()
            && self.ledger_purposes.is_empty()
            && self.ledger_templates.is_empty()
            && self.rejections.is_empty()
            && self.faults.is_empty()
            && self.services.is_empty()
            && self.surfaces.is_empty()
            && self.policies.is_empty()
            && self.value_invariants.is_empty()
            && self.configs.is_empty()
            && self.permission_sets.is_empty()
            && self.escape_hatches.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityModel {
    pub name: String,
    pub vis: Visibility,
    pub id_type: Option<String>,
    pub event_enum: Option<String>,
    pub snapshot_type: Option<String>,
    pub fields: Vec<FieldModel>,
    pub nested: Vec<NestedChildModel>,
    pub created_by: Option<CreationModel>,
    pub hydration: BTreeMap<String, BTreeSet<String>>,
    pub commands: BTreeMap<String, EntityMethodModel>,
    pub factories: BTreeMap<String, EntityMethodModel>,
    pub guards: BTreeMap<String, EntityMethodModel>,
    pub queries: BTreeMap<String, EntityMethodModel>,
    pub contracts: Vec<CreusotContract>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldModel {
    pub name: String,
    pub ty: String,
    pub vis: Visibility,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NestedChildModel {
    pub field: String,
    pub child_type: String,
    pub soft_delete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreationModel {
    pub builder_struct: String,
    pub initial_events: Vec<String>,
    pub start_fn_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    pub idempotent_if: Vec<String>,
    pub guards: Vec<GuardRule>,
    pub emitted_events: Vec<EmittedEvent>,
    pub mutated_fields: BTreeSet<String>,
    pub contracts: Vec<CreusotContract>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamModel {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardRule {
    pub condition: String,
    pub rejection: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmittedEvent {
    pub variant: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreusotContract {
    pub fn_name: String,
    pub kind: String,
    pub expr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventEnumModel {
    pub name: String,
    pub vis: Visibility,
    pub id_type: Option<String>,
    pub variants: Vec<EventVariantModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventVariantModel {
    pub name: String,
    pub fields: Vec<ParamModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoModel {
    pub name: String,
    pub vis: Visibility,
    pub entity: String,
    pub id_type: Option<String>,
    pub tbl_prefix: Option<String>,
    pub in_op_only: bool,
    pub forgettable: bool,
    pub post_persist_hook: Option<String>,
    pub columns: Vec<RepoColumnModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoColumnModel {
    pub name: String,
    pub ty: Option<String>,
    pub scope: Option<String>,
    pub find_by: bool,
    pub immutable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublisherModel {
    pub name: String,
    pub target_event_enum: Option<String>,
    pub channel: String,
    pub mappings: Vec<EventProjection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventProjection {
    pub source_event: String,
    pub guard: Option<String>,
    pub target_event: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectModel {
    pub name: String,
    pub struct_name: String,
    pub vis: Visibility,
    pub io_cap: String,
    pub pause_cap: String,
    pub authority_cap: String,
    pub args_type: String,
    pub done_type: String,
    pub error_type: String,
    pub hosts: BTreeSet<String>,
    pub queue_expr: Option<String>,
    pub dedup_key_expr: Option<String>,
    pub phases: Vec<String>,
    pub called_services: BTreeSet<String>,
    pub spawned_effects: BTreeSet<String>,
    pub authz_mints: Vec<AuthzCheck>,
    pub uses_io_permit: bool,
    pub inline_calls: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerModel {
    pub subscriber: String,
    pub struct_name: String,
    pub channel: String,
    pub matched_events: Vec<TriggerEventMatch>,
    pub collapse_key: Option<String>,
    pub target_effect: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerEventMatch {
    pub event_enum: Option<String>,
    pub variant: String,
    pub filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepModel {
    pub name: String,
    pub struct_name: String,
    pub args_type: String,
    pub item_type: String,
    pub shard_type: String,
    pub error_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HostRegistration {
    pub host_kind: String,
    pub effect_struct: String,
    pub trigger_struct: Option<String>,
    pub sweep_struct: Option<String>,
    pub in_fn: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerPurposeModel {
    pub name: String,
    pub vis: Visibility,
    pub normal_balance: String,
    pub entity_account: bool,
    pub balance_sheet_side: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerTemplateModel {
    pub code: String,
    pub kind: String,
    pub entity_type: Option<String>,
    pub accounts_type: Option<String>,
    pub description: Option<String>,
    pub legs: Vec<LedgerLegModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerLegModel {
    pub account: String,
    pub direction: String,
    pub layer: String,
    pub amount: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectionModel {
    pub name: String,
    pub vis: Visibility,
    pub is_leaf: bool,
    pub codes: Vec<RejectionCodeEntry>,
    pub composes: BTreeSet<String>,
    pub delegates: BTreeSet<String>,
    pub lifts: Vec<LiftEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectionCodeEntry {
    pub variant: Option<String>,
    pub code: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiftEdge {
    pub source: String,
    pub unhandled_fatal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultModel {
    pub name: String,
    pub vis: Visibility,
    pub classification: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceModel {
    pub name: String,
    pub vis: Visibility,
    pub fields: Vec<ParamModel>,
    pub methods: BTreeMap<String, ServiceMethodModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub is_async: bool,
    pub ctx_kind: Option<String>,
    pub return_type: String,
    pub authz_checks: Vec<AuthzCheck>,
    pub scopes: BTreeSet<String>,
    pub steps: Vec<String>,
    pub uses_io_permit: bool,
    pub ledger_posts: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AuthzCheck {
    pub kind: String,
    pub object: Option<String>,
    pub action: Option<String>,
    pub actor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceModel {
    pub name: String,
    pub vis: Visibility,
    pub methods: BTreeMap<String, SurfaceMethodModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub return_type: String,
    pub delegates_to: Vec<String>,
    pub authz_mints: Vec<AuthzCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionPolicyModel {
    pub process_type: String,
    pub definition_struct: Option<String>,
    pub conclusion_enum: Option<String>,
    pub hold_enum: Option<String>,
    pub variables: Vec<String>,
    pub signals: Vec<String>,
    pub precedence: Vec<String>,
    pub holds: Vec<String>,
    pub reason_rules: Vec<String>,
    pub opens_case: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueInvariantModel {
    pub name: String,
    pub vis: Visibility,
    pub kind: String,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainConfigModel {
    pub key: String,
    pub struct_name: Option<String>,
    pub ty: String,
    pub visibility: String,
    pub fields: Vec<FieldModel>,
    pub default_expr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionSetModel {
    pub name: String,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EscapeHatch {
    pub kind: String,
    pub detail: String,
    pub symbol: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicEventModule {
    pub module_tag: String,
    pub event_enum: String,
    pub variants: Vec<EventVariantModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CausalEdge {
    pub from: String,
    pub relation: String,
    pub to: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IngressRoute {
    pub server_crate: String,
    pub op_kind: String,
    pub op_name: String,
    pub target_calls: Vec<String>,
    pub rejection_family: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlansModel {
    pub eod_phases: Vec<PlanPhase>,
    pub pii_erasure_phases: Vec<PlanPhase>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlanPhase {
    pub name: String,
    pub after: Vec<String>,
    pub backing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParserWarning {
    pub hook: String,
    pub crate_name: String,
    pub message: String,
    pub file: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallGraph {
    pub nodes: BTreeMap<String, CallNode>,
    pub edges: Vec<CallEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallNode {
    pub id: String,
    pub kind: CallNodeKind,
    pub crate_name: String,
    pub display: String,
    pub is_entry_point: bool,
    pub body_hash: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallNodeKind {
    Route,
    Effect,
    Trigger,
    SurfaceFn,
    ServiceFn,
    EntityFn,
    HelperFn,
    Config,
    LedgerTemplate,
}

impl CallNodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::Effect => "effect",
            Self::Trigger => "trigger",
            Self::SurfaceFn => "surface",
            Self::ServiceFn => "service",
            Self::EntityFn => "entity",
            Self::HelperFn => "fn",
            Self::Config => "config",
            Self::LedgerTemplate => "ledger",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallEdgeKind {
    Calls,
    ConfigRead,
    ConfigWrite,
    SpawnsEffect,
    TriggersEffect,
    LedgerPost,
}

impl CallEdgeKind {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Calls => "calls",
            Self::ConfigRead => "reads",
            Self::ConfigWrite => "writes",
            Self::SpawnsEffect => "spawns",
            Self::TriggersEffect => "triggers",
            Self::LedgerPost => "posts",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallEdge {
    pub from: String,
    pub to: String,
    pub kind: CallEdgeKind,
}
