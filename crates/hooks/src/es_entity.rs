use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    CreationModel, CreusotContract, EmittedEvent, EntityMethodModel, EntityModel, EventEnumModel,
    EventVariantModel, FieldModel, GuardRule, NestedChildModel, ParamModel, ParserWarning,
    RepoColumnModel, RepoModel,
};
use syn::visit::Visit;

use crate::ast_util::{
    ReceiverKind, compact_tokens, fn_params, fn_return_type, generic_type_args, has_derive,
    is_cfg_test, is_err_return_expr, receiver_kind, span_loc, truncate, type_last_ident,
    unwrap_err_call, vis_of,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct EsEntityHook;

#[derive(Debug, Clone)]
pub struct EntityImplFragment {
    pub struct_name: String,
    pub commands: Vec<(String, EntityMethodModel, archetype_ir::SourceLoc)>,
    pub factories: Vec<(String, EntityMethodModel, archetype_ir::SourceLoc)>,
    pub guards: Vec<(String, EntityMethodModel, archetype_ir::SourceLoc)>,
    pub queries: Vec<(String, EntityMethodModel, archetype_ir::SourceLoc)>,
}

impl Hook for EsEntityHook {
    fn id(&self) -> &'static str {
        "es-entity"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let mut local_event_enums: BTreeMap<String, String> = BTreeMap::new();
        let mut builder_start_fn_fields: BTreeMap<String, Vec<String>> = BTreeMap::new();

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
                    if has_derive(&s.attrs, "EsRepo") {
                        if let Some(repo) = extract_repo_struct(file, s, out) {
                            out.source_locs.push((
                                format!("repo:{}::{}", file.crate_name, repo.name),
                                span_loc(&file.rel_path, s),
                            ));
                            out.repos.push(repo);
                        }
                    }
                    if s.ident.to_string().starts_with("New") {
                        let start_fields = extract_bon_start_fn_fields(s);
                        if !start_fields.is_empty() {
                            builder_start_fn_fields.insert(s.ident.to_string(), start_fields);
                        }
                    }
                }
                syn::Item::Enum(e) if !is_cfg_test(&e.attrs) => {
                    if has_derive(&e.attrs, "EsEvent") {
                        let ev = extract_event_enum(e);
                        out.source_locs.push((
                            format!("event_enum:{}::{}", file.crate_name, ev.name),
                            span_loc(&file.rel_path, e),
                        ));
                        out.events.push(ev);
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
                    let hydration = extract_hydration(imp);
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
                    let initial_events = extract_initial_events(imp, event_enum.as_deref());
                    let start_fn_fields = builder_start_fn_fields
                        .get(&self_name)
                        .cloned()
                        .unwrap_or_default();
                    let target_entity = self_name
                        .strip_prefix("New")
                        .unwrap_or(&self_name)
                        .to_string();
                    out.entity_creations.push((
                        target_entity,
                        CreationModel {
                            builder_struct: self_name,
                            initial_events,
                            start_fn_fields,
                        },
                    ));
                }
                continue;
            }

            if local_event_enums.contains_key(&self_name)
                || file.rel_path.ends_with("/entity.rs")
                || file.rel_path == "src/entity.rs"
            {
                let ev_hint = local_event_enums.get(&self_name).map(|s| s.as_str());
                let frag = extract_entity_inherent_impl(file, &self_name, ev_hint, imp);
                if !frag.commands.is_empty()
                    || !frag.factories.is_empty()
                    || !frag.guards.is_empty()
                    || !frag.queries.is_empty()
                {
                    out.entity_impls.push(frag);
                }
            }
        }
    }
}

fn extract_entity_struct(
    _file: &ParsedFile<'_>,
    s: &syn::ItemStruct,
    _out: &mut FileFacts,
) -> EntityModel {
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
                nested.push(NestedChildModel {
                    field: fname,
                    child_type,
                    soft_delete,
                });
                continue;
            }
            if fname == "id" {
                id_type = Some(compact_tokens(&f.ty));
            }
            fields.push(FieldModel {
                name: fname,
                ty: compact_tokens(&f.ty),
                vis: vis_of(&f.vis),
                is_default,
            });
        }
    }

    EntityModel {
        name: s.ident.to_string(),
        vis: vis_of(&s.vis),
        id_type,
        event_enum,
        snapshot_type,
        fields,
        nested,
        created_by: None,
        hydration: BTreeMap::new(),
        commands: BTreeMap::new(),
        factories: BTreeMap::new(),
        guards: BTreeMap::new(),
        queries: BTreeMap::new(),
        contracts: Vec::new(),
    }
}

