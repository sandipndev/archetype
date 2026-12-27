use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    CreationFieldModel, CreusotContract, EntityMethodModel, EntityModel, EntityPersistenceModel,
    EntityQueryModel, EventEnumModel, EventFieldValue, EventVariantModel, FieldChange, FieldModel,
    GuardRule, IdempotencyRule, NestedChildModel, ParamModel, RepoColumnModel, RepoCustomFnModel,
    RepoSqlQuery, SourceLoc, ValueKind, ValueMethodModel, Visibility,
};
use proc_macro2::TokenTree;
use syn::visit::Visit;

use crate::ast_util::{
    ReceiverKind, compact_token_trees, compact_tokens, extract_rejection_leaf_name,
    extract_str_lit, fn_params, fn_return_type, generic_type_args, has_derive, is_cfg_test,
    is_err_return_expr, is_fault_return_type, is_option_type, receiver_kind, span_loc,
    split_top_level_commas, strip_simple_deref, type_last_ident, unwrap_err_call, vis_of,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct EsEntityHook;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperCall {
    SelfMethod(String),
    TypeFn(String, String),
    FreeFn(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfMethodCall {
    pub method: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BranchRuleFact {
    pub owner_type: Option<String>,
    pub fn_name: String,
    pub result_variant: String,
    pub condition: String,
}

#[derive(Debug, Clone, Default)]
pub struct DerivedStateEffects {
    pub per_event: BTreeMap<String, Vec<(FieldChange, SourceLoc)>>,
    pub initial_defaults: Vec<(FieldChange, SourceLoc)>,
}

#[derive(Debug, Clone)]
pub struct ExtractedMethod {
    pub model: EntityMethodModel,
    pub loc: SourceLoc,
    pub called_helpers: Vec<HelperCall>,
    pub called_self_methods: Vec<SelfMethodCall>,
    /// Pairs of `(receiver_expr, method_name)` like `("self.dates", "next_step")`
    pub receiver_method_calls: Vec<(String, String)>,
    pub raw_emitted: Vec<RawEmittedEvent>,
    pub guard_locs: Vec<SourceLoc>,
    pub idem_locs: Vec<(SourceLoc, String)>,
    pub mut_locs: Vec<SourceLoc>,
    pub is_assoc: bool,
}

#[derive(Debug, Clone)]
pub struct RawEmittedEvent {
    pub enum_hint: Option<String>,
    pub variant: String,
    pub fields: Vec<EventFieldValue>,
    pub condition: Option<String>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct EntityImplFragment {
    pub struct_name: String,
    pub commands: Vec<(String, ExtractedMethod)>,
    pub factories: Vec<(String, ExtractedMethod)>,
    pub guards: Vec<(String, ExtractedMethod)>,
    pub assoc_fns: Vec<(String, ExtractedMethod)>,
    pub queries: Vec<(String, EntityQueryModel, SourceLoc)>,
}

#[derive(Debug, Clone)]
pub struct CreationFragment {
    pub target_entity: String,
    pub builder_struct: String,
    pub event_enum: Option<String>,
    pub initial_events: Vec<RawEmittedEvent>,
    pub guards: Vec<(GuardRule, SourceLoc)>,
    pub called_helpers: Vec<HelperCall>,
    pub receiver_method_calls: Vec<(String, String)>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct RepoFragment {
    pub entity: String,
    pub id_type: Option<String>,
    pub persistence: EntityPersistenceModel,
    pub loc: SourceLoc,
    pub col_locs: BTreeMap<String, SourceLoc>,
}

#[derive(Debug, Clone)]
pub struct RepoImplFragment {
    pub repo_name: String,
    pub fns: Vec<(String, RepoCustomFnModel, SourceLoc)>,
}

#[derive(Debug, Clone)]
pub struct HelperFnFact {
    pub owner_type: Option<String>,
    pub name: String,
    pub guards: Vec<(GuardRule, SourceLoc)>,
    pub called_helpers: Vec<HelperCall>,
}

#[derive(Debug, Clone)]
pub struct ValueDefFact {
    pub rel_path: String,
    pub name: String,
    pub vis: Visibility,
    pub kind: ValueKind,
    pub fields: Vec<(FieldModel, SourceLoc)>,
    pub variants: Vec<(EventVariantModel, SourceLoc)>,
    pub serde_attr: Option<String>,
    pub unit_def: Option<String>,
    pub consts: Vec<(String, String)>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct ExtractedValueMethod {
    pub model: ValueMethodModel,
    pub loc: SourceLoc,
    pub guard_locs: Vec<SourceLoc>,
    pub idem_locs: Vec<(SourceLoc, String)>,
    pub mut_locs: Vec<SourceLoc>,
    pub called_helpers: Vec<HelperCall>,
}

#[derive(Debug, Clone)]
pub struct ValueImplFact {
    pub rel_path: String,
    pub type_name: String,
    pub impl_loc: SourceLoc,
    pub constructors: Vec<(String, ExtractedValueMethod)>,
    pub commands: Vec<(String, ExtractedValueMethod)>,
    pub assertions: Vec<(String, ExtractedValueMethod)>,
    pub functions: Vec<(String, ExtractedValueMethod)>,
}

impl Hook for EsEntityHook {
    fn id(&self) -> &'static str {
        "es-entity"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let mut local_event_enums: BTreeMap<String, String> = BTreeMap::new();
        let mut excluded_value_types: BTreeSet<String> = BTreeSet::new();
        let mut file_glob_events: Vec<String> = Vec::new();
        let file_consts = crate::flow_ir::extract_file_consts(&file.ast);
        let file_unit_def = extract_file_unit_def(&file.ast);

        for item in &file.ast.items {
            if let syn::Item::Use(u) = item
                && !is_cfg_test(&u.attrs)
            {
                collect_glob_event_enums(&u.tree, &mut file_glob_events);
            }
        }

        for item in &file.ast.items {
            match item {
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    if has_derive(&s.attrs, "EsEntity") {
                        let entity = extract_entity_struct(file, s, out);
                        if let Some(ev) = &entity.event_enum {
                            local_event_enums.insert(entity.name.clone(), ev.clone());
                        }
                        out.source_locs.push((
                            format!("entity:{}::{}", file.crate_name, entity.name),
                            span_loc(&file.rel_path, s),
                        ));
                        out.entities.push(entity);
                    }
                    if has_derive(&s.attrs, "EsRepo")
                        && let Some(repo) = extract_repo_struct(file, s)
                    {
                        out.repos.push(repo);
                    }
                    let sname = s.ident.to_string();
                    if sname.starts_with("New")
                        || has_derive(&s.attrs, "Builder")
                        || s.attrs.iter().any(|a| a.path().is_ident("builder"))
                    {
                        let fields = extract_creation_fields(s);
                        if !fields.is_empty() {
                            out.creation_structs.insert(sname.clone(), fields);
                        }
                    }
                    if has_derive(&s.attrs, "EsSnapshot") {
                        let snap_fields = extract_snapshot_fields(s);
                        if !snap_fields.is_empty() {
                            out.snapshots.push((sname.clone(), snap_fields));
                        }
                    }
                    let is_error_or_service = has_derive(&s.attrs, "Rejection")
                        || has_derive(&s.attrs, "Error")
                        || has_derive(&s.attrs, "Fault")
                        || has_service_like_fields(s);
                    if has_derive(&s.attrs, "Rejection")
                        || has_derive(&s.attrs, "Fault")
                        || s.attrs.iter().any(|a| a.path().is_ident("classify"))
                    {
                        out.rejections.push((
                            extract_rejection_struct(s),
                            span_loc(&file.rel_path, s),
                        ));
                    }
                    if is_error_or_service {
                        excluded_value_types.insert(sname.clone());
                    }
                    if !has_derive(&s.attrs, "EsEntity")
                        && !has_derive(&s.attrs, "EsRepo")
                        && !has_derive(&s.attrs, "EsSnapshot")
                        && !is_error_or_service
                        && is_value_object_candidate(&file.rel_path, &sname)
                    {
                        out.value_defs.push(extract_value_struct(
                            file,
                            s,
                            &file_consts,
                            file_unit_def.as_deref(),
                        ));
                    }
                }
                syn::Item::Enum(e) if !is_cfg_test(&e.attrs) => {
                    if has_derive(&e.attrs, "EsEvent") {
                        let (ev, var_locs) = extract_event_enum(file, e);
                        out.source_locs.push((
                            format!("event_enum:{}::{}", file.crate_name, ev.name),
                            span_loc(&file.rel_path, e),
                        ));
                        out.events.push((ev, var_locs));
                    } else {
                        let ename = e.ident.to_string();
                        let is_error_enum = has_derive(&e.attrs, "Rejection")
                            || has_derive(&e.attrs, "Error")
                            || has_derive(&e.attrs, "Fault");
                        if has_derive(&e.attrs, "Rejection") || has_derive(&e.attrs, "Fault") {
                            out.rejections.push((
                                extract_rejection_enum(e),
                                span_loc(&file.rel_path, e),
                            ));
                        }
                        if is_error_enum {
                            excluded_value_types.insert(ename.clone());
                        }
                        if !is_error_enum && is_value_object_candidate(&file.rel_path, &ename) {
                            out.value_defs.push(extract_value_enum(file, e));
                        }
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    let fname = f.sig.ident.to_string();
                    let ret = fn_return_type(&f.sig);
                    if ret.starts_with("Result<") || ret.contains("::Result<") {
                        let params = fn_params(&f.sig);
                        let mut inspector = BodyInspector::new(
                            &file.rel_path,
                            None,
                            &file_glob_events,
                            &params,
                            is_fault_return_type(&ret),
                        );
                        inspector.visit_block(&f.block);
                        if !inspector.guards.is_empty() || !inspector.called_helpers.is_empty() {
                            let guards = inspector
                                .guards
                                .into_iter()
                                .zip(inspector.guard_locs)
                                .collect();
                            out.helper_fns.push(HelperFnFact {
                                owner_type: None,
                                name: fname.clone(),
                                guards,
                                called_helpers: inspector.called_helpers,
                            });
                        }
                    }
                    if ret.starts_with("Option<") || ret.starts_with("Result<") {
                        extract_branch_rules(None, &fname, &f.block, &mut out.branch_rules);
                    }
                }
                _ => {}
            }
        }

        for item in &file.ast.items {
            let syn::Item::Impl(imp) = item else {
                continue;
            };
            if is_cfg_test(&imp.attrs) {
                continue;
            }
            let Some(self_name) = type_last_ident(&imp.self_ty) else {
                continue;
            };

            if let Some((_, trait_path, _)) = &imp.trait_ {
                let trait_name = trait_path
                    .segments
                    .last()
                    .map(|s| s.ident.to_string())
                    .unwrap_or_default();
                if trait_name == "TryFromEvents" {
                    let hydration = extract_hydration(&file.rel_path, imp);
                    out.entity_hydrations.push((self_name, hydration));
                } else if trait_name == "IntoEvents" {
                    let event_enum = trait_path.segments.last().and_then(|s| match &s.arguments {
                        syn::PathArguments::AngleBracketed(ab) => ab.args.first().and_then(|a| {
                            if let syn::GenericArgument::Type(t) = a {
                                type_last_ident(t)
                            } else {
                                None
                            }
                        }),
                        _ => None,
                    });
                    let mut initial_events = Vec::new();
                    let mut guards = Vec::new();
                    let mut called_helpers = Vec::new();
                    let mut receiver_method_calls = Vec::new();
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(func) = it
                            && !is_cfg_test(&func.attrs)
                        {
                            let params = fn_params(&func.sig);
                            let ret = fn_return_type(&func.sig);
                            let mut inspector = BodyInspector::new(
                                &file.rel_path,
                                event_enum.as_deref(),
                                &file_glob_events,
                                &params,
                                is_fault_return_type(&ret),
                            );
                            inspector.visit_block(&func.block);
                            initial_events.extend(inspector.emitted_events);
                            guards.extend(
                                inspector
                                    .guards
                                    .into_iter()
                                    .zip(inspector.guard_locs),
                            );
                            called_helpers.extend(inspector.called_helpers);
                            receiver_method_calls.extend(inspector.receiver_method_calls);
                        }
                    }
                    let target_entity = self_name
                        .strip_prefix("New")
                        .unwrap_or(&self_name)
                        .to_string();
                    out.entity_creations.push(CreationFragment {
                        target_entity,
                        builder_struct: self_name,
                        event_enum,
                        initial_events,
                        guards,
                        called_helpers,
                        receiver_method_calls,
                        loc: span_loc(&file.rel_path, imp),
                    });
                } else if trait_name == "Ord" {
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(func) = it
                            && func.sig.ident == "cmp"
                            && !is_cfg_test(&func.attrs)
                        {
                            let rule = extract_query_rule(&func.block);
                            out.entity_orderings.push((
                                self_name.clone(),
                                rule,
                                span_loc(&file.rel_path, func),
                            ));
                        }
                    }
                } else if (trait_name == "TryFrom" || trait_name == "FromStr")
                    && !local_event_enums.contains_key(&self_name)
                    && !excluded_value_types.contains(&self_name)
                    && !out.entities.iter().any(|e| e.name == self_name)
                    && is_value_object_candidate(&file.rel_path, &self_name)
                {
                    if let Some(vfrag) = extract_value_trait_ctor(
                        file,
                        &self_name,
                        &trait_name,
                        trait_path,
                        &file_glob_events,
                        imp,
                    ) {
                        out.value_impls.push(vfrag);
                    }
                }
                continue;
            }

            if self_name.starts_with("New")
                && let Some((ctor_fields, ctor_loc)) =
                    extract_builder_ctor_fields(&file.rel_path, imp)
            {
                out.creation_constructors
                    .insert(self_name.clone(), (ctor_fields, ctor_loc));
            }

            for it in &imp.items {
                if let syn::ImplItem::Fn(func) = it
                    && !is_cfg_test(&func.attrs)
                {
                    let ret = fn_return_type(&func.sig);
                    if ret.starts_with("Option<") || ret.starts_with("Result<") {
                        extract_branch_rules(
                            Some(&self_name),
                            &func.sig.ident.to_string(),
                            &func.block,
                            &mut out.branch_rules,
                        );
                    }
                }
            }

            let ev_hint = local_event_enums.get(&self_name).map(|s| s.as_str());
            let (frag, derived) =
                extract_inherent_impl(file, &self_name, ev_hint, &file_glob_events, imp);
            if !derived.per_event.is_empty() || !derived.initial_defaults.is_empty() {
                out.entity_derived_effects
                    .push((self_name.clone(), derived));
            }
            for (mname, em) in frag
                .guards
                .iter()
                .chain(frag.assoc_fns.iter())
                .chain(frag.commands.iter())
                .chain(frag.factories.iter())
            {
                if !em.model.guards.is_empty() || !em.called_helpers.is_empty() {
                    let guards = em
                        .model
                        .guards
                        .iter()
                        .cloned()
                        .zip(em.guard_locs.iter().cloned())
                        .collect();
                    out.helper_fns.push(HelperFnFact {
                        owner_type: Some(self_name.clone()),
                        name: mname.clone(),
                        guards,
                        called_helpers: em.called_helpers.clone(),
                    });
                }
            }
            if !frag.commands.is_empty()
                || !frag.factories.is_empty()
                || !frag.guards.is_empty()
                || !frag.assoc_fns.is_empty()
                || !frag.queries.is_empty()
            {
                out.entity_impls.push(frag);
            }

            // Extract custom methods & SQL queries on EsRepo impls
            if (self_name.ends_with("Repo")
                || self_name.ends_with("Repository")
                || out.repos.iter().any(|r| r.persistence.repo_name == self_name))
                && let Some(rfrag) = extract_repo_impl(file, &self_name, imp)
            {
                out.repo_impls.push(rfrag);
            }

            // Extract Value Object methods (`create` / `cmd` / `assert` / `fn`) for non-entity types
            if !local_event_enums.contains_key(&self_name)
                && !excluded_value_types.contains(&self_name)
                && !out.entities.iter().any(|e| e.name == self_name)
                && is_value_object_candidate(&file.rel_path, &self_name)
                && let Some(vfrag) = extract_value_impl(file, &self_name, &file_glob_events, imp)
            {
                out.value_impls.push(vfrag);
            }
        }
    }
}

fn collect_glob_event_enums(tree: &syn::UseTree, out: &mut Vec<String>) {
    match tree {
        syn::UseTree::Path(p) => {
            if matches!(*p.tree, syn::UseTree::Glob(_)) {
                let name = p.ident.to_string();
                if name.ends_with("Event") && !out.contains(&name) {
                    out.push(name);
                }
            }
            collect_glob_event_enums(&p.tree, out);
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_glob_event_enums(item, out);
            }
        }
        _ => {}
    }
}

fn extract_entity_struct(
    file: &ParsedFile<'_>,
    s: &syn::ItemStruct,
    out: &mut FileFacts,
) -> EntityModel {
    let ename = s.ident.to_string();
    let mut fields = Vec::new();
    let mut nested = Vec::new();
    let mut event_enum = None;
    let mut snapshot_type = None;
    let mut id_type = None;

    if let syn::Fields::Named(named) = &s.fields {
        for f in &named.named {
            let fname = f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default();
            let fty_ident = type_last_ident(&f.ty).unwrap_or_default();
            let is_nested_attr = f.attrs.iter().any(|a| {
                a.path().is_ident("es_entity") && compact_tokens(&a.meta).contains("nested")
            });
            let is_default = f.attrs.iter().any(|a| {
                a.path().is_ident("es_entity") && compact_tokens(&a.meta).contains("default")
            });

            if fty_ident == "EntityEvents" {
                let args = generic_type_args(&f.ty);
                if let Some(ev) = args.first() {
                    event_enum = type_last_ident(ev);
                }
                if let Some(snap) = args.get(1) {
                    snapshot_type = type_last_ident(snap);
                }
                continue;
            }
            if is_nested_attr || fty_ident == "Nested" {
                let args = generic_type_args(&f.ty);
                let child_type = args
                    .first()
                    .and_then(|t| type_last_ident(t))
                    .unwrap_or_else(|| compact_tokens(&f.ty));
                let soft_delete = args
                    .get(1)
                    .and_then(|t| type_last_ident(t))
                    .is_some_and(|n| n == "SoftDelete");
                out.source_locs.push((
                    format!("nested:{}::{ename}::{fname}", file.crate_name),
                    span_loc(&file.rel_path, f),
                ));
                nested.push(NestedChildModel {
                    field: fname,
                    child_type,
                    soft_delete,
                });
                continue;
            }
            let ty_str = compact_tokens(&f.ty);
            if fname == "id" {
                id_type = Some(ty_str.clone());
            }
            out.source_locs.push((
                format!("field:{}::{ename}::{fname}", file.crate_name),
                span_loc(&file.rel_path, f),
            ));
            fields.push(FieldModel {
                name: fname,
                is_optional: is_option_type(&ty_str),
                ty: ty_str,
                vis: vis_of(&f.vis),
                is_default,
            });
        }
    }

    EntityModel {
        name: ename,
        vis: vis_of(&s.vis),
        id_type,
        event_enum,
        snapshot_type,
        snapshot_fields: Vec::new(),
        fields,
        nested,
        events: Vec::new(),
        created_by: None,
        commands: BTreeMap::new(),
        factories: BTreeMap::new(),
        guards: BTreeMap::new(),
        event_order: Vec::new(),
        event_order_incomplete: false,
        hydration: BTreeMap::new(),
        queries: BTreeMap::new(),
        ordering: None,
        used_by: Vec::new(),
        public_events: Vec::new(),
        persistence: None,
        contracts: Vec::new(),
    }
}

fn extract_event_enum(
    file: &ParsedFile<'_>,
    e: &syn::ItemEnum,
) -> (EventEnumModel, BTreeMap<String, SourceLoc>) {
    let mut id_type = None;
    for attr in &e.attrs {
        if attr.path().is_ident("es_event") {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("id")
                    && let Ok(val) = meta.value()
                    && let Ok(lit) = val.parse::<syn::LitStr>()
                {
                    id_type = Some(lit.value());
                }
                Ok(())
            });
        }
    }

    let mut variants = Vec::new();
    let mut var_locs = BTreeMap::new();
    for v in &e.variants {
        let mut field_serde = BTreeMap::new();
        let fields = match &v.fields {
            syn::Fields::Named(named) => named
                .named
                .iter()
                .map(|f| {
                    let fname = f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default();
                    if let Some(sa) = extract_serde_attr(&f.attrs) {
                        field_serde.insert(fname.clone(), sa);
                    }
                    ParamModel {
                        name: fname,
                        ty: compact_tokens(&f.ty),
                    }
                })
                .collect(),
            syn::Fields::Unnamed(unnamed) => unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(i, f)| ParamModel {
                    name: format!("_{i}"),
                    ty: compact_tokens(&f.ty),
                })
                .collect(),
            syn::Fields::Unit => Vec::new(),
        };
        let vname = v.ident.to_string();
        var_locs.insert(vname.clone(), span_loc(&file.rel_path, v));
        variants.push(EventVariantModel {
            name: vname,
            fields,
            field_serde,
        });
    }

    (
        EventEnumModel {
            name: e.ident.to_string(),
            vis: vis_of(&e.vis),
            id_type,
            variants,
        },
        var_locs,
    )
}

