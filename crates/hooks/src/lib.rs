use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;

use archetype_ir::{
    CausalEdge, DecisionPolicyModel, DomainConfigModel, EffectModel, EntityModel, EscapeHatch,
    EventEnumModel, FaultModel, HostRegistration, IngressRoute, LedgerPurposeModel,
    LedgerTemplateModel, ParserWarning, PermissionSetModel, PlanPhase, PublicEventModule,
    PublisherModel, RejectionModel, RepoModel, ServiceModel, SourceLoc, SurfaceModel, SweepModel,
    TriggerModel, ValueInvariantModel,
};
use archetype_loader::{LoadedFile, LoadedRepo};
use rayon::prelude::*;

pub struct ParsedFile<'a> {
    pub file: &'a LoadedFile,
    pub ast: syn::File,
}

impl Deref for ParsedFile<'_> {
    type Target = LoadedFile;
    fn deref(&self) -> &Self::Target {
        self.file
    }
}

pub mod ast_util;
pub mod cala;
pub mod callgraph;
pub mod decision_policy;
pub mod effects;
pub mod errlanes;
pub mod es_entity;
pub mod graphql;
pub mod obix;
pub mod plans;
pub mod use_case;
pub mod value_invariants;
pub mod visibility_and_hatches;

#[derive(Debug, Default)]
pub struct FileFacts {
    pub crate_name: String,
    pub rel_path: String,
    pub const_strings: BTreeMap<String, String>,
    pub outbox_markers: BTreeSet<String>,
    pub entities: Vec<EntityModel>,
    pub entity_impls: Vec<es_entity::EntityImplFragment>,
    pub entity_creations: Vec<(String, archetype_ir::CreationModel)>,
    pub entity_hydrations: Vec<(String, BTreeMap<String, BTreeSet<String>>)>,
    pub events: Vec<EventEnumModel>,
    pub repos: Vec<RepoModel>,
    pub publishers: Vec<PublisherModel>,
    pub public_event_modules: Vec<PublicEventModule>,
    pub effects: Vec<EffectModel>,
    pub job_effect_args: BTreeMap<String, (Option<String>, Option<String>)>,
    pub triggers: Vec<TriggerModel>,
    pub sweeps: Vec<SweepModel>,
    pub hosts: Vec<HostRegistration>,
    pub ledger_purposes: Vec<LedgerPurposeModel>,
    pub ledger_templates: Vec<LedgerTemplateModel>,
    pub rejections: Vec<RejectionModel>,
    pub faults: Vec<FaultModel>,
    pub services: Vec<ServiceModel>,
    pub surfaces: Vec<SurfaceModel>,
    pub policies: Vec<DecisionPolicyModel>,
    pub value_invariants: Vec<ValueInvariantModel>,
    pub configs: Vec<DomainConfigModel>,
    pub permission_sets: Vec<PermissionSetModel>,
    pub routes: Vec<IngressRoute>,
    pub eod_phases: Vec<PlanPhase>,
    pub pii_erasure_phases: Vec<PlanPhase>,
    pub escape_hatches: Vec<EscapeHatch>,
    pub causal_edges: Vec<CausalEdge>,
    pub struct_types: Vec<callgraph::StructTypeFact>,
    pub type_aliases: Vec<(String, String)>,
    pub fn_calls: Vec<callgraph::FnCallFact>,
    pub source_locs: Vec<(String, SourceLoc)>,
    pub warnings: Vec<ParserWarning>,
}

pub trait Hook: Send + Sync {
    fn id(&self) -> &'static str;
    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts);
}

pub fn run_all_hooks(repo: &LoadedRepo) -> (BTreeSet<String>, Vec<FileFacts>) {
    let active = repo.active_hooks();
    let mut hooks: Vec<Box<dyn Hook>> = Vec::new();

    if active.contains("es-entity") {
        hooks.push(Box::new(es_entity::EsEntityHook));
    }
    if active.contains("effects") || active.contains("job") {
        hooks.push(Box::new(effects::EffectsHook));
    }
    if active.contains("obix") {
        hooks.push(Box::new(obix::ObixHook));
    }
    if active.contains("cala") {
        hooks.push(Box::new(cala::CalaHook));
    }
    if active.contains("errlanes") {
        hooks.push(Box::new(errlanes::ErrlanesHook));
    }
    if active.contains("use-case") {
        hooks.push(Box::new(use_case::UseCaseHook));
    }
    if active.contains("graphql") {
        hooks.push(Box::new(graphql::GraphqlHook));
    }
    if active.contains("decision-policy") {
        hooks.push(Box::new(decision_policy::DecisionPolicyHook));
    }
    if active.contains("value-invariants") {
        hooks.push(Box::new(value_invariants::ValueInvariantsHook));
    }
    if active.contains("plans") {
        hooks.push(Box::new(plans::PlansHook));
    }
    hooks.push(Box::new(visibility_and_hatches::VisibilityAndHatchesHook));
    hooks.push(Box::new(callgraph::CallGraphHook));

    let facts: Vec<FileFacts> = repo
        .files
        .par_iter()
        .map(|file| {
            let mut out = FileFacts {
                crate_name: file.crate_name.clone(),
                rel_path: file.rel_path.clone(),
                ..Default::default()
            };
            let ast = match syn::parse_file(&file.source) {
                Ok(ast) => ast,
                Err(err) => {
                    out.warnings.push(ParserWarning {
                        hook: "loader".to_string(),
                        crate_name: file.crate_name.clone(),
                        message: format!("syn parse error: {err}"),
                        file: Some(file.rel_path.clone()),
                    });
                    return out;
                }
            };
            let pf = ParsedFile { file, ast };
            collect_consts(&pf, &mut out);
            collect_outbox_markers(&pf, &mut out);
            for hook in &hooks {
                hook.extract_file(&pf, &mut out);
            }
            out
        })
        .collect();

    (active, facts)
}

fn collect_consts(file: &ParsedFile<'_>, out: &mut FileFacts) {
    use syn::visit::Visit;
    struct ConstVisitor<'a>(&'a mut BTreeMap<String, String>);
    impl<'ast> Visit<'ast> for ConstVisitor<'_> {
        fn visit_item_const(&mut self, c: &'ast syn::ItemConst) {
            if let Some(val) = ast_util::extract_str_lit(&c.expr) {
                self.0.insert(c.ident.to_string(), val);
            } else if let syn::Expr::Call(call) = &*c.expr
                && call.args.len() == 1
                && let Some(val) = ast_util::extract_str_lit(&call.args[0])
            {
                self.0.insert(c.ident.to_string(), val);
            }
        }
    }
    ConstVisitor(&mut out.const_strings).visit_file(&file.ast);
}

fn collect_outbox_markers(file: &ParsedFile<'_>, out: &mut FileFacts) {
    use syn::visit::Visit;
    struct MarkerVisitor<'a>(&'a mut BTreeSet<String>);
    impl<'ast> Visit<'ast> for MarkerVisitor<'_> {
        fn visit_trait_bound(&mut self, node: &'ast syn::TraitBound) {
            if let Some(seg) = node.path.segments.last()
                && seg.ident == "OutboxEventMarker"
                && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(ty) = arg
                        && let Some(name) = ast_util::type_last_ident(ty)
                    {
                        self.0.insert(name);
                    }
                }
            }
            syn::visit::visit_trait_bound(self, node);
        }
    }
    MarkerVisitor(&mut out.outbox_markers).visit_file(&file.ast);
}