fn extract_event_enum(e: &syn::ItemEnum) -> EventEnumModel {
    let mut id_type = None;
    for attr in &e.attrs {
        if attr.path().is_ident("es_event") {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("id") {
                    if let Ok(val) = meta.value()
                        && let Ok(lit) = val.parse::<syn::LitStr>()
                    {
                        id_type = Some(lit.value());
                    }
                }
                Ok(())
            });
        }
    }

    let mut variants = Vec::new();
    for v in &e.variants {
        let fields = match &v.fields {
            syn::Fields::Named(named) => named
                .named
                .iter()
                .map(|f| ParamModel {
                    name: f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default(),
                    ty: compact_tokens(&f.ty),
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
        variants.push(EventVariantModel {
            name: v.ident.to_string(),
            fields,
        });
    }

    EventEnumModel {
        name: e.ident.to_string(),
        vis: vis_of(&e.vis),
        id_type,
        variants,
    }
}

fn extract_repo_struct(
    file: &ParsedFile<'_>,
    s: &syn::ItemStruct,
    out: &mut FileFacts,
) -> Option<RepoModel> {
    let mut entity = None;
    let mut id_type = None;
    let mut tbl_prefix = None;
    let mut in_op_only = false;
    let mut forgettable = false;
    let mut post_persist_hook = None;
    let mut columns = Vec::new();

    for attr in &s.attrs {
        if !attr.path().is_ident("es_repo") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            let key = meta
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();
            match key.as_str() {
                "entity" => {
                    if let Ok(v) = meta.value()
                        && let Ok(lit) = v.parse::<syn::LitStr>()
                    {
                        entity = Some(lit.value());
                    }
                }
                "id" => {
                    if let Ok(v) = meta.value()
                        && let Ok(lit) = v.parse::<syn::LitStr>()
                    {
                        id_type = Some(lit.value());
                    }
                }
                "tbl_prefix" => {
                    if let Ok(v) = meta.value()
                        && let Ok(lit) = v.parse::<syn::LitStr>()
                    {
                        tbl_prefix = Some(lit.value());
                    }
                }
                "post_persist_hook" => {
                    if let Ok(v) = meta.value()
                        && let Ok(lit) = v.parse::<syn::LitStr>()
                    {
                        post_persist_hook = Some(lit.value());
                    }
                }
                "in_op_only" => {
                    in_op_only = true;
                }
                "forgettable" => {
                    forgettable = true;
                }
                "columns" => {
                    let _ = meta.parse_nested_meta(|col_meta| {
                        let col_name = col_meta
                            .path
                            .get_ident()
                            .map(|i| i.to_string())
                            .unwrap_or_default();
                        let mut col = RepoColumnModel {
                            name: col_name,
                            ty: None,
                            scope: None,
                            find_by: false,
                            immutable: false,
                        };
                        let _ = col_meta.parse_nested_meta(|opt| {
                            let ok = opt
                                .path
                                .get_ident()
                                .map(|i| i.to_string())
                                .unwrap_or_default();
                            match ok.as_str() {
                                "ty" => {
                                    if let Ok(v) = opt.value()
                                        && let Ok(lit) = v.parse::<syn::LitStr>()
                                    {
                                        col.ty = Some(lit.value());
                                    }
                                }
                                "find_by" => col.find_by = true,
                                "scope" => {
                                    let mut variant = String::from("scoped");
                                    let _ = opt.parse_nested_meta(|sm| {
                                        if sm.path.is_ident("variant")
                                            && let Ok(v) = sm.value()
                                            && let Ok(lit) = v.parse::<syn::LitStr>()
                                        {
                                            variant = lit.value();
                                        }
                                        Ok(())
                                    });
                                    col.scope = Some(variant);
                                }
                                "update" => {
                                    let _ = opt.parse_nested_meta(|um| {
                                        if um.path.is_ident("persist")
                                            && let Ok(v) = um.value()
                                            && let Ok(lit) = v.parse::<syn::LitBool>()
                                            && !lit.value
                                        {
                                            col.immutable = true;
                                        }
                                        Ok(())
                                    });
                                }
                                _ => {
                                    if opt.input.peek(syn::Token![=]) {
                                        let _ = opt.value().and_then(|v| v.parse::<syn::Expr>());
                                    } else if opt.input.peek(syn::token::Paren) {
                                        let _ = opt.parse_nested_meta(|_| Ok(()));
                                    }
                                }
                            }
                            Ok(())
                        });
                        columns.push(col);
                        Ok(())
                    });
                }
                "err" | "delete" | "persist_event_context" | "nested" | "tbl" | "events_tbl" => {
                    if meta.input.peek(syn::Token![=]) {
                        let _ = meta.value().and_then(|v| v.parse::<syn::Expr>());
                    } else if meta.input.peek(syn::token::Paren) {
                        let _ = meta.parse_nested_meta(|_| Ok(()));
                    }
                }
                other => {
                    out.warnings.push(ParserWarning {
                        hook: "es-entity".to_string(),
                        crate_name: file.crate_name.clone(),
                        message: format!(
                            "unrecognized #[es_repo] attribute `{other}` on `{}`",
                            s.ident
                        ),
                        file: Some(file.rel_path.clone()),
                    });
                    if meta.input.peek(syn::Token![=]) {
                        let _ = meta.value().and_then(|v| v.parse::<syn::Expr>());
                    } else if meta.input.peek(syn::token::Paren) {
                        let _ = meta.parse_nested_meta(|_| Ok(()));
                    }
                }
            }
            Ok(())
        });
    }

    Some(RepoModel {
        name: s.ident.to_string(),
        vis: vis_of(&s.vis),
        entity: entity.unwrap_or_else(|| s.ident.to_string().trim_end_matches("Repo").to_string()),
        id_type,
        tbl_prefix,
        in_op_only,
        forgettable,
        post_persist_hook,
        columns,
    })
}