fn extract_repo_struct(file: &ParsedFile<'_>, s: &syn::ItemStruct) -> Option<RepoFragment> {
    let mut entity = None;
    let mut id_type = None;
    let mut tbl_prefix = None;
    let mut tbl = None;
    let mut events_tbl = None;
    let mut in_op_only = false;
    let mut forgettable = false;
    let mut soft_delete = false;
    let mut snapshot = false;
    let mut post_persist_hook = None;
    let mut columns = Vec::new();
    let mut col_locs = BTreeMap::new();

    for attr in &s.attrs {
        if !attr.path().is_ident("es_repo") {
            continue;
        }
        let syn::Meta::List(ml) = &attr.meta else {
            continue;
        };
        for item in split_top_level_commas(ml.tokens.clone()) {
            let Some(TokenTree::Ident(key_ident)) = item.first() else {
                continue;
            };
            let key = key_ident.to_string();
            match key.as_str() {
                "entity" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        entity = Some(val);
                    }
                }
                "id" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        id_type = Some(val);
                    } else if let Some(TokenTree::Group(g)) = item.get(1) {
                        for sub in split_top_level_commas(g.stream()) {
                            if let Some(TokenTree::Ident(si)) = sub.first()
                                && si == "ty"
                                && let Some(val) = extract_eq_value(&sub[1..])
                            {
                                id_type = Some(val);
                            }
                        }
                    }
                }
                "tbl_prefix" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        tbl_prefix = Some(val);
                    }
                }
                "tbl" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        tbl = Some(val);
                    }
                }
                "events_tbl" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        events_tbl = Some(val);
                    }
                }
                "delete" => {
                    if extract_eq_value(&item[1..]).as_deref() == Some("soft") {
                        soft_delete = true;
                    }
                }
                "snapshot" => {
                    snapshot = extract_eq_value(&item[1..]).is_none_or(|v| v != "false");
                }
                "post_persist_hook" => {
                    if let Some(val) = extract_eq_value(&item[1..]) {
                        post_persist_hook = Some(val);
                    }
                }
                "in_op_only" => {
                    in_op_only = extract_eq_value(&item[1..]).is_none_or(|v| v != "false");
                }
                "forgettable" => {
                    forgettable = extract_eq_value(&item[1..]).is_none_or(|v| v != "false");
                }
                "columns" => {
                    if let Some(TokenTree::Group(g)) = item.get(1) {
                        parse_repo_columns(&file.rel_path, g.stream(), &mut columns, &mut col_locs);
                    }
                }
                _ => {}
            }
        }
    }

    let inferred_entity = entity.unwrap_or_else(|| {
        let raw = s.ident.to_string();
        raw.strip_suffix("Repo")
            .or_else(|| raw.strip_suffix("Repository"))
            .unwrap_or(&raw)
            .to_string()
    });

    Some(RepoFragment {
        entity: inferred_entity,
        id_type,
        persistence: EntityPersistenceModel {
            repo_name: s.ident.to_string(),
            tbl_prefix,
            tbl,
            events_tbl,
            in_op_only,
            forgettable,
            soft_delete,
            snapshot,
            post_persist_hook,
            columns,
            custom_fns: BTreeMap::new(),
        },
        loc: span_loc(&file.rel_path, s),
        col_locs,
    })
}

