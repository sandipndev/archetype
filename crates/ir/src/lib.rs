use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod diff;
pub use diff::{ChangeKind, DiffItem, DiffSourceMap, DiffSourceMapEntry, DomainDiff};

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
    pub crates: BTreeMap<String, CrateModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plans: BTreeMap<String, ProcessPlanModel>,
    #[serde(default, skip_serializing_if = "MigrationSchema::is_empty")]
    pub migrations: MigrationSchema,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crate_graph: BTreeMap<String, CrateGraphNode>,
    pub warnings: Vec<ParserWarning>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrateGraphNode {
    pub name: String,
    pub path: String,
    pub layer: Layer,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspace_deps: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub external_deps: BTreeMap<String, String>,
}

impl DomainAtlas {
    pub fn new(repo_name: String, git_ref: String) -> Self {
        Self {
            repo_name,
            git_ref,
            crates: BTreeMap::new(),
            plans: BTreeMap::new(),
            migrations: MigrationSchema::default(),
            crate_graph: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrateModel {
    pub name: String,
    pub path: String,
    pub layer: Layer,
    pub entities: BTreeMap<String, EntityModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, ValueObjectModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<String, ServiceModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effects: BTreeMap<String, EffectModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entrypoints: BTreeMap<String, EntrypointModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ledger_templates: BTreeMap<String, LedgerTemplateModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ledger_accounts: BTreeMap<String, LedgerAccountSetModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub velocity_limits: BTreeMap<String, VelocityLimitModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gql_schema: BTreeMap<String, GqlSchemaItem>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rejections: BTreeMap<String, RejectionModel>,
}

impl CrateModel {
    pub fn new(name: String, path: String, layer: Layer) -> Self {
        Self {
            name,
            path,
            layer,
            entities: BTreeMap::new(),
            values: BTreeMap::new(),
            services: BTreeMap::new(),
            effects: BTreeMap::new(),
            entrypoints: BTreeMap::new(),
            ledger_templates: BTreeMap::new(),
            ledger_accounts: BTreeMap::new(),
            velocity_limits: BTreeMap::new(),
            gql_schema: BTreeMap::new(),
            rejections: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
            && self.values.is_empty()
            && self.services.is_empty()
            && self.effects.is_empty()
            && self.entrypoints.is_empty()
            && self.ledger_templates.is_empty()
            && self.ledger_accounts.is_empty()
            && self.velocity_limits.is_empty()
            && self.gql_schema.is_empty()
            && self.rejections.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityModel {
    pub name: String,
    pub vis: Visibility,
    pub id_type: Option<String>,
    pub event_enum: Option<String>,
    pub snapshot_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshot_fields: Vec<FieldModel>,
    /// 1. Fields (type, optional or not) & nested child entities
    pub fields: Vec<FieldModel>,
    pub nested: Vec<NestedChildModel>,
    /// 2. Events and their fields
    pub events: Vec<EventVariantModel>,
    /// 3. Creation: what it needs, what is checked, initial events & values
    pub created_by: Option<CreationModel>,
    /// 4 & 5. Commands, factories, and guard methods (refusals, idempotency, emitted events + values)
    pub commands: BTreeMap<String, EntityMethodModel>,
    pub factories: BTreeMap<String, EntityMethodModel>,
    pub guards: BTreeMap<String, EntityMethodModel>,
    /// 6. Inferred order of events
    pub event_order: Vec<EventTransition>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub event_order_incomplete: bool,
    /// 7. What each event changes (TryFromEvents + derived state)
    pub hydration: BTreeMap<String, Vec<FieldChange>>,
    /// 8. Domain functions with a rule (plain getters omitted) & entity ordering (`Ord`)
    pub queries: BTreeMap<String, EntityQueryModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    /// 9. Who uses this entity
    pub used_by: Vec<EntityCaller>,
    /// 10a. Public events emitted out of this entity
    pub public_events: Vec<EntityPublicEvent>,
    /// 10b. Database persistence & columns (from EsRepo)
    pub persistence: Option<EntityPersistenceModel>,
    pub contracts: Vec<CreusotContract>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldModel {
    pub name: String,
    pub ty: String,
    pub vis: Visibility,
    pub is_optional: bool,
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
    pub fields: Vec<CreationFieldModel>,
    pub guards: Vec<GuardRule>,
    pub initial_events: Vec<EmittedEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreationFieldModel {
    pub name: String,
    pub ty: String,
    pub is_optional: bool,
    pub is_start_fn: bool,
    pub has_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    pub idempotent_if: Vec<IdempotencyRule>,
    pub guards: Vec<GuardRule>,
    pub emitted_events: Vec<EmittedEvent>,
    pub mutated_fields: Vec<FieldChange>,
    pub contracts: Vec<CreusotContract>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow: Vec<FlowStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityQueryModel {
    pub name: String,
    pub vis: Visibility,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IdempotencyRule {
    pub already_applied: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamModel {
    pub name: String,
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GuardRule {
    pub condition: String,
    pub rejection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_helper: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_fault: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EmittedEvent {
    pub variant: String,
    pub fields: Vec<EventFieldValue>,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EventFieldValue {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub op: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EventTransition {
    pub from: String,
    pub to: String,
    pub via: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub field_serde: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityCaller {
    pub caller_crate: String,
    pub caller_kind: String,
    pub caller_name: String,
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityPublicEvent {
    pub source_event: String,
    pub guard: Option<String>,
    pub target_event: String,
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityPersistenceModel {
    pub repo_name: String,
    pub tbl_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tbl: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events_tbl: Option<String>,
    pub in_op_only: bool,
    pub forgettable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft_delete: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snapshot: bool,
    pub post_persist_hook: Option<String>,
    pub columns: Vec<RepoColumnModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_fns: BTreeMap<String, RepoCustomFnModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoCustomFnModel {
    pub name: String,
    pub vis: Visibility,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sql_queries: Vec<RepoSqlQuery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepoSqlQuery {
    pub sql: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepoColumnModel {
    pub name: String,
    pub ty: Option<String>,
    pub scope: Option<String>,
    pub find_by: bool,
    pub list_by: bool,
    pub list_for: bool,
    pub immutable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nullable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_expr: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    Struct,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueObjectModel {
    pub name: String,
    pub vis: Visibility,
    pub kind: ValueKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<EventVariantModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub constructors: BTreeMap<String, ValueMethodModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, ValueMethodModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assertions: BTreeMap<String, ValueMethodModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub functions: BTreeMap<String, ValueMethodModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serde_attr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_def: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consts: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub idempotent_if: Vec<IdempotencyRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guards: Vec<GuardRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mutated_fields: Vec<FieldChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow: Vec<FlowStmt>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationSchema {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: BTreeMap<String, SqlTableModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub enums: BTreeMap<String, SqlEnumModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub objects: BTreeMap<String, SqlObjectModel>,
}

impl MigrationSchema {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.enums.is_empty() && self.objects.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlTableModel {
    pub name: String,
    pub crate_name: String,
    pub file: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<SqlColumnModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<SqlIndexModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SqlColumnModel {
    pub name: String,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SqlIndexModel {
    pub name: String,
    pub unique: bool,
    pub columns: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub where_clause: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlEnumModel {
    pub name: String,
    pub crate_name: String,
    pub file: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlObjectModel {
    pub kind: String,
    pub name: String,
    pub crate_name: String,
    pub file: String,
    pub definition: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Orchestrator,
    Aggregate,
}

impl ServiceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Orchestrator => "orchestrator",
            Self::Aggregate => "aggregate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceDepKind {
    Repo,
    Service,
    Ledger,
    JobSpawner,
    Other,
}

impl ServiceDepKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Service => "service",
            Self::Ledger => "ledger",
            Self::JobSpawner => "job",
            Self::Other => "dep",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ServiceDepModel {
    pub field: String,
    pub ty: String,
    pub kind: ServiceDepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_crate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_entity: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceCtxKind {
    Write,
    Query,
    Io,
    Caller,
    None,
}

impl ServiceCtxKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::Query => "query",
            Self::Io => "io",
            Self::Caller => "caller",
            Self::None => "fn",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStepKind {
    EntityCreate,
    EntityCommand,
    EntityGuard,
    EntityQuery,
    RepoOp,
    ServiceCall,
    LedgerCall,
    JobSpawn,
    SubEffectCall,
    Wake,
    ExternalIo,
}

impl ServiceStepKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EntityCreate => "create",
            Self::EntityCommand => "cmd",
            Self::EntityGuard => "guard",
            Self::EntityQuery => "query",
            Self::RepoOp => "repo",
            Self::ServiceCall => "service",
            Self::LedgerCall => "ledger",
            Self::JobSpawn => "spawn",
            Self::SubEffectCall => "effect",
            Self::Wake => "wake",
            Self::ExternalIo => "io",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ServiceCallStep {
    pub kind: ServiceStepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_crate: Option<String>,
    pub target: String,
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceModel {
    pub name: String,
    pub vis: Visibility,
    pub kind: ServiceKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<ServiceDepModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub operations: BTreeMap<String, ServiceMethodModel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub queries: BTreeMap<String, ServiceMethodModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceMethodModel {
    pub name: String,
    pub vis: Visibility,
    pub ctx_kind: ServiceCtxKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamModel>,
    pub return_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_bounds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ServiceCallStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow: Vec<FlowStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub called_by: Vec<EntityCaller>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectHostKind {
    Synchronous,
    Job,
    Sweep,
    Subscription,
    KeyedSubscription,
    Inbox,
    Resident,
    Batch,
    SubEffect,
    Unregistered,
}

impl EffectHostKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Synchronous => "sync",
            Self::Job => "job",
            Self::Sweep => "sweep",
            Self::Subscription => "subscription",
            Self::KeyedSubscription => "keyed_sub",
            Self::Inbox => "inbox",
            Self::Resident => "resident",
            Self::Batch => "batch",
            Self::SubEffect => "sub_effect",
            Self::Unregistered => "effect",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectIo {
    DbOnly,
    WithIo,
}

impl EffectIo {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DbOnly => "db_only",
            Self::WithIo => "with_io",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectPause {
    NeverPauses,
    MayPause,
}

impl EffectPause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeverPauses => "never_pauses",
            Self::MayPause => "may_pause",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectStageKind {
    Tx,
    Io,
}

impl EffectStageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tx => "tx",
            Self::Io => "io",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EffectHostMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedup_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep_struct: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep_item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep_shard: Option<String>,
}

impl EffectHostMeta {
    pub fn is_empty(&self) -> bool {
        self.queue.is_none()
            && self.key.is_none()
            && self.dedup_key.is_none()
            && self.max_concurrent.is_none()
            && self.sweep_struct.is_none()
            && self.sweep_item.is_none()
            && self.sweep_shard.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EffectAuthz {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EffectStage {
    pub kind: EffectStageKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authz: Vec<EffectAuthz>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ServiceCallStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectModel {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_name: Option<String>,
    pub vis: Visibility,
    pub host: EffectHostKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_meta: Option<EffectHostMeta>,
    pub io: EffectIo,
    pub pause: EffectPause,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherits: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_bounds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<EffectStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawner_struct: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_spawn: Vec<FlowStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_flow: Vec<FlowStmt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consts: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggered_by: Vec<EffectTrigger>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub called_by: Vec<EntityCaller>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EffectTrigger {
    pub trigger_struct: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscriber: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow: Vec<FlowStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessPlanModel {
    pub name: String,
    pub crate_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator_crate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator_effect: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phases: Vec<PlanPhaseModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PlanPhaseModel {
    pub name: String,
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_crate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrypointKind {
    GqlQuery,
    GqlMutation,
    GqlSubscription,
    HttpRoute,
}

impl EntrypointKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GqlQuery => "gql_query",
            Self::GqlMutation => "gql_mutation",
            Self::GqlSubscription => "gql_subscription",
            Self::HttpRoute => "http_route",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrypointModel {
    pub name: String,
    pub kind: EntrypointKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamModel>,
    pub return_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ServiceCallStep>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LedgerPostingEntry {
    pub direction: String,
    pub layer: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerTemplateModel {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<LedgerPostingEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub posted_by: Vec<EntityCaller>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VelocityLimitModel {
    pub name: String,
    pub layer: String,
    pub direction: String,
    pub amount: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ParserWarning {
    pub hook: String,
    pub crate_name: String,
    pub message: String,
    pub file: Option<String>,
}

/// Universal 9-primitive Flow IR for deterministic lowering of entity methods,
/// value object invariants, service operations, effects (`run` / `on_spawn`),
/// and outbox/ephemeral triggers (`from_event`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FlowStmt {
    IdempotentOn {
        rule: String,
    },
    Computes {
        binding: String,
        expr: String,
    },
    If {
        cond: String,
        then_branch: Vec<FlowStmt>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        else_branch: Vec<FlowStmt>,
    },
    Match {
        expr: String,
        arms: Vec<FlowMatchArm>,
    },
    For {
        pat: String,
        iter: String,
        body: Vec<FlowStmt>,
    },
    Loop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cond: Option<String>,
        body: Vec<FlowStmt>,
    },
    Reject {
        err: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<String>,
    },
    Fault {
        err: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<String>,
    },
    Emit {
        event: String,
    },
    Call {
        expr: String,
    },
    Pause {
        expr: String,
    },
    Return {
        expr: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FlowMatchArm {
    pub pat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    pub body: Vec<FlowStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerAccountSetModel {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generic_params: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GqlSchemaKind {
    Scalar,
    Type,
    Input,
    Enum,
}

impl GqlSchemaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Type => "type",
            Self::Input => "input",
            Self::Enum => "enum",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GqlSchemaItem {
    pub name: String,
    pub kind: GqlSchemaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<ParamModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectionModel {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classify: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<(String, Option<String>)>,
}