fn extract_bon_start_fn_fields(s: &syn::ItemStruct) -> Vec<String> {
    let mut out = Vec::new();
    if let syn::Fields::Named(named) = &s.fields {
        for f in &named.named {
            let is_start = f.attrs.iter().any(|a| {
                a.path().is_ident("builder") && compact_tokens(&a.meta).contains("start_fn")
            });
            if is_start && let Some(id) = &f.ident {
                out.push(id.to_string());
            }
        }
    }
    out
}

fn extract_entity_inherent_impl(
    file: &ParsedFile<'_>,
    struct_name: &str,
    event_enum: Option<&str>,
    imp: &syn::ItemImpl,
) -> EntityImplFragment {
    let mut frag = EntityImplFragment {
        struct_name: struct_name.to_string(),
        commands: Vec::new(),
        factories: Vec::new(),
        guards: Vec::new(),
        queries: Vec::new(),
    };

    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) {
            continue;
        }
        let Some(recv) = receiver_kind(&func.sig) else {
            continue;
        };
        let fn_name = func.sig.ident.to_string();
        let ret = fn_return_type(&func.sig);
        let loc = span_loc(&file.rel_path, func);
        let contracts = extract_creusot_attrs(&fn_name, &func.attrs);

        let mut body_inspector = BodyInspector::new(event_enum);
        body_inspector.visit_block(&func.block);

        let model = EntityMethodModel {
            name: fn_name.clone(),
            vis: vis_of(&func.vis),
            params: fn_params(&func.sig),
            return_type: ret.clone(),
            idempotent_if: body_inspector.idempotent_if,
            guards: body_inspector.guards,
            emitted_events: body_inspector.emitted_events,
            mutated_fields: body_inspector.mutated_fields,
            contracts,
        };

        match recv {
            ReceiverKind::RefMut => {
                frag.commands.push((fn_name, model, loc));
            }
            ReceiverKind::Ref => {
                if fn_name.starts_with("assert_") && ret.starts_with("Result<") {
                    frag.guards.push((fn_name, model, loc));
                } else if ret.starts_with("Result<New")
                    || (ret.starts_with("Result<") && fn_name.starts_with("new_"))
                {
                    frag.factories.push((fn_name, model, loc));
                } else if !ret.starts_with("Result<") {
                    frag.queries.push((fn_name, model, loc));
                } else {
                    frag.guards.push((fn_name, model, loc));
                }
            }
            ReceiverKind::Value => {}
        }
    }

    frag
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
                expr: truncate(&txt, 400),
            });
        }
    }
    contracts
}