fn parse_repo_columns(
    rel_path: &str,
    ts: proc_macro2::TokenStream,
    out: &mut Vec<RepoColumnModel>,
    col_locs: &mut BTreeMap<String, SourceLoc>,
) {
    for col_tokens in split_top_level_commas(ts) {
        let Some(TokenTree::Ident(col_ident)) = col_tokens.first() else {
            continue;
        };
        let cname = col_ident.to_string();
        let sp = col_ident.span();
        col_locs.insert(
            cname.clone(),
            SourceLoc {
                file: rel_path.to_string(),
                start_line: sp.start().line,
                end_line: sp.end().line,
            },
        );
        let mut col = RepoColumnModel {
            name: cname,
            ty: None,
            scope: None,
            find_by: false,
            list_by: false,
            list_for: false,
            immutable: false,
            nullable: false,
            parent: false,
            virtual_expr: None,
        };

        if let Some(TokenTree::Group(g)) = col_tokens.get(1) {
            for opt in split_top_level_commas(g.stream()) {
                let Some(TokenTree::Ident(opt_ident)) = opt.first() else {
                    continue;
                };
                match opt_ident.to_string().as_str() {
                    "ty" => {
                        if let Some(val) = extract_eq_value(&opt[1..]) {
                            col.ty = Some(val);
                        }
                    }
                    "find_by" => col.find_by = true,
                    "list_by" => col.list_by = true,
                    "list_for" => col.list_for = true,
                    "nullable" => col.nullable = true,
                    "parent" => col.parent = true,
                    "virtual" => {
                        if let Some(val) = extract_eq_value(&opt[1..]) {
                            col.virtual_expr = Some(val);
                        }
                    }
                    "scope" => {
                        let mut variant = String::from("scoped");
                        if let Some(TokenTree::Group(sg)) = opt.get(1) {
                            for sm in split_top_level_commas(sg.stream()) {
                                if let Some(TokenTree::Ident(si)) = sm.first()
                                    && si == "variant"
                                    && let Some(val) = extract_eq_value(&sm[1..])
                                {
                                    variant = val;
                                }
                            }
                        }
                        col.scope = Some(variant);
                    }
                    "update" => {
                        if let Some(TokenTree::Group(ug)) = opt.get(1) {
                            for um in split_top_level_commas(ug.stream()) {
                                if let Some(TokenTree::Ident(ui)) = um.first()
                                    && ui == "persist"
                                    && extract_eq_value(&um[1..]).as_deref() == Some("false")
                                {
                                    col.immutable = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        if let Some(existing) = out.iter_mut().find(|c| c.name == col.name) {
            if col.ty.is_some() {
                existing.ty = col.ty;
            }
            if col.scope.is_some() {
                existing.scope = col.scope;
            }
            existing.find_by |= col.find_by;
            existing.list_by |= col.list_by;
            existing.list_for |= col.list_for;
            existing.immutable |= col.immutable;
            existing.nullable |= col.nullable;
            existing.parent |= col.parent;
            if col.virtual_expr.is_some() {
                existing.virtual_expr = col.virtual_expr;
            }
        } else {
            out.push(col);
        }
    }
}

fn extract_eq_value(rest: &[TokenTree]) -> Option<String> {
    if let Some(TokenTree::Punct(p)) = rest.first()
        && p.as_char() == '='
        && rest.len() >= 2
    {
        let raw = compact_token_trees(&rest[1..]);
        if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
            return Some(raw[1..raw.len() - 1].to_string());
        }
        return Some(raw);
    }
    None
}

fn extract_creation_fields(s: &syn::ItemStruct) -> Vec<CreationFieldModel> {
    let mut out = Vec::new();
    if let syn::Fields::Named(named) = &s.fields {
        for f in &named.named {
            let Some(id) = &f.ident else {
                continue;
            };
            let is_skipped = f.attrs.iter().any(|a| {
                a.path().is_ident("builder") && compact_tokens(&a.meta).contains("skip")
            });
            if is_skipped {
                continue;
            }
            let ty = compact_tokens(&f.ty);
            let is_start_fn = f.attrs.iter().any(|a| {
                a.path().is_ident("builder") && compact_tokens(&a.meta).contains("start_fn")
            });
            let has_default = f.attrs.iter().any(|a| {
                a.path().is_ident("builder") && compact_tokens(&a.meta).contains("default")
            });
            out.push(CreationFieldModel {
                name: id.to_string(),
                is_optional: is_option_type(&ty),
                ty,
                is_start_fn,
                has_default,
            });
        }
    }
    out
}

fn extract_builder_ctor_fields(
    rel_path: &str,
    imp: &syn::ItemImpl,
) -> Option<(Vec<CreationFieldModel>, SourceLoc)> {
    let mut fallback: Option<(Vec<CreationFieldModel>, SourceLoc)> = None;
    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) || receiver_kind(&func.sig).is_some() {
            continue;
        }
        let has_builder_attr = func.attrs.iter().any(|a| a.path().is_ident("builder"));
        let fname = func.sig.ident.to_string();
        let ret = fn_return_type(&func.sig);
        let returns_self = ret == "Self" || ret.contains("Self");
        let is_ctor_name =
            fname == "new" || fname.starts_with("try_new") || fname.starts_with("new_");

        if !has_builder_attr && !(returns_self && is_ctor_name) {
            continue;
        }

        let fields: Vec<CreationFieldModel> = func
            .sig
            .inputs
            .iter()
            .filter_map(|arg| {
                let syn::FnArg::Typed(pt) = arg else {
                    return None;
                };
                let name = compact_tokens(&pt.pat)
                    .trim_start_matches("mut ")
                    .to_string();
                let ty = compact_tokens(&pt.ty);
                let is_start_fn = pt.attrs.iter().any(|a| {
                    a.path().is_ident("builder") && compact_tokens(&a.meta).contains("start_fn")
                });
                let has_default = pt.attrs.iter().any(|a| {
                    a.path().is_ident("builder") && compact_tokens(&a.meta).contains("default")
                });
                Some(CreationFieldModel {
                    name,
                    is_optional: is_option_type(&ty),
                    ty,
                    is_start_fn,
                    has_default,
                })
            })
            .collect();

        if fields.is_empty() {
            continue;
        }
        let loc = span_loc(rel_path, func);
        if has_builder_attr {
            return Some((fields, loc));
        }
        if fallback.is_none() {
            fallback = Some((fields, loc));
        }
    }
    fallback
}

fn extract_branch_rules(
    owner_type: Option<&str>,
    fn_name: &str,
    block: &syn::Block,
    out: &mut Vec<BranchRuleFact>,
) {
    struct MatchRuleVisitor<'a> {
        owner_type: Option<&'a str>,
        fn_name: &'a str,
        out: &'a mut Vec<BranchRuleFact>,
    }
    impl<'ast> Visit<'ast> for MatchRuleVisitor<'_> {
        fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
            let scrutinees: Vec<String> = match &*node.expr {
                syn::Expr::Tuple(t) => t.elems.iter().map(compact_tokens).collect(),
                other => vec![compact_tokens(other)],
            };
            for arm in &node.arms {
                let Some(result_variant) = extract_returned_variant(&arm.body) else {
                    continue;
                };
                let cond = build_arm_precondition(&scrutinees, &arm.pat, arm.guard.as_ref());
                if !cond.is_empty() {
                    self.out.push(BranchRuleFact {
                        owner_type: self.owner_type.map(str::to_string),
                        fn_name: self.fn_name.to_string(),
                        result_variant,
                        condition: cond,
                    });
                }
            }
            syn::visit::visit_expr_match(self, node);
        }
    }
    MatchRuleVisitor {
        owner_type,
        fn_name,
        out,
    }
    .visit_block(block);
}

fn extract_returned_variant(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Block(b) => {
            let last = b.block.stmts.last()?;
            match last {
                syn::Stmt::Expr(e, _) => extract_returned_variant(e),
                _ => None,
            }
        }
        syn::Expr::Return(r) => r.expr.as_deref().and_then(extract_returned_variant),
        syn::Expr::Paren(p) => extract_returned_variant(&p.expr),
        syn::Expr::Group(g) => extract_returned_variant(&g.expr),
        syn::Expr::Path(p) => {
            if p.path.is_ident("None") {
                return Some("None".to_string());
            }
            let n = p.path.segments.len();
            if n >= 2 {
                let en = p.path.segments[n - 2].ident.to_string();
                let vr = p.path.segments[n - 1].ident.to_string();
                if en.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    && vr.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                {
                    return Some(format!("{en}::{vr}"));
                }
            }
            None
        }
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func {
                let func = compact_tokens(&p.path);
                if matches!(func.as_str(), "Some" | "Ok") {
                    return c.args.first().and_then(extract_returned_variant);
                }
                let n = p.path.segments.len();
                if n >= 2 {
                    let en = p.path.segments[n - 2].ident.to_string();
                    let vr = p.path.segments[n - 1].ident.to_string();
                    if en.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && vr.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    {
                        return Some(format!("{en}::{vr}"));
                    }
                }
            }
            None
        }
        syn::Expr::Struct(s) => {
            let n = s.path.segments.len();
            if n >= 2 {
                let en = s.path.segments[n - 2].ident.to_string();
                let vr = s.path.segments[n - 1].ident.to_string();
                if en.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    && vr.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                {
                    return Some(format!("{en}::{vr}"));
                }
            }
            None
        }
        _ => None,
    }
}

fn build_arm_precondition(
    scrutinees: &[String],
    pat: &syn::Pat,
    guard: Option<&(syn::Token![if], Box<syn::Expr>)>,
) -> String {
    let mut parts = Vec::new();
    match pat {
        syn::Pat::Tuple(pt) if pt.elems.len() == scrutinees.len() => {
            for (scrut, sub_pat) in scrutinees.iter().zip(pt.elems.iter()) {
                if let Some(cond) = single_pat_cond(scrut, sub_pat) {
                    parts.push(cond);
                }
            }
        }
        other if scrutinees.len() == 1 => {
            if let Some(cond) = single_pat_cond(&scrutinees[0], other) {
                parts.push(cond);
            }
        }
        _ => {}
    }
    if let Some((_, g)) = guard {
        parts.push(compact_tokens(g));
    }
    parts.join(" && ")
}

fn single_pat_cond(scrut: &str, pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Wild(_) => None,
        syn::Pat::Path(p) => Some(format!("{scrut} == {}", compact_tokens(p))),
        syn::Pat::Lit(l) => Some(format!("{scrut} == {}", compact_tokens(l))),
        syn::Pat::Or(or) => {
            let alts: Vec<String> = or.cases.iter().map(compact_tokens).collect();
            Some(format!("{scrut} matches {}", alts.join(" | ")))
        }
        other => {
            let ptxt = compact_tokens(other);
            if ptxt == "_" {
                None
            } else {
                Some(format!("{scrut} matches {ptxt}"))
            }
        }
    }
}

fn extract_inherent_impl(
    file: &ParsedFile<'_>,
    struct_name: &str,
    event_enum: Option<&str>,
    file_glob_events: &[String],
    imp: &syn::ItemImpl,
) -> (EntityImplFragment, DerivedStateEffects) {
    let mut frag = EntityImplFragment {
        struct_name: struct_name.to_string(),
        commands: Vec::new(),
        factories: Vec::new(),
        guards: Vec::new(),
        assoc_fns: Vec::new(),
        queries: Vec::new(),
    };
    let mut derived = DerivedStateEffects::default();

    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) {
            continue;
        }
        let fn_name = func.sig.ident.to_string();
        let ret = fn_return_type(&func.sig);
        let loc = span_loc(&file.rel_path, func);
        let contracts = extract_creusot_attrs(&fn_name, &func.attrs);
        let params = fn_params(&func.sig);

        let Some(recv) = receiver_kind(&func.sig) else {
            let mut inspector = BodyInspector::new(
                &file.rel_path,
                event_enum,
                file_glob_events,
                &params,
                is_fault_return_type(&ret),
            );
            inspector.visit_block(&func.block);
            let flow = crate::flow_ir::lower_block(
                &func.block,
                is_fault_return_type(&ret),
                &crate::flow_ir::extract_file_consts(&file.ast),
            );
            let model = EntityMethodModel {
                name: fn_name.clone(),
                vis: vis_of(&func.vis),
                params,
                return_type: ret,
                idempotent_if: inspector.idempotent_if,
                guards: inspector.guards,
                emitted_events: Vec::new(),
                mutated_fields: inspector.mutated_fields,
                contracts,
                flow,
            };
            frag.assoc_fns.push((
                fn_name,
                ExtractedMethod {
                    model,
                    loc,
                    called_helpers: inspector.called_helpers,
                    called_self_methods: inspector.called_self_methods,
                    receiver_method_calls: inspector.receiver_method_calls,
                    raw_emitted: inspector.emitted_events,
                    guard_locs: inspector.guard_locs,
                    idem_locs: inspector.idem_locs,
                    mut_locs: inspector.mut_locs,
                    is_assoc: true,
                },
            ));
            continue;
        };

        if matches!(recv, ReceiverKind::Ref)
            && !ret.starts_with("Result<")
            && !ret.contains("::Result<")
        {
            if params.is_empty() {
                extract_derived_event_effects(&file.rel_path, &fn_name, &func.block, &mut derived);
            }

            if is_plain_getter(func) {
                continue;
            }
            let rule = extract_query_rule(&func.block);
            frag.queries.push((
                fn_name.clone(),
                EntityQueryModel {
                    name: fn_name,
                    vis: vis_of(&func.vis),
                    params,
                    return_type: ret,
                    rule,
                },
                loc,
            ));
            continue;
        }

        let mut inspector = BodyInspector::new(
            &file.rel_path,
            event_enum,
            file_glob_events,
            &params,
            is_fault_return_type(&ret),
        );
        inspector.visit_block(&func.block);

        let flow = crate::flow_ir::lower_block(
            &func.block,
            is_fault_return_type(&ret),
            &crate::flow_ir::extract_file_consts(&file.ast),
        );
        let model = EntityMethodModel {
            name: fn_name.clone(),
            vis: vis_of(&func.vis),
            params,
            return_type: ret.clone(),
            idempotent_if: inspector.idempotent_if,
            guards: inspector.guards,
            emitted_events: Vec::new(),
            mutated_fields: inspector.mutated_fields,
            contracts,
            flow,
        };
        let extracted = ExtractedMethod {
            model,
            loc,
            called_helpers: inspector.called_helpers,
            called_self_methods: inspector.called_self_methods,
            receiver_method_calls: inspector.receiver_method_calls,
            raw_emitted: inspector.emitted_events,
            guard_locs: inspector.guard_locs,
            idem_locs: inspector.idem_locs,
            mut_locs: inspector.mut_locs,
            is_assoc: false,
        };

        match recv {
            ReceiverKind::RefMut => {
                frag.commands.push((fn_name, extracted));
            }
            ReceiverKind::Ref => {
                if fn_name.starts_with("assert_")
                    || fn_name.starts_with("ensure_")
                    || fn_name.starts_with("check_")
                    || fn_name.starts_with("validate_")
                {
                    frag.guards.push((fn_name, extracted));
                } else if ret.starts_with("Result<New")
                    || (ret.starts_with("Result<") && fn_name.starts_with("new_"))
                {
                    frag.factories.push((fn_name, extracted));
                } else {
                    frag.guards.push((fn_name, extracted));
                }
            }
            ReceiverKind::Value => {
                frag.assoc_fns.push((fn_name, extracted));
            }
        }
    }

    (frag, derived)
}

