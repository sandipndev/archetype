use std::collections::BTreeMap;
use std::ops::Deref;

use archetype_ir::{
    CreationFieldModel, EntityModel, EventEnumModel, FieldChange, FieldModel, GqlSchemaItem,
    ParserWarning, RejectionModel, SourceLoc,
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
pub mod callers;
pub mod effects;
pub mod es_entity;
pub mod flow_ir;
pub mod ingress;
pub mod ledger;
pub mod services;

#[derive(Debug, Default)]
pub struct FileFacts {
    pub crate_name: String,
    pub rel_path: String,
    pub entities: Vec<EntityModel>,
    pub entity_impls: Vec<es_entity::EntityImplFragment>,
    pub creation_structs: BTreeMap<String, Vec<CreationFieldModel>>,
    pub creation_constructors: BTreeMap<String, (Vec<CreationFieldModel>, SourceLoc)>,
    pub entity_creations: Vec<es_entity::CreationFragment>,
    pub entity_hydrations: Vec<(String, BTreeMap<String, Vec<(FieldChange, SourceLoc)>>)>,
    pub entity_derived_effects: Vec<(String, es_entity::DerivedStateEffects)>,
    pub entity_orderings: Vec<(String, String, SourceLoc)>,
    pub branch_rules: Vec<es_entity::BranchRuleFact>,
    pub events: Vec<(EventEnumModel, BTreeMap<String, SourceLoc>)>,
    pub repos: Vec<es_entity::RepoFragment>,
    pub repo_impls: Vec<es_entity::RepoImplFragment>,
    pub helper_fns: Vec<es_entity::HelperFnFact>,
    pub value_defs: Vec<es_entity::ValueDefFact>,
    pub value_impls: Vec<es_entity::ValueImplFact>,
    pub publishers: Vec<callers::PublisherFragment>,
    pub struct_types: Vec<callers::StructTypeFact>,
    pub type_aliases: Vec<(String, String)>,
    pub fn_calls: Vec<callers::FnCallFact>,
    pub service_defs: Vec<services::ServiceDefFact>,
    pub service_impls: Vec<services::ServiceImplFact>,
    pub effect_impls: Vec<effects::EffectImplFact>,
    pub sweep_impls: Vec<effects::SweepImplFact>,
    pub job_args: Vec<effects::JobArgsFact>,
    pub host_regs: Vec<effects::HostRegFact>,
    pub effect_handle_fields: Vec<effects::HandleFieldFact>,
    pub effect_handle_aliases: Vec<effects::HandleTypeAliasFact>,
    pub field_effect_bindings: Vec<effects::FieldEffectBindingFact>,
    pub field_call_bindings: Vec<effects::FieldCallBindingFact>,
    pub str_consts: Vec<(String, String)>,
    pub trigger_impls: Vec<effects::TriggerImplFact>,
    pub trigger_regs: Vec<effects::TriggerRegFact>,
    pub phase_defs: Vec<effects::PhaseDefFact>,
    pub plan_builders: Vec<effects::PlanBuilderFact>,
    pub plan_calls: Vec<effects::PlanCallFact>,
    pub entrypoints: Vec<ingress::EntrypointFact>,
    pub external_io_methods: Vec<ingress::ExternalIoMethodFact>,
    pub ledger_templates: Vec<ledger::LedgerTemplateFact>,
    pub account_structs: Vec<ledger::AccountStructFact>,
    pub velocity_limits: Vec<ledger::VelocityLimitFact>,
    pub ledger_method_postings: Vec<ledger::LedgerMethodPostingFact>,
    pub snapshots: Vec<(String, Vec<FieldModel>)>,
    pub gql_schema: Vec<(GqlSchemaItem, SourceLoc)>,
    pub rejections: Vec<(RejectionModel, SourceLoc)>,
    pub spawner_impls: Vec<effects::SpawnerImplFact>,
    pub file_consts: Vec<(String, String)>,
    pub source_locs: Vec<(String, SourceLoc)>,
    pub warnings: Vec<ParserWarning>,
}

pub trait Hook: Send + Sync {
    fn id(&self) -> &'static str;
    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts);
}

pub fn run_all_hooks(repo: &LoadedRepo) -> Vec<FileFacts> {
    let hooks: Vec<Box<dyn Hook>> = vec![
        Box::new(es_entity::EsEntityHook),
        Box::new(callers::CallersAndPublishersHook),
        Box::new(services::ServiceHook),
        Box::new(effects::EffectHook),
        Box::new(ingress::IngressHook),
        Box::new(ledger::LedgerHook),
    ];

    repo.files
        .par_iter()
        .filter(|file| file.rel_path.ends_with(".rs"))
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
            out.file_consts = flow_ir::extract_file_consts(&pf.ast)
                .into_iter()
                .collect();
            for hook in &hooks {
                hook.extract_file(&pf, &mut out);
            }
            out
        })
        .collect()
}