struct BodyInspector<'a> {
    event_enum: Option<&'a str>,
    condition_stack: Vec<String>,
    idempotent_if: Vec<String>,
    guards: Vec<GuardRule>,
    emitted_events: Vec<EmittedEvent>,
    mutated_fields: BTreeSet<String>,
}

impl<'a> BodyInspector<'a> {
    fn new(event_enum: Option<&'a str>) -> Self {
        Self {
            event_enum,
            condition_stack: Vec::new(),
            idempotent_if: Vec::new(),
            guards: Vec::new(),
            emitted_events: Vec::new(),
            mutated_fields: BTreeSet::new(),
        }
    }

    fn current_condition(&self) -> Option<String> {
        if self.condition_stack.is_empty() {
            None
        } else {
            Some(truncate(&self.condition_stack.join(" && "), 400))
        }
    }

    fn push_event(&mut self, variant: String) {
        let cond = self.current_condition();
        if !self
            .emitted_events
            .iter()
            .any(|e| e.variant == variant && e.condition == cond)
        {
            self.emitted_events.push(EmittedEvent {
                variant,
                condition: cond,
            });
        }
    }
}

impl<'ast> Visit<'ast> for BodyInspector<'_> {
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if node
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "idempotency_guard")
        {
            let txt = compact_tokens(&node.tokens);
            if let Some(idx) = txt.find("already_applied:") {
                let pat = txt[idx + "already_applied:".len()..].trim();
                let cleaned = pat.split(',').next().unwrap_or(pat).trim().to_string();
                if !cleaned.is_empty() {
                    self.idempotent_if.push(truncate(&cleaned, 400));
                }
            }
        }
        syn::visit::visit_macro(self, node);
    }

    fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
        let cond = truncate(&compact_tokens(&node.cond), 400);
        if let Some(rej) = block_immediate_err(&node.then_branch) {
            self.guards.push(GuardRule {
                condition: cond.clone(),
                rejection: rej,
            });
        }
        if block_returns_already_applied(&node.then_branch) {
            self.idempotent_if.push(format!("when {cond}"));
        }

        self.condition_stack.push(cond);
        self.visit_block(&node.then_branch);
        self.condition_stack.pop();

        if let Some((_, else_expr)) = &node.else_branch {
            self.visit_expr(else_expr);
        }
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let Some(init) = &node.init {
            if let Some((_, diverge)) = &init.diverge {
                let pat_cond = format!(
                    "!(let {} = {})",
                    truncate(&compact_tokens(&node.pat), 120),
                    truncate(&compact_tokens(&init.expr), 280)
                );
                if let Some(rej) = is_err_return_expr(diverge) {
                    self.guards.push(GuardRule {
                        condition: pat_cond,
                        rejection: rej,
                    });
                } else if expr_returns_already_applied(diverge) {
                    self.idempotent_if.push(pat_cond);
                }
            }
        }
        syn::visit::visit_local(self, node);
    }

    fn visit_expr_match(&mut self, node: &'ast syn::ExprMatch) {
        let scrutinee = truncate(&compact_tokens(&node.expr), 160);
        for arm in &node.arms {
            let pat = truncate(&compact_tokens(&arm.pat), 160);
            let arm_cond = match &arm.guard {
                Some((_, g)) => format!(
                    "{scrutinee} matches {pat} if {}",
                    truncate(&compact_tokens(g), 240)
                ),
                None => format!("{scrutinee} matches {pat}"),
            };
            if let Some(rej) = is_err_return_expr(&arm.body).or_else(|| unwrap_err_call(&arm.body))
            {
                self.guards.push(GuardRule {
                    condition: arm_cond.clone(),
                    rejection: rej,
                });
            }
            self.condition_stack.push(arm_cond);
            self.visit_expr(&arm.body);
            self.condition_stack.pop();
        }
    }

    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        if let Some(ev_name) = self.event_enum
            && node.path.segments.len() >= 2
        {
            let n = node.path.segments.len();
            if node.path.segments[n - 2].ident == ev_name {
                self.push_event(node.path.segments[n - 1].ident.to_string());
            }
        }
        syn::visit::visit_expr_struct(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let Some(ev_name) = self.event_enum
            && let syn::Expr::Path(p) = &*node.func
            && p.path.segments.len() >= 2
        {
            let n = p.path.segments.len();
            if p.path.segments[n - 2].ident == ev_name {
                self.push_event(p.path.segments[n - 1].ident.to_string());
            }
        }
        syn::visit::visit_expr_call(self, node);
    }

    fn visit_expr_assign(&mut self, node: &'ast syn::ExprAssign) {
        if let syn::Expr::Field(f) = &*node.left
            && matches!(&*f.base, syn::Expr::Path(p) if p.path.is_ident("self"))
            && let syn::Member::Named(id) = &f.member
        {
            self.mutated_fields.insert(id.to_string());
        }
        syn::visit::visit_expr_assign(self, node);
    }
}