fn extract_derived_event_effects(
    rel_path: &str,
    query_name: &str,
    block: &syn::Block,
    out: &mut DerivedStateEffects,
) {
    let txt = compact_tokens(block);
    if !txt.contains("self.events") || !txt.contains("find_map") {
        return;
    }

    struct DerivedVisitor<'a> {
        rel_path: &'a str,
        query_name: &'a str,
        out: &'a mut DerivedStateEffects,
    }
    impl<'ast> Visit<'ast> for DerivedVisitor<'_> {
        fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
            let m = mc.method.to_string();
            if m == "unwrap_or"
                && let Some(arg) = mc.args.first()
                && compact_tokens(&mc.receiver).contains("find_map")
            {
                let val = strip_simple_deref(&compact_tokens(arg));
                let ch = FieldChange {
                    field: self.query_name.to_string(),
                    op: "=".to_string(),
                    value: val,
                };
                if !self.out.initial_defaults.iter().any(|(c, _)| c == &ch) {
                    self.out
                        .initial_defaults
                        .push((ch, span_loc(self.rel_path, mc)));
                }
            }
            if m == "find_map"
                && compact_tokens(&mc.receiver).contains("self.events")
                && let Some(syn::Expr::Closure(cl)) = mc.args.first()
            {
                collect_find_map_arms(
                    self.rel_path,
                    self.query_name,
                    &cl.body,
                    &mut self.out.per_event,
                );
            }
            syn::visit::visit_expr_method_call(self, mc);
        }
    }
    DerivedVisitor {
        rel_path,
        query_name,
        out,
    }
    .visit_block(block);
}

fn collect_find_map_arms(
    rel_path: &str,
    query_name: &str,
    expr: &syn::Expr,
    out: &mut BTreeMap<String, Vec<(FieldChange, SourceLoc)>>,
) {
    struct ArmVisitor<'a> {
        rel_path: &'a str,
        query_name: &'a str,
        out: &'a mut BTreeMap<String, Vec<(FieldChange, SourceLoc)>>,
    }
    impl<'ast> Visit<'ast> for ArmVisitor<'_> {
        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            if let Some(val) = unwrap_some_expr(&arm.body) {
                let mut variants = Vec::new();
                collect_pat_variant_names(&arm.pat, &mut variants);
                let loc = span_loc(self.rel_path, arm);
                for var in variants {
                    let ch = FieldChange {
                        field: self.query_name.to_string(),
                        op: "=".to_string(),
                        value: strip_simple_deref(&val),
                    };
                    let entry = self.out.entry(var).or_default();
                    if !entry.iter().any(|(c, _)| c == &ch) {
                        entry.push((ch, loc.clone()));
                    }
                }
            }
            syn::visit::visit_arm(self, arm);
        }
    }
    ArmVisitor {
        rel_path,
        query_name,
        out,
    }
    .visit_expr(expr);
}

fn unwrap_some_expr(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.is_ident("Some")
                && let Some(arg) = c.args.first()
            {
                return Some(compact_tokens(arg));
            }
            None
        }
        syn::Expr::Block(b) => {
            if let Some(syn::Stmt::Expr(e, _)) = b.block.stmts.last() {
                return unwrap_some_expr(e);
            }
            None
        }
        syn::Expr::Paren(p) => unwrap_some_expr(&p.expr),
        syn::Expr::Group(g) => unwrap_some_expr(&g.expr),
        _ => None,
    }
}

fn is_plain_getter(func: &syn::ImplItemFn) -> bool {
    if func.sig.inputs.len() != 1 {
        return false;
    }
    if func.block.stmts.len() != 1 {
        return false;
    }
    let expr = match &func.block.stmts[0] {
        syn::Stmt::Expr(e, _) => e,
        _ => return false,
    };
    let expr = match expr {
        syn::Expr::Return(r) => match &r.expr {
            Some(e) => e.as_ref(),
            None => return true,
        },
        other => other,
    };
    is_trivial_field_expr(expr)
}

fn is_trivial_field_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Field(f) => is_self_or_field_chain(&f.base),
        syn::Expr::Reference(r) => is_trivial_field_expr(&r.expr),
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => {
            is_trivial_field_expr(&u.expr)
        }
        syn::Expr::Paren(p) => is_trivial_field_expr(&p.expr),
        syn::Expr::Group(g) => is_trivial_field_expr(&g.expr),
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            let is_events_meta = matches!(
                m.as_str(),
                "entity_first_persisted_at" | "entity_last_modified_at"
            ) && is_trivial_field_expr(&mc.receiver);
            if is_events_meta {
                return true;
            }
            if matches!(m.as_str(), "expect" | "unwrap")
                && is_trivial_field_expr(&mc.receiver)
            {
                return true;
            }
            mc.args.is_empty()
                && matches!(
                    m.as_str(),
                    "clone"
                        | "to_owned"
                        | "to_string"
                        | "as_ref"
                        | "as_mut"
                        | "as_deref"
                        | "as_str"
                        | "as_slice"
                        | "copied"
                        | "cloned"
                        | "into"
                )
                && is_trivial_field_expr(&mc.receiver)
        }
        syn::Expr::Path(p) => p.path.is_ident("self"),
        _ => false,
    }
}

fn is_self_or_field_chain(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(p) => p.path.is_ident("self"),
        syn::Expr::Field(f) => is_self_or_field_chain(&f.base),
        syn::Expr::Paren(p) => is_self_or_field_chain(&p.expr),
        syn::Expr::Reference(r) => is_self_or_field_chain(&r.expr),
        _ => false,
    }
}

fn extract_query_rule(block: &syn::Block) -> String {
    if block.stmts.len() == 1
        && let syn::Stmt::Expr(e, _) = &block.stmts[0]
    {
        return compact_tokens(e);
    }
    let raw = compact_tokens(block);
    raw.strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .map(str::trim)
        .unwrap_or(&raw)
        .to_string()
}

pub fn extract_creusot_attrs(fn_name: &str, attrs: &[syn::Attribute]) -> Vec<CreusotContract> {
    let mut contracts = Vec::new();
    for attr in attrs {
        let txt = compact_tokens(&attr.meta);
        if txt.contains("requires(") || txt.contains("ensures(") {
            let kind = if txt.contains("requires(") {
                "requires"
            } else {
                "ensures"
            };
            contracts.push(CreusotContract {
                fn_name: fn_name.to_string(),
                kind: kind.to_string(),
                expr: txt,
            });
        }
    }
    contracts
}

struct BodyInspector<'a> {
    rel_path: &'a str,
    event_enum: Option<&'a str>,
    glob_event_enums: Vec<String>,
    param_names: BTreeSet<String>,
    is_fault_fn: bool,
    local_inits: BTreeMap<String, String>,
    condition_stack: Vec<String>,
    in_comparison: usize,
    idempotent_if: Vec<IdempotencyRule>,
    idem_locs: Vec<(SourceLoc, String)>,
    guards: Vec<GuardRule>,
    guard_locs: Vec<SourceLoc>,
    called_helpers: Vec<HelperCall>,
    called_self_methods: Vec<SelfMethodCall>,
    receiver_method_calls: Vec<(String, String)>,
    emitted_events: Vec<RawEmittedEvent>,
    mutated_fields: Vec<FieldChange>,
    mut_locs: Vec<SourceLoc>,
}

impl<'a> BodyInspector<'a> {
    fn new(
        rel_path: &'a str,
        event_enum: Option<&'a str>,
        file_glob_events: &[String],
        params: &[ParamModel],
        is_fault_fn: bool,
    ) -> Self {
        let param_names = params
            .iter()
            .map(|p| p.name.trim_start_matches("mut ").to_string())
            .collect();
        Self {
            rel_path,
            event_enum,
            glob_event_enums: file_glob_events.to_vec(),
            param_names,
            is_fault_fn,
            local_inits: BTreeMap::new(),
            condition_stack: Vec::new(),
            in_comparison: 0,
            idempotent_if: Vec::new(),
            idem_locs: Vec::new(),
            guards: Vec::new(),
            guard_locs: Vec::new(),
            called_helpers: Vec::new(),
            called_self_methods: Vec::new(),
            receiver_method_calls: Vec::new(),
            emitted_events: Vec::new(),
            mutated_fields: Vec::new(),
            mut_locs: Vec::new(),
        }
    }

    fn current_condition(&self) -> Option<String> {
        if self.condition_stack.is_empty() {
            None
        } else {
            Some(self.condition_stack.join(" && "))
        }
    }

    fn with_enclosing_cond(&self, local_cond: &str) -> String {
        let enclosing: Vec<&str> = self
            .condition_stack
            .iter()
            .map(String::as_str)
            .filter(|c| !c.starts_with("for "))
            .collect();
        if enclosing.is_empty() {
            local_cond.to_string()
        } else if local_cond.contains(" || ") {
            format!("{} && ({local_cond})", enclosing.join(" && "))
        } else {
            format!("{} && {local_cond}", enclosing.join(" && "))
        }
    }

    fn push_guard(&mut self, condition: String, rejection: String, loc: SourceLoc) {
        let is_fault = self.is_fault_fn
            || rejection == "Fatal"
            || rejection.ends_with("::Fatal")
            || rejection.ends_with("Fault");
        let rule = GuardRule {
            condition,
            rejection,
            via_helper: None,
            is_fault,
        };
        if !self.guards.contains(&rule) {
            self.guards.push(rule);
            self.guard_locs.push(loc);
        }
    }

    fn push_idempotent(&mut self, rule: IdempotencyRule, loc: SourceLoc, anchor_ident: String) {
        if !self.idempotent_if.contains(&rule) {
            self.idempotent_if.push(rule);
            self.idem_locs.push((loc, anchor_ident));
        }
    }

    fn push_helper(&mut self, h: HelperCall) {
        if !self.called_helpers.contains(&h) {
            self.called_helpers.push(h);
        }
    }

    fn push_self_call(&mut self, method: String) {
        let sc = SelfMethodCall {
            method,
            condition: self.current_condition(),
        };
        if !self.called_self_methods.contains(&sc) {
            self.called_self_methods.push(sc);
        }
    }

    fn push_event(
        &mut self,
        enum_hint: Option<String>,
        variant: String,
        fields: Vec<EventFieldValue>,
        loc: SourceLoc,
    ) {
        let cond = self.current_condition();
        if !self
            .emitted_events
            .iter()
            .any(|e| e.variant == variant && e.condition == cond && e.fields == fields)
        {
            self.emitted_events.push(RawEmittedEvent {
                enum_hint,
                variant,
                fields,
                condition: cond,
                loc,
            });
        }
    }

    fn push_mutation(&mut self, field: String, op: &str, value: String, loc: SourceLoc) {
        let change = FieldChange {
            field,
            op: op.to_string(),
            value,
        };
        if !self.mutated_fields.contains(&change) {
            self.mutated_fields.push(change);
            self.mut_locs.push(loc);
        }
    }

    fn resolve_field_value(&self, name: &str, expr: &syn::Expr) -> String {
        let raw = compact_tokens(expr);
        if raw == name
            && !self.param_names.contains(name)
            && let Some(init) = self.local_inits.get(name)
        {
            return init.clone();
        }
        if let syn::Expr::Path(p) = expr
            && p.path.segments.len() == 1
        {
            let ident = p.path.segments[0].ident.to_string();
            if !self.param_names.contains(&ident)
                && let Some(init) = self.local_inits.get(&ident)
            {
                return init.clone();
            }
        }
        raw
    }

    fn match_event_path(&self, path: &syn::Path) -> Option<(Option<String>, String)> {
        let n = path.segments.len();
        if n >= 2 {
            let ty_seg = path.segments[n - 2].ident.to_string();
            let var_seg = path.segments[n - 1].ident.to_string();
            let starts_upper = var_seg.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if !starts_upper
                || matches!(var_seg.as_str(), "Default" | "None" | "Some" | "Ok" | "Err")
            {
                return None;
            }
            if let Some(ev_name) = self.event_enum {
                if ty_seg == ev_name {
                    return Some((Some(ty_seg), var_seg));
                }
                return None;
            }
            if ty_seg.ends_with("Event") {
                return Some((Some(ty_seg), var_seg));
            }
        } else if n == 1 && !self.glob_event_enums.is_empty() {
            let var_seg = path.segments[0].ident.to_string();
            let starts_upper = var_seg.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if starts_upper
                && !matches!(
                    var_seg.as_str(),
                    "Some" | "None" | "Ok" | "Err" | "Self" | "Default" | "Vec" | "String"
                )
            {
                return Some((self.glob_event_enums.first().cloned(), var_seg));
            }
        }
        None
    }
}

impl<'ast> Visit<'ast> for BodyInspector<'_> {
    fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
        collect_glob_event_enums(&u.tree, &mut self.glob_event_enums);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let macro_name = node
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if macro_name == "idempotency_guard" {
            if let Some(rule) = parse_idempotency_guard(&node.tokens) {
                self.push_idempotent(
                    rule,
                    span_loc(self.rel_path, node),
                    "idempotency_guard".to_string(),
                );
            }
        } else if macro_name == "ensure" {
            let parts = split_top_level_commas(node.tokens.clone());
            if parts.len() >= 2 {
                let cond = compact_token_trees(&parts[0]);
                let rej_raw = compact_token_trees(&parts[1]);
                let rej = syn::parse_str::<syn::Expr>(&rej_raw)
                    .map(|e| extract_rejection_leaf_name(&e))
                    .unwrap_or(rej_raw);
                self.push_guard(format!("!({cond})"), rej, span_loc(self.rel_path, node));
            }
        } else if macro_name == "bail" {
            let rej_raw = compact_tokens(&node.tokens);
            let rej = syn::parse_str::<syn::Expr>(&rej_raw)
                .map(|e| extract_rejection_leaf_name(&e))
                .unwrap_or(rej_raw);
            let cond = self
                .current_condition()
                .unwrap_or_else(|| "always".to_string());
            self.push_guard(cond, rej, span_loc(self.rel_path, node));
        } else if macro_name == "vec" {
            if let Ok(exprs) = syn::parse::Parser::parse2(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
                node.tokens.clone(),
            ) {
                for expr in &exprs {
                    self.visit_expr(expr);
                }
            }
        }
        syn::visit::visit_macro(self, node);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let saved = self.condition_stack.len();
        for stmt in &block.stmts {
            self.visit_stmt(stmt);
            // Early-return `if cond { ... return Ok(Executed(...)); }` means subsequent
            // statements in this block only execute when `!(cond)`.
            if let syn::Stmt::Expr(syn::Expr::If(i), _) = stmt
                && i.else_branch.is_none()
                && block_always_returns_executed_ok(&i.then_branch)
            {
                self.condition_stack
                    .push(format!("!({})", compact_tokens(&i.cond)));
            }
            // Early-return `let Pat = expr else { return Ok(Executed(...)); };` means
            // subsequent statements only execute when `expr matches Pat`.
            if let syn::Stmt::Local(l) = stmt
                && let Some(init) = &l.init
                && let Some((_, diverge)) = &init.diverge
                && expr_always_returns_executed_ok(diverge)
            {
                self.condition_stack.push(format!(
                    "{} matches {}",
                    compact_tokens(&init.expr),
                    compact_tokens(&l.pat)
                ));
            }
        }
        self.condition_stack.truncate(saved);
    }

    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        self.visit_expr(&node.expr);
        let loop_cond = format!(
            "for {} in {}",
            compact_tokens(&node.pat),
            compact_tokens(&node.expr)
        );
        self.condition_stack.push(loop_cond);
        self.visit_block(&node.body);
        self.condition_stack.pop();
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        let cond = compact_tokens(&node.cond);
        let full_cond = self.with_enclosing_cond(&cond);
        if let Some(rej) = block_immediate_err(&node.then_branch) {
            self.push_guard(
                full_cond.clone(),
                rej,
                span_loc(self.rel_path, &node.then_branch),
            );
        }
        if let Some(anchor) = block_already_applied_anchor(&node.then_branch) {
            self.push_idempotent(
                IdempotencyRule {
                    already_applied: format!("when {full_cond}"),
                    resets_on: None,
                    snapshot: None,
                },
                span_loc(self.rel_path, &node.then_branch),
                anchor,
            );
        }

        // Capture `if cond { Ok(()) } else { Err(rej) }` refusals!
        if let Some((_, else_expr)) = &node.else_branch
            && let Some(rej) =
                is_err_return_expr(else_expr).or_else(|| unwrap_err_call(else_expr))
        {
            let neg = self.with_enclosing_cond(&format!("!({cond})"));
            self.push_guard(neg, rej, span_loc(self.rel_path, else_expr.as_ref()));
        }

        self.visit_expr(&node.cond);
        self.condition_stack.push(cond.clone());
        self.visit_block(&node.then_branch);
        self.condition_stack.pop();

        if let Some((_, else_expr)) = &node.else_branch {
            if matches!(&**else_expr, syn::Expr::If(_)) {
                self.visit_expr(else_expr);
            } else {
                self.condition_stack.push(format!("!({cond})"));
                self.visit_expr(else_expr);
                self.condition_stack.pop();
            }
        }
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let Some(init) = &node.init {
            if let Some((_, diverge)) = &init.diverge {
                let pat_cond = format!(
                    "!(let {} = {})",
                    compact_tokens(&node.pat),
                    compact_tokens(&init.expr)
                );
                let full_cond = self.with_enclosing_cond(&pat_cond);
                if let Some(rej) =
                    is_err_return_expr(diverge).or_else(|| unwrap_err_call(diverge))
                {
                    self.push_guard(full_cond, rej, span_loc(self.rel_path, diverge.as_ref()));
                } else if let Some(anchor) = expr_already_applied_anchor(diverge) {
                    self.push_idempotent(
                        IdempotencyRule {
                            already_applied: format!("when {full_cond}"),
                            resets_on: None,
                            snapshot: None,
                        },
                        span_loc(self.rel_path, diverge.as_ref()),
                        anchor,
                    );
                }
            }
            if let syn::Pat::Ident(pi) = &node.pat
                && pi.mutability.is_none()
            {
                let name = pi.ident.to_string();
                let is_simple = !matches!(
                    &*init.expr,
                    syn::Expr::Block(_)
                        | syn::Expr::Loop(_)
                        | syn::Expr::ForLoop(_)
                        | syn::Expr::While(_)
                        | syn::Expr::Struct(_)
                );
                if is_simple {
                    let val = compact_tokens(&init.expr);
                    let is_fresh_ctor = val.contains("::new(")
                        || val.contains("::new_v4(")
                        || val.contains("::new_v7(")
                        || val.contains("Utc::now(");
                    if !is_fresh_ctor && val.len() <= 200 && !self.param_names.contains(&name) {
                        self.local_inits.insert(name, val);
                    }
                }
            }
        }
        syn::visit::visit_local(self, node);
    }

    fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
        self.visit_expr(&node.expr);
        let scrutinee = compact_tokens(&node.expr);
        let mut prior_pats: Vec<String> = Vec::new();
        for arm in &node.arms {
            let pat = compact_tokens(&arm.pat);
            let is_wild = pat == "_" || matches!(&arm.pat, syn::Pat::Wild(_));
            let arm_cond = if is_wild {
                let neg_prior = if prior_pats.is_empty() {
                    None
                } else {
                    Some(format!(
                        "!({scrutinee} matches {})",
                        prior_pats.join(" | ")
                    ))
                };
                match (neg_prior, &arm.guard) {
                    (Some(np), Some((_, g))) => format!("{np} && {}", compact_tokens(g)),
                    (Some(np), None) => np,
                    (None, Some((_, g))) => compact_tokens(g),
                    (None, None) => format!("{scrutinee} matches _"),
                }
            } else {
                let (c, pat_desc) = match &arm.guard {
                    Some((_, g)) => {
                        let g_txt = compact_tokens(g);
                        (
                            format!("{scrutinee} matches {pat} if {g_txt}"),
                            format!("{pat} if {g_txt}"),
                        )
                    }
                    None => (format!("{scrutinee} matches {pat}"), pat),
                };
                prior_pats.push(pat_desc);
                c
            };
            let full_cond = self.with_enclosing_cond(&arm_cond);
            if let Some(rej) =
                is_err_return_expr(&arm.body).or_else(|| unwrap_err_call(&arm.body))
            {
                self.push_guard(full_cond.clone(), rej, span_loc(self.rel_path, arm));
            }
            if let Some(anchor) = expr_already_applied_anchor(&arm.body) {
                self.push_idempotent(
                    IdempotencyRule {
                        already_applied: format!("when {full_cond}"),
                        resets_on: None,
                        snapshot: None,
                    },
                    span_loc(self.rel_path, arm),
                    anchor,
                );
            }
            self.condition_stack.push(arm_cond);
            self.visit_expr(&arm.body);
            self.condition_stack.pop();
        }
    }

    fn visit_expr_try(&mut self, node: &'ast syn::ExprTry) {
        inspect_fallible_expr(&node.expr, self);
        syn::visit::visit_expr_try(self, node);
    }

    fn visit_expr_return(&mut self, node: &'ast syn::ExprReturn) {
        if let Some(expr) = &node.expr {
            inspect_fallible_expr(expr, self);
        }
        syn::visit::visit_expr_return(self, node);
    }

    fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
        let assign_op = match node.op {
            syn::BinOp::AddAssign(_) => Some("+="),
            syn::BinOp::SubAssign(_) => Some("-="),
            syn::BinOp::MulAssign(_) => Some("*="),
            syn::BinOp::DivAssign(_) => Some("/="),
            syn::BinOp::RemAssign(_) => Some("%="),
            _ => None,
        };
        if let Some(op) = assign_op {
            if let Some(field) = self_field_name(&node.left) {
                self.push_mutation(
                    field,
                    op,
                    compact_tokens(&node.right),
                    span_loc(self.rel_path, node),
                );
            }
            if let syn::Expr::Path(p) = &*node.left
                && p.path.segments.len() == 1
            {
                self.local_inits
                    .remove(&p.path.segments[0].ident.to_string());
            }
        }

        let is_cmp = matches!(
            node.op,
            syn::BinOp::Eq(_)
                | syn::BinOp::Ne(_)
                | syn::BinOp::Lt(_)
                | syn::BinOp::Le(_)
                | syn::BinOp::Gt(_)
                | syn::BinOp::Ge(_)
        );
        if is_cmp {
            self.in_comparison += 1;
            self.visit_expr(&node.left);
            self.visit_expr(&node.right);
            self.in_comparison -= 1;
        } else {
            syn::visit::visit_expr_binary(self, node);
        }
    }

    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        if self.in_comparison == 0
            && let Some((ev_hint, variant)) = self.match_event_path(&node.path)
        {
            let fields: Vec<EventFieldValue> = node
                .fields
                .iter()
                .map(|fv| {
                    let name = compact_tokens(&fv.member);
                    let value = self.resolve_field_value(&name, &fv.expr);
                    EventFieldValue { name, value }
                })
                .collect();
            self.push_event(ev_hint, variant, fields, span_loc(self.rel_path, node));
        }
        syn::visit::visit_expr_struct(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        let mut matched_event_call = false;
        if self.in_comparison == 0
            && let syn::Expr::Path(p) = &*node.func
            && let Some((ev_hint, variant)) = self.match_event_path(&p.path)
        {
            let fields: Vec<EventFieldValue> = node
                .args
                .iter()
                .enumerate()
                .map(|(i, arg)| {
                    let name = format!("_{i}");
                    let value = self.resolve_field_value(&name, arg);
                    EventFieldValue { name, value }
                })
                .collect();
            self.push_event(ev_hint, variant, fields, span_loc(self.rel_path, node));
            matched_event_call = true;
        }

        if matched_event_call {
            for arg in &node.args {
                self.visit_expr(arg);
            }
        } else {
            syn::visit::visit_expr_call(self, node);
        }
    }

    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        if self.in_comparison == 0
            && let Some((ev_hint, variant)) = self.match_event_path(&node.path)
        {
            self.push_event(ev_hint, variant, Vec::new(), span_loc(self.rel_path, node));
        }
        syn::visit::visit_expr_path(self, node);
    }

    fn visit_expr_assign(&mut self, node: &'ast syn::ExprAssign) {
        if let Some(field) = self_field_name(&node.left) {
            self.push_mutation(
                field,
                "=",
                compact_tokens(&node.right),
                span_loc(self.rel_path, node),
            );
        }
        if let syn::Expr::Path(p) = &*node.left
            && p.path.segments.len() == 1
        {
            self.local_inits
                .remove(&p.path.segments[0].ident.to_string());
        }
        syn::visit::visit_expr_assign(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let m = node.method.to_string();
        if matches!(&*node.receiver, syn::Expr::Path(p) if p.path.is_ident("self")) {
            self.push_self_call(m.clone());
        } else if is_self_or_field_chain(&node.receiver) {
            let recv_txt = compact_tokens(&node.receiver);
            let pair = (recv_txt, m.clone());
            if !self.receiver_method_calls.contains(&pair) {
                self.receiver_method_calls.push(pair);
            }
        }
        if matches!(m.as_str(), "push" | "insert" | "remove" | "clear" | "extend")
            && let Some(field) = self_field_name(&node.receiver)
            && field != "events"
        {
            let args: Vec<String> = node.args.iter().map(compact_tokens).collect();
            self.push_mutation(field, &m, args.join(", "), span_loc(self.rel_path, node));
        }

        // Conditional option/bool combinators like `cond.then(|| Event::Foo)` or `opt.map(|x| Event::Bar)`
        if matches!(m.as_str(), "then" | "then_some") {
            self.visit_expr(&node.receiver);
            self.condition_stack.push(compact_tokens(&node.receiver));
            for arg in &node.args {
                self.visit_expr(arg);
            }
            self.condition_stack.pop();
            return;
        }
        if matches!(m.as_str(), "map" | "and_then") && !is_iterator_receiver(&node.receiver) {
            self.visit_expr(&node.receiver);
            self.condition_stack
                .push(format!("{} is Some", compact_tokens(&node.receiver)));
            for arg in &node.args {
                self.visit_expr(arg);
            }
            self.condition_stack.pop();
            return;
        }
        syn::visit::visit_expr_method_call(self, node);
    }
}