fn block_immediate_err(block: &syn::Block) -> Option<String> {
    for stmt in &block.stmts {
        if let syn::Stmt::Expr(e, _) = stmt
            && let Some(rej) = is_err_return_expr(e)
        {
            return Some(rej);
        }
    }
    None
}

fn block_returns_already_applied(block: &syn::Block) -> bool {
    let txt = compact_tokens(block);
    txt.contains("AlreadyApplied") || txt.contains("DidNotExecute")
}

fn expr_returns_already_applied(expr: &syn::Expr) -> bool {
    let txt = compact_tokens(expr);
    txt.contains("AlreadyApplied") || txt.contains("DidNotExecute")
}

fn extract_hydration(imp: &syn::ItemImpl) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    struct HydrateVisitor<'a>(&'a mut BTreeMap<String, BTreeSet<String>>);
    impl<'ast> Visit<'ast> for HydrateVisitor<'_> {
        fn visit_arm(&mut self, arm: &'ast syn::Arm) {
            if let Some(variant) = pat_variant_name(&arm.pat) {
                let mut fields = BTreeSet::new();
                collect_builder_calls(&arm.body, &mut fields);
                if !fields.is_empty() {
                    self.0.entry(variant).or_default().extend(fields);
                }
            }
            syn::visit::visit_arm(self, arm);
        }
    }
    HydrateVisitor(&mut map).visit_item_impl(imp);
    map
}

fn pat_variant_name(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Struct(s) => s.path.segments.last().map(|seg| seg.ident.to_string()),
        syn::Pat::TupleStruct(ts) => ts.path.segments.last().map(|seg| seg.ident.to_string()),
        syn::Pat::Path(p) => p.path.segments.last().map(|seg| seg.ident.to_string()),
        _ => None,
    }
}

fn collect_builder_calls(expr: &syn::Expr, out: &mut BTreeSet<String>) {
    struct BuilderVisitor<'a>(&'a mut BTreeSet<String>);
    impl<'ast> Visit<'ast> for BuilderVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            let m = node.method.to_string();
            if !matches!(
                m.as_str(),
                "clone" | "to_owned" | "into" | "unwrap" | "expect" | "build" | "iter_all" | "push"
            ) && receiver_starts_with_builder(&node.receiver)
            {
                self.0.insert(m);
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }
    BuilderVisitor(out).visit_expr(expr);
}

fn receiver_starts_with_builder(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Path(p) => p.path.is_ident("builder"),
        syn::Expr::MethodCall(mc) => receiver_starts_with_builder(&mc.receiver),
        _ => false,
    }
}

fn extract_initial_events(imp: &syn::ItemImpl, event_enum: Option<&str>) -> Vec<String> {
    let mut events = Vec::new();
    struct InitVisitor<'a> {
        ev: Option<&'a str>,
        out: Vec<String>,
    }
    impl<'ast> Visit<'ast> for InitVisitor<'_> {
        fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
            if node.path.segments.len() >= 2 {
                let n = node.path.segments.len();
                let ty_seg = node.path.segments[n - 2].ident.to_string();
                if self.ev.is_none_or(|e| e == ty_seg) && ty_seg.ends_with("Event") {
                    let v = node.path.segments[n - 1].ident.to_string();
                    if !self.out.contains(&v) {
                        self.out.push(v);
                    }
                }
            }
            syn::visit::visit_expr_struct(self, node);
        }
    }
    let mut v = InitVisitor {
        ev: event_enum,
        out: Vec::new(),
    };
    v.visit_item_impl(imp);
    events.extend(v.out);
    events
}