fn inspect_fallible_expr(expr: &syn::Expr, inspector: &mut BodyInspector<'_>) {
    match expr {
        syn::Expr::Await(a) => inspect_fallible_expr(&a.base, inspector),
        syn::Expr::Paren(p) => inspect_fallible_expr(&p.expr, inspector),
        syn::Expr::Group(g) => inspect_fallible_expr(&g.expr, inspector),
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            match m.as_str() {
                "ok_or" => {
                    if let Some(arg) = mc.args.first() {
                        let rej = extract_rejection_leaf_name(arg);
                        let target = compact_tokens(&mc.receiver);
                        inspector.push_guard(
                            format!("{target} is None"),
                            rej,
                            span_loc(inspector.rel_path, mc),
                        );
                    }
                }
                "ok_or_else" => {
                    if let Some(arg) = mc.args.first() {
                        let rej = extract_closure_rejection(arg);
                        let target = compact_tokens(&mc.receiver);
                        inspector.push_guard(
                            format!("{target} is None"),
                            rej,
                            span_loc(inspector.rel_path, mc),
                        );
                    }
                }
                "map_err" => {
                    if let Some(arg) = mc.args.first() {
                        let rej = extract_closure_rejection(arg);
                        let target = compact_tokens(&mc.receiver);
                        inspector.push_guard(
                            format!("{target} fails"),
                            rej,
                            span_loc(inspector.rel_path, mc),
                        );
                    }
                    inspect_fallible_expr(&mc.receiver, inspector);
                }
                "into" | "lift" | "context" | "with_context" | "narrow_rejected" => {
                    inspect_fallible_expr(&mc.receiver, inspector);
                }
                _ => {
                    if matches!(&*mc.receiver, syn::Expr::Path(p) if p.path.is_ident("self")) {
                        inspector.push_helper(HelperCall::SelfMethod(m));
                    }
                }
            }
        }
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func {
                let segs: Vec<&syn::PathSegment> = p.path.segments.iter().collect();
                if segs.len() >= 2 {
                    let owner = segs[segs.len() - 2].ident.to_string();
                    let func = segs[segs.len() - 1].ident.to_string();
                    if owner == "Self" {
                        inspector.push_helper(HelperCall::SelfMethod(func));
                    } else if owner.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                        inspector.push_helper(HelperCall::TypeFn(owner, func));
                    } else {
                        inspector.push_helper(HelperCall::FreeFn(func));
                    }
                } else if let Some(seg) = segs.first() {
                    let func = seg.ident.to_string();
                    if func.chars().next().is_some_and(|ch| ch.is_ascii_lowercase()) {
                        inspector.push_helper(HelperCall::FreeFn(func));
                    }
                }
            }
        }
        _ => {}
    }
}

fn extract_closure_rejection(expr: &syn::Expr) -> String {
    match expr {
        syn::Expr::Closure(cl) => extract_rejection_leaf_name(&cl.body),
        other => extract_rejection_leaf_name(other),
    }
}

fn self_field_name(expr: &syn::Expr) -> Option<String> {
    if let syn::Expr::Field(f) = expr
        && matches!(&*f.base, syn::Expr::Path(p) if p.path.is_ident("self"))
        && let syn::Member::Named(id) = &f.member
    {
        return Some(id.to_string());
    }
    None
}

pub fn parse_idempotency_guard(tokens: &proc_macro2::TokenStream) -> Option<IdempotencyRule> {
    let mut already_applied: Option<String> = None;
    let mut resets_on: Option<String> = None;
    let mut snapshot: Option<String> = None;

    for seg in split_top_level_commas(tokens.clone()) {
        if seg.len() >= 3
            && let TokenTree::Ident(key) = &seg[0]
            && let TokenTree::Punct(colon) = &seg[1]
            && colon.as_char() == ':'
        {
            let val = compact_token_trees(&seg[2..]);
            if val.is_empty() {
                continue;
            }
            match key.to_string().as_str() {
                "already_applied" => already_applied = Some(val),
                "resets_on" => resets_on = Some(val),
                "snapshot" => snapshot = Some(val),
                _ => {}
            }
        }
    }

    already_applied.map(|aa| IdempotencyRule {
        already_applied: aa,
        resets_on,
        snapshot,
    })
}

fn block_immediate_err(block: &syn::Block) -> Option<String> {
    for stmt in &block.stmts {
        if let syn::Stmt::Expr(e, _) = stmt
            && let Some(rej) = is_err_return_expr(e).or_else(|| unwrap_err_call(e))
        {
            return Some(rej);
        }
    }
    None
}

fn block_always_returns_executed_ok(block: &syn::Block) -> bool {
    let Some(syn::Stmt::Expr(syn::Expr::Return(r), _)) = block.stmts.last() else {
        return false;
    };
    let Some(expr) = &r.expr else {
        return false;
    };
    let txt = compact_tokens(expr);
    (txt.contains("Ok(") || txt.contains("Executed("))
        && !txt.contains("AlreadyApplied")
        && !txt.contains("DidNotExecute")
        && !txt.contains("Err(")
}

fn expr_always_returns_executed_ok(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Block(b) => block_always_returns_executed_ok(&b.block),
        syn::Expr::Return(r) => r.expr.as_deref().is_some_and(|e| {
            let txt = compact_tokens(e);
            (txt.contains("Ok(") || txt.contains("Executed("))
                && !txt.contains("AlreadyApplied")
                && !txt.contains("DidNotExecute")
                && !txt.contains("Err(")
        }),
        _ => false,
    }
}

fn is_iterator_receiver(expr: &syn::Expr) -> bool {
    if let syn::Expr::MethodCall(mc) = expr {
        let m = mc.method.to_string();
        if matches!(
            m.as_str(),
            "iter"
                | "iter_mut"
                | "into_iter"
                | "iter_all"
                | "iter_persisted"
                | "filter"
                | "filter_map"
                | "flat_map"
                | "map"
                | "enumerate"
                | "zip"
                | "rev"
                | "chain"
                | "take_while"
                | "skip_while"
                | "keys"
                | "values"
                | "drain"
        ) {
            return true;
        }
    }
    false
}

fn block_already_applied_anchor(block: &syn::Block) -> Option<String> {
    // Only match blocks that DIRECTLY return AlreadyApplied / DidNotExecute,
    // never blocks that merely contain an inner conditional `if ... { return AlreadyApplied }`.
    for stmt in &block.stmts {
        match stmt {
            syn::Stmt::Expr(expr, _) => {
                if let Some(a) = expr_already_applied_anchor(expr) {
                    return Some(a);
                }
            }
            syn::Stmt::Local(_) | syn::Stmt::Item(_) | syn::Stmt::Macro(_) => {}
        }
    }
    None
}

fn expr_already_applied_anchor(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Block(b) => block_already_applied_anchor(&b.block),
        syn::Expr::Return(r) => r.expr.as_deref().and_then(expr_already_applied_anchor),
        syn::Expr::Paren(p) => expr_already_applied_anchor(&p.expr),
        syn::Expr::Group(g) => expr_already_applied_anchor(&g.expr),
        syn::Expr::Path(p) => {
            let txt = compact_tokens(p);
            if txt.ends_with("AlreadyApplied") {
                Some("AlreadyApplied".to_string())
            } else if txt.ends_with("DidNotExecute") {
                Some("DidNotExecute".to_string())
            } else {
                None
            }
        }
        syn::Expr::Call(c) => {
            let fn_txt = compact_tokens(&c.func);
            if fn_txt.ends_with("AlreadyApplied") {
                Some("AlreadyApplied".to_string())
            } else if fn_txt.ends_with("DidNotExecute") {
                Some("DidNotExecute".to_string())
            } else if matches!(fn_txt.as_str(), "Ok" | "Some") && c.args.len() == 1 {
                expr_already_applied_anchor(&c.args[0])
            } else {
                None
            }
        }
        _ => None,
    }
}

fn has_service_like_fields(s: &syn::ItemStruct) -> bool {
    let check_ty = |ty: &syn::Type| -> bool {
        let t = compact_tokens(ty);
        t.contains("PgPool")
            || t.contains("CalaLedger")
            || t.contains("Outbox")
            || t.contains("UseCase")
            || t.contains("Clock")
            || t.contains("SynchronousEffect")
            || t.contains("Repo<")
            || t.ends_with("Repo")
            || t.contains("Repository")
            || t.contains("Service<")
            || t.ends_with("Service")
            || t.ends_with("Publisher")
            || t.contains("Publisher<")
            || t.ends_with("Client")
            || t.contains("Client<")
            || t.ends_with("Ledger")
            || t.ends_with("Db")
    };
    match &s.fields {
        syn::Fields::Named(n) => n.named.iter().any(|f| check_ty(&f.ty)),
        syn::Fields::Unnamed(u) => u.unnamed.iter().any(|f| check_ty(&f.ty)),
        syn::Fields::Unit => false,
    }
}

fn extract_hydration(
    rel_path: &str,
    imp: &syn::ItemImpl,
) -> BTreeMap<String, Vec<(FieldChange, SourceLoc)>> {
    let mut map: BTreeMap<String, Vec<(FieldChange, SourceLoc)>> = BTreeMap::new();
    struct HydrateVisitor<'a> {
        rel_path: &'a str,
        out: &'a mut BTreeMap<String, Vec<(FieldChange, SourceLoc)>>,
    }
    impl<'ast> Visit<'ast> for HydrateVisitor<'_> {
        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            let mut variants = Vec::new();
            collect_pat_variant_names(&arm.pat, &mut variants);
            if !variants.is_empty() {
                let mut changes = Vec::new();
                collect_hydration_changes(&arm.body, &mut changes);
                if !changes.is_empty() {
                    let loc = span_loc(self.rel_path, arm);
                    for variant in variants {
                        let entry = self.out.entry(variant).or_default();
                        for ch in &changes {
                            if !entry.iter().any(|(c, _)| c == ch) {
                                entry.push((ch.clone(), loc.clone()));
                            }
                        }
                    }
                }
            }
            syn::visit::visit_arm(self, arm);
        }
    }
    HydrateVisitor {
        rel_path,
        out: &mut map,
    }
    .visit_item_impl(imp);
    map
}

fn collect_pat_variant_names(pat: &syn::Pat, out: &mut Vec<String>) {
    match pat {
        syn::Pat::Or(or) => {
            for case in &or.cases {
                collect_pat_variant_names(case, out);
            }
        }
        syn::Pat::Struct(s) => {
            if let Some(seg) = s.path.segments.last() {
                out.push(seg.ident.to_string());
            }
        }
        syn::Pat::TupleStruct(ts) => {
            if let Some(seg) = ts.path.segments.last() {
                let name = seg.ident.to_string();
                if name == "Event" && ts.elems.len() == 1 {
                    collect_pat_variant_names(&ts.elems[0], out);
                } else if name != "Snapshot" {
                    out.push(name);
                }
            }
        }
        syn::Pat::Path(p) => {
            if let Some(seg) = p.path.segments.last() {
                let name = seg.ident.to_string();
                if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                    out.push(name);
                }
            }
        }
        syn::Pat::Reference(r) => collect_pat_variant_names(&r.pat, out),
        _ => {}
    }
}

fn collect_hydration_changes(expr: &syn::Expr, out: &mut Vec<FieldChange>) {
    struct ChangeVisitor<'a>(&'a mut Vec<FieldChange>);
    impl<'ast> Visit<'ast> for ChangeVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            self.visit_expr(&node.receiver);
            for arg in &node.args {
                self.visit_expr(arg);
            }
            let m = node.method.to_string();
            if !matches!(
                m.as_str(),
                "clone"
                    | "to_owned"
                    | "into"
                    | "unwrap"
                    | "expect"
                    | "build"
                    | "iter_all"
                    | "push"
                    | "try_into"
                    | "ok_or"
                    | "ok_or_else"
            ) && receiver_starts_with_builder(&node.receiver)
            {
                let args: Vec<String> = node
                    .args
                    .iter()
                    .map(|a| strip_simple_deref(&compact_tokens(a)))
                    .collect();
                let value = args.join(", ");
                let ch = FieldChange {
                    field: m,
                    op: "=".to_string(),
                    value,
                };
                if !self.0.contains(&ch) {
                    self.0.push(ch);
                }
            } else if matches!(m.as_str(), "push" | "insert" | "remove" | "clear")
                && let Some(target) = local_or_field_ident(&node.receiver)
                && target != "builder"
                && target != "events"
            {
                let args: Vec<String> = node
                    .args
                    .iter()
                    .map(|a| strip_simple_deref(&compact_tokens(a)))
                    .collect();
                let ch = FieldChange {
                    field: target,
                    op: m,
                    value: args.join(", "),
                };
                if !self.0.contains(&ch) {
                    self.0.push(ch);
                }
            }
        }

        fn visit_expr_assign(&mut self, node: &'ast syn::ExprAssign) {
            if let Some(target) = local_or_field_ident(&node.left)
                && target != "builder"
            {
                let value = strip_simple_deref(&compact_tokens(&node.right));
                let ch = FieldChange {
                    field: target,
                    op: "=".to_string(),
                    value,
                };
                if !self.0.contains(&ch) {
                    self.0.push(ch);
                }
            }
            syn::visit::visit_expr_assign(self, node);
        }

        fn visit_expr_binary(&mut self, node: &'ast syn::ExprBinary) {
            let assign_op = match node.op {
                syn::BinOp::AddAssign(_) => Some("+="),
                syn::BinOp::SubAssign(_) => Some("-="),
                syn::BinOp::MulAssign(_) => Some("*="),
                syn::BinOp::DivAssign(_) => Some("/="),
                _ => None,
            };
            if let Some(op) = assign_op
                && let Some(target) = local_or_field_ident(&node.left)
                && target != "builder"
            {
                let value = strip_simple_deref(&compact_tokens(&node.right));
                let ch = FieldChange {
                    field: target,
                    op: op.to_string(),
                    value,
                };
                if !self.0.contains(&ch) {
                    self.0.push(ch);
                }
            }
            syn::visit::visit_expr_binary(self, node);
        }
    }
    ChangeVisitor(out).visit_expr(expr);
}

fn local_or_field_ident(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Path(p) if p.path.segments.len() == 1 => {
            Some(p.path.segments[0].ident.to_string())
        }
        syn::Expr::Field(f) => match &f.member {
            syn::Member::Named(id) => Some(id.to_string()),
            _ => None,
        },
        _ => None,
    }
}

fn receiver_starts_with_builder(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(p) => p.path.is_ident("builder"),
        syn::Expr::MethodCall(mc) => receiver_starts_with_builder(&mc.receiver),
        _ => false,
    }
}

fn is_value_object_candidate(rel_path: &str, name: &str) -> bool {
    if name.len() < 3 {
        return false;
    }
    let bad_path = rel_path.ends_with("service.rs")
        || rel_path.ends_with("repo.rs")
        || rel_path.ends_with("error.rs")
        || rel_path.ends_with("publisher.rs")
        || rel_path.ends_with("client.rs")
        || rel_path.ends_with("view.rs")
        || rel_path.ends_with("lib.rs")
        || rel_path.ends_with("test_utils.rs")
        || rel_path.ends_with("_test.rs")
        || rel_path.ends_with("tests.rs")
        || rel_path.contains("/effects/")
        || rel_path.contains("/sweeps/")
        || rel_path.contains("/graphql/")
        || rel_path.contains("/migrations/")
        || rel_path.contains("/tests/");
    if bad_path {
        return false;
    }
    let bad_name = name.starts_with("New")
        || name.ends_with("Repo")
        || name.ends_with("Repository")
        || name.ends_with("Service")
        || name.ends_with("Error")
        || name.ends_with("Rejection")
        || name.ends_with("Fault")
        || name.ends_with("Fail")
        || name.ends_with("Builder")
        || name.ends_with("Client")
        || name.ends_with("Publisher")
        || name.ends_with("Executor")
        || name.ends_with("Args")
        || name.ends_with("Effect")
        || name.ends_with("Sweep")
        || name.ends_with("Handler")
        || name.ends_with("Config")
        || name.ends_with("View")
        || name.ends_with("Filter")
        || name.ends_with("Filters")
        || name.ends_with("Scope")
        || name.ends_with("Query")
        || name.ends_with("Mutation")
        || name.ends_with("Subscription")
        || name.ends_with("Event")
        || name.ends_with("Snapshot");
    !bad_name
}

fn extract_serde_attr(attrs: &[syn::Attribute]) -> Option<String> {
    let mut parts = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("serde") {
            let s = compact_tokens(&attr.meta);
            if let Some(inner) = s.strip_prefix("serde(").and_then(|x| x.strip_suffix(')')) {
                parts.push(inner.trim().to_string());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

fn extract_file_unit_def(ast: &syn::File) -> Option<String> {
    for item in &ast.items {
        if let syn::Item::Macro(m) = item
            && m.mac
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "define_unit")
        {
            return Some(compact_tokens(&m.mac.tokens));
        }
    }
    None
}

fn extract_snapshot_fields(s: &syn::ItemStruct) -> Vec<FieldModel> {
    let mut fields = Vec::new();
    if let syn::Fields::Named(named) = &s.fields {
        for f in &named.named {
            let Some(id) = &f.ident else {
                continue;
            };
            let ty = compact_tokens(&f.ty);
            let is_default = extract_serde_attr(&f.attrs)
                .is_some_and(|sa| sa.contains("default"));
            fields.push(FieldModel {
                name: id.to_string(),
                is_optional: is_option_type(&ty),
                ty,
                vis: vis_of(&f.vis),
                is_default,
            });
        }
    }
    fields
}

fn extract_classify_attr(attrs: &[syn::Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.path().is_ident("classify") || attr.path().is_ident("rejection") {
            return Some(compact_tokens(&attr.meta));
        }
    }
    None
}

fn extract_rejection_struct(s: &syn::ItemStruct) -> archetype_ir::RejectionModel {
    archetype_ir::RejectionModel {
        name: s.ident.to_string(),
        classify: extract_classify_attr(&s.attrs),
        variants: Vec::new(),
    }
}

fn extract_rejection_enum(e: &syn::ItemEnum) -> archetype_ir::RejectionModel {
    let variants = e
        .variants
        .iter()
        .map(|v| (v.ident.to_string(), extract_classify_attr(&v.attrs)))
        .collect();
    archetype_ir::RejectionModel {
        name: e.ident.to_string(),
        classify: extract_classify_attr(&e.attrs),
        variants,
    }
}

fn extract_value_struct(
    file: &ParsedFile<'_>,
    s: &syn::ItemStruct,
    file_consts: &BTreeMap<String, String>,
    file_unit_def: Option<&str>,
) -> ValueDefFact {
    let mut fields = Vec::new();
    match &s.fields {
        syn::Fields::Named(named) => {
            for f in &named.named {
                let Some(id) = &f.ident else {
                    continue;
                };
                let ty = compact_tokens(&f.ty);
                fields.push((
                    FieldModel {
                        name: id.to_string(),
                        is_optional: is_option_type(&ty),
                        ty,
                        vis: vis_of(&f.vis),
                        is_default: false,
                    },
                    span_loc(&file.rel_path, f),
                ));
            }
        }
        syn::Fields::Unnamed(unnamed) => {
            for (idx, f) in unnamed.unnamed.iter().enumerate() {
                let ty = compact_tokens(&f.ty);
                fields.push((
                    FieldModel {
                        name: format!("_{idx}"),
                        is_optional: is_option_type(&ty),
                        ty,
                        vis: vis_of(&f.vis),
                        is_default: false,
                    },
                    span_loc(&file.rel_path, f),
                ));
            }
        }
        syn::Fields::Unit => {}
    }
    ValueDefFact {
        rel_path: file.rel_path.clone(),
        name: s.ident.to_string(),
        vis: vis_of(&s.vis),
        kind: ValueKind::Struct,
        fields,
        variants: Vec::new(),
        serde_attr: extract_serde_attr(&s.attrs),
        unit_def: file_unit_def.map(|u| u.to_string()),
        consts: file_consts
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        loc: span_loc(&file.rel_path, s),
    }
}

fn extract_value_enum(file: &ParsedFile<'_>, e: &syn::ItemEnum) -> ValueDefFact {
    let mut variants = Vec::new();
    for v in &e.variants {
        let fields = match &v.fields {
            syn::Fields::Named(n) => n
                .named
                .iter()
                .filter_map(|f| {
                    Some(ParamModel {
                        name: f.ident.as_ref()?.to_string(),
                        ty: compact_tokens(&f.ty),
                    })
                })
                .collect(),
            syn::Fields::Unnamed(u) => u
                .unnamed
                .iter()
                .enumerate()
                .map(|(i, f)| ParamModel {
                    name: format!("_{i}"),
                    ty: compact_tokens(&f.ty),
                })
                .collect(),
            syn::Fields::Unit => Vec::new(),
        };
        variants.push((
            EventVariantModel {
                name: v.ident.to_string(),
                fields,
                field_serde: BTreeMap::new(),
            },
            span_loc(&file.rel_path, v),
        ));
    }
    ValueDefFact {
        rel_path: file.rel_path.clone(),
        name: e.ident.to_string(),
        vis: vis_of(&e.vis),
        kind: ValueKind::Enum,
        fields: Vec::new(),
        variants,
        serde_attr: extract_serde_attr(&e.attrs),
        unit_def: None,
        consts: Vec::new(),
        loc: span_loc(&file.rel_path, e),
    }
}

fn is_trivial_struct_ctor(func: &syn::ImplItemFn) -> bool {
    if func.block.stmts.len() != 1 {
        return false;
    }
    let syn::Stmt::Expr(expr, None) = &func.block.stmts[0] else {
        return false;
    };
    matches!(expr, syn::Expr::Struct(_))
        || matches!(expr, syn::Expr::Call(c) if compact_tokens(&c.func) == "Self")
}

fn extract_value_trait_ctor(
    file: &ParsedFile<'_>,
    type_name: &str,
    trait_name: &str,
    trait_path: &syn::Path,
    file_glob_events: &[String],
    imp: &syn::ItemImpl,
) -> Option<ValueImplFact> {
    let target_fn = if trait_name == "TryFrom" {
        "try_from"
    } else {
        "from_str"
    };
    let mut fact = ValueImplFact {
        rel_path: file.rel_path.clone(),
        type_name: type_name.to_string(),
        impl_loc: span_loc(&file.rel_path, imp),
        constructors: Vec::new(),
        commands: Vec::new(),
        assertions: Vec::new(),
        functions: Vec::new(),
    };

    // Extract generic argument for `TryFrom<T>` (e.g. `SignedDecimal`) so multiple `TryFrom` impls don't collide
    let try_from_arg = trait_path.segments.last().and_then(|seg| {
        if let syn::PathArguments::AngleBracketed(ab) = &seg.arguments {
            ab.args.first().map(compact_tokens)
        } else {
            None
        }
    });

    // Resolve `type Error = ...` / `type Err = ...` from the trait impl to get a concrete return type
    let mut err_ty: Option<String> = None;
    for item in &imp.items {
        if let syn::ImplItem::Type(ty_item) = item
            && (ty_item.ident == "Error" || ty_item.ident == "Err")
        {
            err_ty = Some(compact_tokens(&ty_item.ty));
        }
    }

    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) || func.sig.ident != target_fn {
            continue;
        }
        let params = fn_params(&func.sig);
        let raw_ret = fn_return_type(&func.sig);
        let ret = if let Some(et) = &err_ty {
            raw_ret
                .replace("Self::Error", et)
                .replace("Self::Err", et)
        } else {
            raw_ret
        };
        let loc = span_loc(&file.rel_path, func);
        let mut inspector = BodyInspector::new(
            &file.rel_path,
            None,
            file_glob_events,
            &params,
            is_fault_return_type(&ret),
        );
        inspector.visit_block(&func.block);
        let body_rule = extract_query_rule(&func.block);
        if body_rule.is_empty() || body_rule == "{}" {
            continue;
        }
        let val_flow = crate::flow_ir::lower_block(
            &func.block,
            is_fault_return_type(&ret),
            &crate::flow_ir::extract_file_consts(&file.ast),
        );
        // Only record trait constructors that carry real validation / conversion logic (guards or non-trivial flow)
        if inspector.guards.is_empty() && val_flow.is_empty() {
            continue;
        }
        let ctor_name = if trait_name == "TryFrom" {
            match &try_from_arg {
                Some(t) => format!("try_from<{t}>"),
                None => "try_from".to_string(),
            }
        } else {
            "from_str".to_string()
        };
        let em = ExtractedValueMethod {
            model: ValueMethodModel {
                name: ctor_name.clone(),
                vis: Visibility::Pub,
                params,
                return_type: ret,
                idempotent_if: inspector.idempotent_if,
                guards: inspector.guards,
                mutated_fields: Vec::new(),
                body: Some(body_rule),
                flow: val_flow,
            },
            loc,
            guard_locs: inspector.guard_locs,
            idem_locs: inspector.idem_locs,
            mut_locs: Vec::new(),
            called_helpers: inspector.called_helpers,
        };
        fact.constructors.push((ctor_name, em));
    }

    if fact.constructors.is_empty() {
        None
    } else {
        Some(fact)
    }
}

fn extract_value_impl(
    file: &ParsedFile<'_>,
    type_name: &str,
    file_glob_events: &[String],
    imp: &syn::ItemImpl,
) -> Option<ValueImplFact> {
    let mut fact = ValueImplFact {
        rel_path: file.rel_path.clone(),
        type_name: type_name.to_string(),
        impl_loc: span_loc(&file.rel_path, imp),
        constructors: Vec::new(),
        commands: Vec::new(),
        assertions: Vec::new(),
        functions: Vec::new(),
    };

    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) || is_plain_getter(func) {
            continue;
        }
        let fname = func.sig.ident.to_string();
        if matches!(fname.as_str(), "default" | "from" | "into") {
            continue;
        }

        let ret = fn_return_type(&func.sig);
        let params = fn_params(&func.sig);
        let loc = span_loc(&file.rel_path, func);
        let recv = receiver_kind(&func.sig);
        let is_result = ret.starts_with("Result<") || ret.contains("::Result<");
        let returns_unit_result = ret.starts_with("Result<()")
            || ret.contains("::Result<()")
            || ret.starts_with("Result<Idempotent<()>")
            || ret.contains("::Result<Idempotent<()>");

        let mut inspector = BodyInspector::new(
            &file.rel_path,
            None,
            file_glob_events,
            &params,
            is_fault_return_type(&ret),
        );
        inspector.visit_block(&func.block);
        let body_rule = extract_query_rule(&func.block);
        if body_rule.is_empty() || body_rule == "{}" {
            continue;
        }

        match recv {
            None => {
                let returns_self = ret == "Self"
                    || ret == type_name
                    || ret.starts_with("Result<Self")
                    || ret.starts_with(&format!("Result<{type_name}"))
                    || ret.starts_with("Option<Self")
                    || ret.starts_with(&format!("Option<{type_name}"));
                let is_ctor = returns_self
                    && (is_result
                        || fname.starts_with("try_")
                        || fname.starts_with("parse")
                        || fname.starts_with("validate")
                        || fname.starts_with("from_")
                        || fname == "new");
                let val_flow = crate::flow_ir::lower_block(
                    &func.block,
                    is_fault_return_type(&ret),
                    &crate::flow_ir::extract_file_consts(&file.ast),
                );
                if is_ctor {
                    if !is_result && is_trivial_struct_ctor(func) {
                        continue;
                    }
                    let em = ExtractedValueMethod {
                        model: ValueMethodModel {
                            name: fname.clone(),
                            vis: vis_of(&func.vis),
                            params,
                            return_type: ret,
                            idempotent_if: inspector.idempotent_if,
                            guards: inspector.guards,
                            mutated_fields: Vec::new(),
                            body: Some(body_rule),
                            flow: val_flow,
                        },
                        loc,
                        guard_locs: inspector.guard_locs,
                        idem_locs: inspector.idem_locs,
                        mut_locs: Vec::new(),
                        called_helpers: inspector.called_helpers,
                    };
                    fact.constructors.push((fname, em));
                } else {
                    let em = ExtractedValueMethod {
                        model: ValueMethodModel {
                            name: fname.clone(),
                            vis: vis_of(&func.vis),
                            params,
                            return_type: ret,
                            idempotent_if: inspector.idempotent_if,
                            guards: inspector.guards,
                            mutated_fields: Vec::new(),
                            body: Some(body_rule),
                            flow: val_flow,
                        },
                        loc,
                        guard_locs: inspector.guard_locs,
                        idem_locs: inspector.idem_locs,
                        mut_locs: Vec::new(),
                        called_helpers: inspector.called_helpers,
                    };
                    fact.functions.push((fname, em));
                }
            }
            Some(ReceiverKind::RefMut) => {
                let val_flow = crate::flow_ir::lower_block(
                    &func.block,
                    is_fault_return_type(&ret),
                    &crate::flow_ir::extract_file_consts(&file.ast),
                );
                let em = ExtractedValueMethod {
                    model: ValueMethodModel {
                        name: fname.clone(),
                        vis: vis_of(&func.vis),
                        params,
                        return_type: ret,
                        idempotent_if: inspector.idempotent_if,
                        guards: inspector.guards,
                        mutated_fields: inspector.mutated_fields,
                        body: Some(body_rule),
                        flow: val_flow,
                    },
                    loc,
                    guard_locs: inspector.guard_locs,
                    idem_locs: inspector.idem_locs,
                    mut_locs: inspector.mut_locs,
                    called_helpers: inspector.called_helpers,
                };
                fact.commands.push((fname, em));
            }
            Some(ReceiverKind::Ref) if returns_unit_result => {
                let val_flow = crate::flow_ir::lower_block(
                    &func.block,
                    is_fault_return_type(&ret),
                    &crate::flow_ir::extract_file_consts(&file.ast),
                );
                let em = ExtractedValueMethod {
                    model: ValueMethodModel {
                        name: fname.clone(),
                        vis: vis_of(&func.vis),
                        params,
                        return_type: ret,
                        idempotent_if: inspector.idempotent_if,
                        guards: inspector.guards,
                        mutated_fields: Vec::new(),
                        body: None,
                        flow: val_flow,
                    },
                    loc,
                    guard_locs: inspector.guard_locs,
                    idem_locs: inspector.idem_locs,
                    mut_locs: Vec::new(),
                    called_helpers: inspector.called_helpers,
                };
                fact.assertions.push((fname, em));
            }
            Some(ReceiverKind::Ref | ReceiverKind::Value) => {
                let val_flow = crate::flow_ir::lower_block(
                    &func.block,
                    is_fault_return_type(&ret),
                    &crate::flow_ir::extract_file_consts(&file.ast),
                );
                let em = ExtractedValueMethod {
                    model: ValueMethodModel {
                        name: fname.clone(),
                        vis: vis_of(&func.vis),
                        params,
                        return_type: ret,
                        idempotent_if: inspector.idempotent_if,
                        guards: inspector.guards,
                        mutated_fields: Vec::new(),
                        body: Some(body_rule),
                        flow: val_flow,
                    },
                    loc,
                    guard_locs: inspector.guard_locs,
                    idem_locs: inspector.idem_locs,
                    mut_locs: Vec::new(),
                    called_helpers: inspector.called_helpers,
                };
                fact.functions.push((fname, em));
            }
        }
    }

    if fact.constructors.is_empty()
        && fact.commands.is_empty()
        && fact.assertions.is_empty()
        && fact.functions.is_empty()
    {
        None
    } else {
        Some(fact)
    }
}

fn extract_repo_impl(
    file: &ParsedFile<'_>,
    repo_name: &str,
    imp: &syn::ItemImpl,
) -> Option<RepoImplFragment> {
    let mut fns = Vec::new();
    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) {
            continue;
        }
        let fname = func.sig.ident.to_string();
        if matches!(
            fname.as_str(),
            "new" | "pool" | "new_with_pool" | "with_pool" | "inner" | "as_ref"
        ) {
            continue;
        }
        let params = fn_params(&func.sig);
        let return_type = fn_return_type(&func.sig);
        let loc = span_loc(&file.rel_path, func);

        let mut sql_visitor = SqlQueryVisitor::default();
        sql_visitor.visit_block(&func.block);

        let body = if sql_visitor.queries.is_empty() {
            let rule = extract_query_rule(&func.block);
            if rule.is_empty() || rule == "{}" {
                continue;
            }
            Some(rule)
        } else {
            None
        };

        fns.push((
            fname.clone(),
            RepoCustomFnModel {
                name: fname,
                vis: vis_of(&func.vis),
                params,
                return_type,
                sql_queries: sql_visitor.queries,
                body,
            },
            loc,
        ));
    }

    if fns.is_empty() {
        None
    } else {
        Some(RepoImplFragment {
            repo_name: repo_name.to_string(),
            fns,
        })
    }
}

#[derive(Default)]
struct SqlQueryVisitor {
    queries: Vec<RepoSqlQuery>,
}

impl<'ast> Visit<'ast> for SqlQueryVisitor {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let mname = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if matches!(
            mname.as_str(),
            "query"
                | "query_as"
                | "query_scalar"
                | "query_unchecked"
                | "query_as_unchecked"
                | "query_scalar_unchecked"
                | "es_query"
        ) {
            let parts = split_top_level_commas(mac.tokens.clone());
            // Find the first string literal argument as the SQL query text.
            let mut sql_idx = None;
            let mut sql_text = None;
            for (idx, part) in parts.iter().enumerate() {
                if let Some(s) = extract_sql_str_from_trees(part) {
                    sql_idx = Some(idx);
                    sql_text = Some(normalize_sql_whitespace(&s));
                    break;
                }
            }
            if let (Some(si), Some(sql)) = (sql_idx, sql_text) {
                let mut args = Vec::new();
                for part in &parts[si + 1..] {
                    let arg_str = clean_sql_bind_arg(part);
                    if !arg_str.is_empty() {
                        args.push(arg_str);
                    }
                }
                let q = RepoSqlQuery { sql, args };
                if !self.queries.contains(&q) {
                    self.queries.push(q);
                }
            }
        }
        syn::visit::visit_macro(self, mac);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        // Capture builder chains like `sqlx::query("SELECT ...").bind(a).bind(b).fetch_one(...)`
        // only at the outermost call of the chain (when not inside another `.bind(...)`).
        let mname = mc.method.to_string();
        if matches!(
            mname.as_str(),
            "fetch_one" | "fetch_optional" | "fetch_all" | "execute" | "fetch"
        ) && let Some(q) = extract_sqlx_builder_chain(&mc.receiver)
        {
            if !self.queries.contains(&q) {
                self.queries.push(q);
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn extract_sql_str_from_trees(trees: &[TokenTree]) -> Option<String> {
    let ts: proc_macro2::TokenStream = trees.iter().cloned().collect();
    if let Ok(lit) = syn::parse2::<syn::LitStr>(ts.clone()) {
        return Some(lit.value());
    }
    if let Ok(expr) = syn::parse2::<syn::Expr>(ts) {
        return extract_str_lit(&expr);
    }
    None
}

fn clean_sql_bind_arg(trees: &[TokenTree]) -> String {
    let ts: proc_macro2::TokenStream = trees.iter().cloned().collect();
    if let Ok(expr) = syn::parse2::<syn::Expr>(ts) {
        // Strip sqlx type annotation casts like `foo as MyType` or `foo as _`
        if let syn::Expr::Cast(cast) = expr {
            return compact_tokens(&cast.expr);
        }
        return compact_tokens(&expr);
    }
    compact_token_trees(trees)
}

fn normalize_sql_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_string()
}

fn extract_sqlx_builder_chain(mut expr: &syn::Expr) -> Option<RepoSqlQuery> {
    let mut binds = Vec::new();
    loop {
        match expr {
            syn::Expr::MethodCall(mc) => {
                let m = mc.method.to_string();
                if m == "bind"
                    && let Some(arg) = mc.args.first()
                {
                    binds.push(compact_tokens(arg));
                }
                expr = &mc.receiver;
            }
            syn::Expr::Call(call) => {
                let fn_name = match &*call.func {
                    syn::Expr::Path(p) => p
                        .path
                        .segments
                        .last()
                        .map(|s| s.ident.to_string())
                        .unwrap_or_default(),
                    _ => return None,
                };
                if matches!(fn_name.as_str(), "query" | "query_as" | "query_scalar")
                    && let Some(first) = call.args.first()
                    && let Some(sql) = extract_str_lit(first)
                {
                    binds.reverse();
                    return Some(RepoSqlQuery {
                        sql: normalize_sql_whitespace(&sql),
                        args: binds,
                    });
                }
                return None;
            }
            syn::Expr::Paren(p) => expr = &p.expr,
            syn::Expr::Group(g) => expr = &g.expr,
            _ => return None,
        }
    }
}
