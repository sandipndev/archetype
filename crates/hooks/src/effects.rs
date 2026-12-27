use std::collections::BTreeMap;

use archetype_ir::{
    EffectAuthz, EffectHostKind, EffectIo, EffectPause, EffectStageKind, SourceLoc, Visibility,
};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, is_cfg_test, is_fault_return_type, result_err_type, span_loc, type_last_ident,
    vis_of,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct EffectHook;

#[derive(Debug, Clone)]
pub struct StageMarkerFact {
    pub start_line: usize,
    pub kind: EffectStageKind,
    pub authz: Vec<EffectAuthz>,
}

#[derive(Debug, Clone)]
pub struct EffectImplFact {
    pub struct_name: String,
    pub vis: Visibility,
    pub loc: SourceLoc,
    pub effect_name: Option<String>,
    pub io: EffectIo,
    pub pause: EffectPause,
    pub inherits: Option<String>,
    pub args: Option<String>,
    pub args_ident: Option<String>,
    pub args_inner_ident: Option<String>,
    pub done: Option<String>,
    pub rejection: Option<String>,
    pub scope_bounds: Vec<String>,
    pub stage_markers: Vec<StageMarkerFact>,
    pub loose_authz: Vec<(usize, EffectAuthz)>,
    pub wakes: Vec<(usize, String)>,
    pub sub_effects: Vec<(usize, String)>,
    pub run_flow: Vec<archetype_ir::FlowStmt>,
    pub consts: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct SpawnerImplFact {
    pub spawner_struct: String,
    pub target_effect: Option<String>,
    pub on_spawn: Vec<archetype_ir::FlowStmt>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct SweepImplFact {
    pub struct_name: String,
    pub vis: Visibility,
    pub loc: SourceLoc,
    pub effect_name: Option<String>,
    pub args: Option<String>,
    pub item: Option<String>,
    pub shard: Option<String>,
    pub authz: Vec<EffectAuthz>,
}

#[derive(Debug, Clone)]
pub struct JobArgsFact {
    pub args_struct: String,
    pub queue: Option<String>,
    pub key: Option<String>,
    pub dedup_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HostRegFact {
    pub host_kind: EffectHostKind,
    pub effect_struct: String,
    pub sweep_struct: Option<String>,
    pub max_concurrent: Option<String>,
    pub fn_name: String,
    pub file_stem: String,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct HandleFieldFact {
    pub owner_struct: String,
    pub field_name: String,
    pub handle_kind: String, // "job" | "sync" | "inbox" | "sweep" | "batch" | "keyed_sub"
    pub inner_type: String,
    pub qualifier: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HandleTypeAliasFact {
    pub alias_name: String,
    pub handle_kind: String,
    pub inner_type: String,
    pub qualifier: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FieldEffectBindingFact {
    pub owner_struct: String,
    pub field_name: String,
    pub effect_struct: String,
}

#[derive(Debug, Clone)]
pub struct FieldCallBindingFact {
    pub owner_struct: String,
    pub field_name: String,
    pub callee_mod: Option<String>,
    pub callee_fn: String,
}

#[derive(Debug, Clone)]
pub struct TriggerImplFact {
    pub trigger_struct: String,
    pub trigger_kind: String, // "outbox" | "ephemeral" | "keyed"
    pub subscriber: Option<String>,
    pub args_ident: Option<String>,
    pub ephemeral_event: Option<String>,
    pub events: Vec<String>,
    pub flow: Vec<archetype_ir::FlowStmt>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct TriggerRegFact {
    pub trigger_struct: String,
    pub target_effect: Option<String>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct PhaseDefFact {
    pub owner_struct: Option<String>,
    pub fn_name: String,
    pub phase_name: String,
    pub blocking: bool,
    pub handle_chain: Vec<String>, // e.g. ["self", "ledger_rollup_gate"] or ["self", "account_surface", "catch_up"]
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct PlanPhaseRaw {
    pub var_name: String,
    pub phase_name: Option<String>,
    pub args_ident: Option<String>,
    pub after_vars: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PlanBuilderFact {
    pub plan_name: String,
    pub fn_name: String,
    pub param_vars: Vec<String>,
    pub phases: Vec<PlanPhaseRaw>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct PlanCallFact {
    pub fn_name: String,
    pub arg_methods: Vec<String>, // e.g. ["refresh_exchange_rates_phase", "capture_closing_rates_phase", ...]
}

impl Hook for EffectHook {
    fn id(&self) -> &'static str {
        "effects"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.rel_path.contains("/test_helpers/") || file.rel_path.contains("test_helpers.rs") {
            return;
        }
        // 1. Collect file-level string/Actor constants, handle type aliases, and struct visibilities
        let mut str_consts: BTreeMap<String, String> = BTreeMap::new();
        let mut struct_vis: BTreeMap<String, Visibility> = BTreeMap::new();
        let mut local_handle_aliases: BTreeMap<String, (&'static str, String, Option<String>)> =
            BTreeMap::new();

        for item in &file.ast.items {
            match item {
                syn::Item::Const(c) if !is_cfg_test(&c.attrs) => {
                    let cname = c.ident.to_string();
                    if let Some(val) = extract_const_str(&c.expr, &str_consts) {
                        str_consts.insert(cname.clone(), val.clone());
                        out.str_consts.push((cname, val));
                    }
                }
                syn::Item::Type(t) if !is_cfg_test(&t.attrs) => {
                    if let Some((hkind, inner, qual)) = extract_effect_handle_field(&t.ty) {
                        let aname = t.ident.to_string();
                        local_handle_aliases
                            .insert(aname.clone(), (hkind, inner.clone(), qual.clone()));
                        out.effect_handle_aliases.push(HandleTypeAliasFact {
                            alias_name: aname,
                            handle_kind: hkind.to_string(),
                            inner_type: inner,
                            qualifier: qual,
                        });
                    }
                }
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    let sname = s.ident.to_string();
                    struct_vis.insert(sname.clone(), vis_of(&s.vis));
                    if let syn::Fields::Named(named) = &s.fields {
                        for f in &named.named {
                            let Some(ident) = &f.ident else {
                                continue;
                            };
                            if let Some((hkind, inner, qual)) = extract_effect_handle_field(&f.ty) {
                                out.effect_handle_fields.push(HandleFieldFact {
                                    owner_struct: sname.clone(),
                                    field_name: ident.to_string(),
                                    handle_kind: hkind.to_string(),
                                    inner_type: inner,
                                    qualifier: qual,
                                });
                            } else if let Some(tid) = type_last_ident(&f.ty)
                                && let Some((hkind, inner, qual)) = local_handle_aliases.get(&tid)
                            {
                                out.effect_handle_fields.push(HandleFieldFact {
                                    owner_struct: sname.clone(),
                                    field_name: ident.to_string(),
                                    handle_kind: (*hkind).to_string(),
                                    inner_type: inner.clone(),
                                    qualifier: qual.clone(),
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // Second pass for `const ACTOR: Actor = Actor::new(CONST_NAME);`
        for item in &file.ast.items {
            if let syn::Item::Const(c) = item
                && !is_cfg_test(&c.attrs)
            {
                let cname = c.ident.to_string();
                if !str_consts.contains_key(&cname)
                    && let Some(val) = extract_const_str(&c.expr, &str_consts)
                {
                    str_consts.insert(cname, val);
                }
            }
        }

        // 2. Extract impl Effect, impl Sweep, impl JobEffectArgs, impl EffectSpawner, and host registrations
        let file_consts = crate::flow_ir::extract_file_consts(&file.ast);
        for item in &file.ast.items {
            match item {
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) => {
                    if let Some((_, trait_path, _)) = &imp.trait_ {
                        let trait_name = trait_path
                            .segments
                            .last()
                            .map(|s| s.ident.to_string())
                            .unwrap_or_default();
                        let Some(self_ty) = type_last_ident(&imp.self_ty) else {
                            continue;
                        };
                        match trait_name.as_str() {
                            "Effect" => {
                                let vis = struct_vis
                                    .get(&self_ty)
                                    .copied()
                                    .unwrap_or(Visibility::Pub);
                                if let Some(fact) = extract_effect_impl(
                                    &file.rel_path,
                                    &self_ty,
                                    vis,
                                    imp,
                                    &str_consts,
                                    &file_consts,
                                ) {
                                    out.effect_impls.push(fact);
                                }
                            }
                            "EffectSpawner" => {
                                if let Some(sf) = extract_spawner_impl(
                                    &file.rel_path,
                                    &self_ty,
                                    imp,
                                    &file_consts,
                                ) {
                                    out.spawner_impls.push(sf);
                                }
                            }
                            "Sweep" => {
                                let vis = struct_vis
                                    .get(&self_ty)
                                    .copied()
                                    .unwrap_or(Visibility::Pub);
                                if let Some(fact) =
                                    extract_sweep_impl(&file.rel_path, &self_ty, vis, imp, &str_consts)
                                {
                                    out.sweep_impls.push(fact);
                                }
                            }
                            "JobEffectArgs" => {
                                out.job_args.push(extract_job_args(&self_ty, imp));
                            }
                            "OutboxTrigger" => {
                                out.trigger_impls.push(extract_trigger_impl(
                                    &file.rel_path,
                                    &self_ty,
                                    "outbox",
                                    imp,
                                    &str_consts,
                                    &file_consts,
                                ));
                            }
                            "EphemeralTrigger" => {
                                out.trigger_impls.push(extract_trigger_impl(
                                    &file.rel_path,
                                    &self_ty,
                                    "ephemeral",
                                    imp,
                                    &str_consts,
                                    &file_consts,
                                ));
                            }
                            "KeyedSubscription" => {
                                out.trigger_impls.push(extract_trigger_impl(
                                    &file.rel_path,
                                    &self_ty,
                                    "keyed",
                                    imp,
                                    &str_consts,
                                    &file_consts,
                                ));
                            }
                            _ => {}
                        }
                    }

                    let impl_owner = type_last_ident(&imp.self_ty);
                    // Scan impl method bodies for Host::new(...).register(...), triggers, and EodPhase defs
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(m) = it
                            && !is_cfg_test(&m.attrs)
                        {
                            let mut rv = HostRegVisitor {
                                rel_path: &file.rel_path,
                                str_consts: &str_consts,
                                host_vars: BTreeMap::new(),
                                effect_vars: BTreeMap::new(),
                                call_vars: BTreeMap::new(),
                                regs: Vec::new(),
                                trigger_regs: Vec::new(),
                                field_bindings: Vec::new(),
                                field_call_bindings: Vec::new(),
                                phase_defs: Vec::new(),
                                plan_calls: Vec::new(),
                                cur_owner: impl_owner.clone(),
                                cur_fn: m.sig.ident.to_string(),
                            };
                            rv.visit_block(&m.block);
                            out.host_regs.extend(rv.regs);
                            out.trigger_regs.extend(rv.trigger_regs);
                            out.field_effect_bindings.extend(rv.field_bindings);
                            out.field_call_bindings.extend(rv.field_call_bindings);
                            out.phase_defs.extend(rv.phase_defs);
                            out.plan_calls.extend(rv.plan_calls);
                        }
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    let mut rv = HostRegVisitor {
                        rel_path: &file.rel_path,
                        str_consts: &str_consts,
                        host_vars: BTreeMap::new(),
                        effect_vars: BTreeMap::new(),
                        call_vars: BTreeMap::new(),
                        regs: Vec::new(),
                        trigger_regs: Vec::new(),
                        field_bindings: Vec::new(),
                        field_call_bindings: Vec::new(),
                        phase_defs: Vec::new(),
                        plan_calls: Vec::new(),
                        cur_owner: None,
                        cur_fn: f.sig.ident.to_string(),
                    };
                    rv.visit_block(&f.block);
                    out.host_regs.extend(rv.regs);
                    out.trigger_regs.extend(rv.trigger_regs);
                    out.field_effect_bindings.extend(rv.field_bindings);
                    out.field_call_bindings.extend(rv.field_call_bindings);
                    out.phase_defs.extend(rv.phase_defs);
                    out.plan_calls.extend(rv.plan_calls);

                    if let Some(plan) = extract_plan_builder(&file.rel_path, f, &str_consts) {
                        out.plan_builders.push(plan);
                    }
                }
                _ => {}
            }
        }
    }
}

fn extract_const_str(expr: &syn::Expr, known: &BTreeMap<String, String>) -> Option<String> {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => Some(s.value()),
        syn::Expr::Path(p) => {
            let id = p.path.segments.last()?.ident.to_string();
            known.get(&id).cloned()
        }
        syn::Expr::Call(c) => {
            // Actor::new(NAME) or similar 1-arg wrapper
            if c.args.len() == 1 {
                extract_const_str(&c.args[0], known)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn extract_effect_handle_field(ty: &syn::Type) -> Option<(&'static str, String, Option<String>)> {
    match ty {
        syn::Type::Reference(r) => extract_effect_handle_field(&r.elem),
        syn::Type::Paren(p) => extract_effect_handle_field(&p.elem),
        syn::Type::Group(g) => extract_effect_handle_field(&g.elem),
        syn::Type::Path(p) => {
            let seg = p.path.segments.last()?;
            let name = seg.ident.to_string();
            if matches!(name.as_str(), "Arc" | "Box" | "Option")
                && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg {
                        return extract_effect_handle_field(inner);
                    }
                }
            }
            let hkind = match name.as_str() {
                "JobEffect" => "job",
                "SynchronousEffect" => "sync",
                "InboxEffect" => "inbox",
                "SweepEffect" => "sweep",
                "BatchEffect" => "batch",
                "KeyedSubscriptions" => "keyed_sub",
                _ => return None,
            };
            if let syn::PathArguments::AngleBracketed(ab) = &seg.arguments {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg
                        && let Some(id) = type_last_ident(inner)
                    {
                        let qual = type_penultimate_ident(inner);
                        return Some((hkind, id, qual));
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn type_penultimate_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => type_penultimate_ident(&r.elem),
        syn::Type::Paren(p) => type_penultimate_ident(&p.elem),
        syn::Type::Group(g) => type_penultimate_ident(&g.elem),
        syn::Type::Path(p) if p.path.segments.len() >= 2 => {
            let prev = p.path.segments[p.path.segments.len() - 2].ident.to_string();
            if matches!(prev.as_str(), "crate" | "super" | "self") {
                None
            } else {
                Some(prev)
            }
        }
        _ => None,
    }
}

fn extract_effect_impl(
    rel_path: &str,
    struct_name: &str,
    vis: Visibility,
    imp: &syn::ItemImpl,
    str_consts: &BTreeMap<String, String>,
    file_consts: &BTreeMap<String, String>,
) -> Option<EffectImplFact> {
    let mut effect_name = None;
    let mut io = EffectIo::DbOnly;
    let mut pause = EffectPause::NeverPauses;
    let mut inherits = None;
    let mut args = None;
    let mut args_ident = None;
    let mut args_inner_ident = None;
    let mut done = None;
    let mut rejection = None;
    let mut run_fn: Option<&syn::ImplItemFn> = None;

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "NAME" => {
                effect_name = extract_const_str(&c.expr, str_consts)
                    .or_else(|| Some(compact_tokens(&c.expr)));
            }
            syn::ImplItem::Type(t) => {
                let tname = t.ident.to_string();
                let ty_str = compact_tokens(&t.ty);
                match tname.as_str() {
                    "Capabilities" => {
                        if ty_str.contains("WithIo") {
                            io = EffectIo::WithIo;
                        }
                        if ty_str.contains("MayPause") {
                            pause = EffectPause::MayPause;
                        }
                        if let Some(pos) = ty_str.find("Inherits<") {
                            let rest = &ty_str[pos + "Inherits<".len()..];
                            inherits = Some(extract_balanced_generic(rest));
                        }
                    }
                    "Args" => {
                        args_ident = type_last_ident(&t.ty);
                        args_inner_ident = extract_first_type_arg_ident(&t.ty);
                        args = Some(ty_str);
                    }
                    "Done" => {
                        done = Some(ty_str);
                    }
                    "Error" => {
                        rejection = extract_effect_rejection(&ty_str);
                    }
                    _ => {}
                }
            }
            syn::ImplItem::Fn(m) if m.sig.ident == "run" => {
                run_fn = Some(m);
            }
            _ => {}
        }
    }

    let scope_bounds = extract_scope_bounds(&imp.generics);
    let mut stage_markers = Vec::new();
    let mut loose_authz = Vec::new();
    let mut wakes = Vec::new();
    let mut sub_effects = Vec::new();

    let mut run_flow = Vec::new();
    if let Some(rf) = run_fn {
        let mut rv = RunBodyVisitor {
            str_consts,
            stage_markers: Vec::new(),
            loose_authz: Vec::new(),
            wakes: Vec::new(),
            sub_effects: Vec::new(),
        };
        rv.visit_block(&rf.block);
        stage_markers = rv.stage_markers;
        loose_authz = rv.loose_authz;
        wakes = rv.wakes;
        sub_effects = rv.sub_effects;
        run_flow = crate::flow_ir::lower_block(&rf.block, rejection.is_none(), file_consts);
    }

    let consts: Vec<(String, String)> = file_consts
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "NAME" | "SUBSCRIBER" | "ACTOR"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    Some(EffectImplFact {
        struct_name: struct_name.to_string(),
        vis,
        loc: span_loc(rel_path, imp),
        effect_name,
        io,
        pause,
        inherits,
        args,
        args_ident,
        args_inner_ident,
        done,
        rejection,
        scope_bounds,
        stage_markers,
        loose_authz,
        wakes,
        sub_effects,
        run_flow,
        consts,
    })
}

fn extract_spawner_impl(
    rel_path: &str,
    struct_name: &str,
    imp: &syn::ItemImpl,
    file_consts: &BTreeMap<String, String>,
) -> Option<SpawnerImplFact> {
    let mut on_spawn = Vec::new();
    let mut target_effect = None;
    for item in &imp.items {
        if let syn::ImplItem::Fn(m) = item
            && matches!(m.sig.ident.to_string().as_str(), "spawn_in_op" | "spawn")
        {
            on_spawn = crate::flow_ir::lower_block(&m.block, true, file_consts);
            // Try to infer target effect name from struct name or spawn call
            let body_s = compact_tokens(&m.block);
            if let Some(pos) = body_s.find("Args {") {
                let prefix = &body_s[..pos];
                if let Some(ident) = prefix.split(|c: char| !c.is_alphanumeric() && c != '_').last()
                    && !ident.is_empty()
                {
                    target_effect = Some(ident.to_string());
                }
            }
        }
    }
    if on_spawn.is_empty() {
        return None;
    }
    Some(SpawnerImplFact {
        spawner_struct: struct_name.to_string(),
        target_effect,
        on_spawn,
        loc: span_loc(rel_path, imp),
    })
}

fn extract_sweep_impl(
    rel_path: &str,
    struct_name: &str,
    vis: Visibility,
    imp: &syn::ItemImpl,
    str_consts: &BTreeMap<String, String>,
) -> Option<SweepImplFact> {
    let mut effect_name = None;
    let mut args = None;
    let mut item_ty = None;
    let mut shard_ty = None;
    let mut authz = Vec::new();

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "NAME" => {
                effect_name = extract_const_str(&c.expr, str_consts)
                    .or_else(|| Some(compact_tokens(&c.expr)));
            }
            syn::ImplItem::Type(t) => match t.ident.to_string().as_str() {
                "Args" => args = Some(compact_tokens(&t.ty)),
                "Item" => item_ty = Some(compact_tokens(&t.ty)),
                "Shard" => shard_ty = Some(compact_tokens(&t.ty)),
                _ => {}
            },
            syn::ImplItem::Fn(m) => {
                let mut av = AuthzOnlyVisitor {
                    str_consts,
                    authz: Vec::new(),
                };
                av.visit_block(&m.block);
                for a in av.authz {
                    if !authz.contains(&a) {
                        authz.push(a);
                    }
                }
            }
            _ => {}
        }
    }

    Some(SweepImplFact {
        struct_name: struct_name.to_string(),
        vis,
        loc: span_loc(rel_path, imp),
        effect_name,
        args,
        item: item_ty,
        shard: shard_ty,
        authz,
    })
}

fn extract_job_args(args_struct: &str, imp: &syn::ItemImpl) -> JobArgsFact {
    let mut queue = None;
    let mut key = None;
    let mut dedup_key = None;
    for item in &imp.items {
        let syn::ImplItem::Fn(m) = item else {
            continue;
        };
        let summary = summarize_job_arg_body(&m.block);
        match m.sig.ident.to_string().as_str() {
            "queue" => queue = summary,
            "key" => key = summary,
            "dedup_key" => dedup_key = summary,
            _ => {}
        }
    }
    JobArgsFact {
        args_struct: args_struct.to_string(),
        queue,
        key,
        dedup_key,
    }
}

fn summarize_job_arg_body(block: &syn::Block) -> Option<String> {
    let raw = compact_tokens(block);
    let inner = raw.trim().trim_start_matches('{').trim_end_matches('}').trim();
    if inner == "None" || inner.is_empty() {
        return None;
    }
    // Extract concise field names or string literals like `self.payout_id` or `"payments"`
    let mut cleaned = inner
        .replace("Some(", "")
        .replace("EffectKey::from(", "")
        .replace(".to_string()", "")
        .replace(".into()", "")
        .replace("self.", "");
    while cleaned.ends_with(')') && cleaned.matches('(').count() < cleaned.matches(')').count() {
        cleaned.pop();
    }
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        None
    } else if cleaned.len() > 60 {
        Some(format!("{}...", &cleaned[..57]))
    } else {
        Some(cleaned)
    }
}

fn extract_balanced_generic(s: &str) -> String {
    let mut depth = 1usize;
    let mut end = s.len();
    for (i, ch) in s.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    s[..end].trim().to_string()
}

fn extract_effect_rejection(err_ty: &str) -> Option<String> {
    let trimmed = err_ty.trim().trim_end_matches(',').trim();
    if trimmed.is_empty() || is_fault_return_type(&format!("Result<(), {trimmed}>")) {
        return None;
    }
    // If it's a Result-style error already, check base
    let _ = result_err_type(trimmed);
    // Unwrap UseCaseFail<R> / Fail<R, ...> / *Fail<R> / WithDenied<...>
    let inner = if let Some(pos) = trimmed.find("WithDenied<") {
        extract_balanced_generic(&trimmed[pos + "WithDenied<".len()..])
    } else {
        trimmed.to_string()
    };
    if let Some(open) = inner.find('<') {
        let head = inner[..open].trim();
        let last = head.rsplit("::").next().unwrap_or(head).trim();
        if last == "Fail" || last.ends_with("Fail") {
            let arg_body = extract_balanced_generic(&inner[open + 1..]);
            let mut depth = 0usize;
            let mut first = arg_body.as_str();
            for (i, ch) in arg_body.char_indices() {
                match ch {
                    '<' | '(' | '[' => depth += 1,
                    '>' | ')' | ']' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => {
                        first = arg_body[..i].trim();
                        break;
                    }
                    _ => {}
                }
            }
            let first = first.trim();
            if first.is_empty() || first == "Infallible" || first == "!" {
                return None;
            }
            return Some(first.to_string());
        }
    }
    let last = inner.rsplit("::").next().unwrap_or(&inner).trim();
    let base = last.split('<').next().unwrap_or(last).trim();
    if base.ends_with("Fault")
        || base == "Fatal"
        || base == "HostFault"
        || base == "UseCaseFault"
        || base == "Infallible"
    {
        return None;
    }
    Some(inner)
}

fn extract_scope_bounds(generics: &syn::Generics) -> Vec<String> {
    let mut out = Vec::new();
    let Some(wc) = &generics.where_clause else {
        return out;
    };
    for pred in &wc.predicates {
        let syn::WherePredicate::Type(tp) = pred else {
            continue;
        };
        let bounded = compact_tokens(&tp.bounded_ty);
        if !bounded.contains("ScopeOf") {
            continue;
        }
        for bound in &tp.bounds {
            let b = compact_tokens(bound);
            if b.starts_with("Into<")
                || b.starts_with("TryInto<")
                || b.contains("::Into<")
                || b.contains("::TryInto<")
            {
                let clean = if let Some(lt) = b.find('<') {
                    let head = &b[..lt];
                    let tail = &b[lt..];
                    let short_head = head.rsplit("::").next().unwrap_or(head);
                    format!("{short_head}{tail}")
                } else {
                    b
                };
                if !out.contains(&clean) {
                    out.push(clean);
                }
            }
        }
    }
    out
}

struct RunBodyVisitor<'a> {
    str_consts: &'a BTreeMap<String, String>,
    stage_markers: Vec<StageMarkerFact>,
    loose_authz: Vec<(usize, EffectAuthz)>,
    wakes: Vec<(usize, String)>,
    sub_effects: Vec<(usize, String)>,
}

impl<'ast> Visit<'ast> for RunBodyVisitor<'_> {
    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        let m = mc.method.to_string();
        let line = mc.method.span().start().line;

        match m.as_str() {
            "begin_transactional" | "begin_nested_transactional" | "into_transactional" => {
                let mut av = AuthzOnlyVisitor {
                    str_consts: self.str_consts,
                    authz: Vec::new(),
                };
                for arg in &mc.args {
                    av.visit_expr(arg);
                }
                self.stage_markers.push(StageMarkerFact {
                    start_line: line,
                    kind: EffectStageKind::Tx,
                    authz: av.authz,
                });
                // Continue visiting receiver (in case chained), skip args we already scanned for authz
                self.visit_expr(&mc.receiver);
                return;
            }
            "begin_io" | "begin_nested_io" | "into_io" => {
                let mut av = AuthzOnlyVisitor {
                    str_consts: self.str_consts,
                    authz: Vec::new(),
                };
                for arg in &mc.args {
                    av.visit_expr(arg);
                }
                self.stage_markers.push(StageMarkerFact {
                    start_line: line,
                    kind: EffectStageKind::Io,
                    authz: av.authz,
                });
                self.visit_expr(&mc.receiver);
                return;
            }
            "wait" | "pause_until" | "pause_for" => {
                let desc = if m == "wait" {
                    let raw = mc
                        .args
                        .first()
                        .map(compact_tokens)
                        .unwrap_or_else(|| "on()".to_string());
                    raw.strip_prefix("Wake::")
                        .or_else(|| raw.rsplit_once("::Wake::").map(|(_, r)| r))
                        .unwrap_or(&raw)
                        .to_string()
                } else {
                    format!(
                        "{m}({})",
                        mc.args.first().map(compact_tokens).unwrap_or_default()
                    )
                };
                let short = if desc.len() > 64 {
                    format!("{}...", &desc[..61])
                } else {
                    desc
                };
                self.wakes.push((line, short));
            }
            "call" => {
                if let Some(first_arg) = mc.args.first()
                    && let Some(eff) = extract_ctor_struct_name(first_arg)
                {
                    self.sub_effects.push((line, eff));
                }
            }
            _ => {
                if let Some(a) = parse_authz_method_call(mc, self.str_consts) {
                    self.loose_authz.push((line, a));
                }
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

struct AuthzOnlyVisitor<'a> {
    str_consts: &'a BTreeMap<String, String>,
    authz: Vec<EffectAuthz>,
}

impl<'ast> Visit<'ast> for AuthzOnlyVisitor<'_> {
    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        if let Some(a) = parse_authz_method_call(mc, self.str_consts)
            && !self.authz.contains(&a)
        {
            self.authz.push(a);
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn parse_authz_method_call(
    mc: &syn::ExprMethodCall,
    str_consts: &BTreeMap<String, String>,
) -> Option<EffectAuthz> {
    let m = mc.method.to_string();
    let args: Vec<&syn::Expr> = mc.args.iter().collect();
    match m.as_str() {
        "mint_write_with" => {
            // (op, sub, object, action)
            let obj = args.get(2).map(|e| clean_authz_expr(e));
            let act = args.get(3).map(|e| clean_authz_expr(e));
            Some(EffectAuthz {
                kind: "mint_write".to_string(),
                object: obj,
                action: act,
                actor: None,
            })
        }
        "mint_write" => {
            // (sub, object, action)
            let obj = args.get(1).map(|e| clean_authz_expr(e));
            let act = args.get(2).map(|e| clean_authz_expr(e));
            Some(EffectAuthz {
                kind: "mint_write".to_string(),
                object: obj,
                action: act,
                actor: None,
            })
        }
        "mint_io" | "mint_io_with" => {
            let (oi, ai) = if args.len() >= 4 { (2, 3) } else { (1, 2) };
            let obj = args.get(oi).map(|e| clean_authz_expr(e));
            let act = args.get(ai).map(|e| clean_authz_expr(e));
            Some(EffectAuthz {
                kind: "mint_io".to_string(),
                object: obj,
                action: act,
                actor: None,
            })
        }
        "mint_read" | "mint_read_with" => {
            let (oi, ai) = if args.len() >= 4 { (2, 3) } else { (1, 2) };
            let obj = args.get(oi).map(|e| clean_authz_expr(e));
            let act = args.get(ai).map(|e| clean_authz_expr(e));
            Some(EffectAuthz {
                kind: "mint_read".to_string(),
                object: obj,
                action: act,
                actor: None,
            })
        }
        "mint_write_with_for_system" | "mint_write_for_system" | "mint_write_for_system_with" => {
            // (op, actor) or (actor)
            let actor_expr = args.last()?;
            let actor = extract_const_str(actor_expr, str_consts)
                .unwrap_or_else(|| compact_tokens(actor_expr));
            Some(EffectAuthz {
                kind: "system_write".to_string(),
                object: None,
                action: None,
                actor: Some(actor),
            })
        }
        "mint_io_for_system" | "mint_io_for_integration" => {
            let actor_expr = args.last()?;
            let actor = extract_const_str(actor_expr, str_consts)
                .unwrap_or_else(|| compact_tokens(actor_expr));
            Some(EffectAuthz {
                kind: "system_io".to_string(),
                object: None,
                action: None,
                actor: Some(actor),
            })
        }
        "mint_read_for_system" => {
            let actor_expr = args.last()?;
            let actor = extract_const_str(actor_expr, str_consts)
                .unwrap_or_else(|| compact_tokens(actor_expr));
            Some(EffectAuthz {
                kind: "system_read".to_string(),
                object: None,
                action: None,
                actor: Some(actor),
            })
        }
        "check" | "secondary_check" if args.len() == 2 => {
            let obj = clean_authz_expr(args[0]);
            let act = clean_authz_expr(args[1]);
            // Heuristic: only record IAM checks whose args look like Object/Action enums
            if obj.contains("::") || act.contains("::") {
                Some(EffectAuthz {
                    kind: "check".to_string(),
                    object: Some(obj),
                    action: Some(act),
                    actor: None,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn clean_authz_expr(expr: &syn::Expr) -> String {
    match expr {
        syn::Expr::Call(c) => {
            // e.g. AltCreditObject::credit_facility_proposal(args.id) -> AltCreditObject::credit_facility_proposal
            let f = compact_tokens(&c.func);
            if f.contains("::") {
                f
            } else {
                compact_tokens(expr)
            }
        }
        _ => compact_tokens(expr),
    }
}

struct HostRegVisitor<'a> {
    rel_path: &'a str,
    str_consts: &'a BTreeMap<String, String>,
    host_vars: BTreeMap<String, EffectHostKind>,
    effect_vars: BTreeMap<String, String>,
    call_vars: BTreeMap<String, (Option<String>, String)>,
    regs: Vec<HostRegFact>,
    trigger_regs: Vec<TriggerRegFact>,
    field_bindings: Vec<FieldEffectBindingFact>,
    field_call_bindings: Vec<FieldCallBindingFact>,
    phase_defs: Vec<PhaseDefFact>,
    plan_calls: Vec<PlanCallFact>,
    cur_owner: Option<String>,
    cur_fn: String,
}

impl<'ast> Visit<'ast> for HostRegVisitor<'_> {
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init
            && let Some(var) = pat_ident(&local.pat)
        {
            if let Some(hk) = detect_host_ctor(&init.expr) {
                self.host_vars.insert(var.clone(), hk);
            }
            if let Some(eff) = detect_registered_effect_name(&init.expr, &self.host_vars) {
                self.effect_vars.insert(var, eff);
            } else if let Some((cmod, cfn)) = detect_call_origin(&init.expr) {
                self.call_vars.insert(var, (cmod, cfn));
            }
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_struct(&mut self, es: &'ast syn::ExprStruct) {
        if let Some(raw_owner) = es.path.segments.last().map(|s| s.ident.to_string()) {
            let owner = if raw_owner == "Self" {
                self.cur_owner.clone().unwrap_or(raw_owner)
            } else {
                raw_owner
            };
            for f in &es.fields {
                if let syn::Member::Named(fname) = &f.member {
                    if let Some(var) = extract_var_ident(&f.expr) {
                        if let Some(eff) = self.effect_vars.get(&var) {
                            self.field_bindings.push(FieldEffectBindingFact {
                                owner_struct: owner.clone(),
                                field_name: fname.to_string(),
                                effect_struct: eff.clone(),
                            });
                        } else if let Some((cmod, cfn)) = self.call_vars.get(&var) {
                            self.field_call_bindings.push(FieldCallBindingFact {
                                owner_struct: owner.clone(),
                                field_name: fname.to_string(),
                                callee_mod: cmod.clone(),
                                callee_fn: cfn.clone(),
                            });
                        }
                    } else if let Some(eff) =
                        detect_registered_effect_name(&f.expr, &self.host_vars)
                    {
                        self.field_bindings.push(FieldEffectBindingFact {
                            owner_struct: owner.clone(),
                            field_name: fname.to_string(),
                            effect_struct: eff,
                        });
                    } else if let Some((cmod, cfn)) = detect_call_origin(&f.expr) {
                        self.field_call_bindings.push(FieldCallBindingFact {
                            owner_struct: owner.clone(),
                            field_name: fname.to_string(),
                            callee_mod: cmod,
                            callee_fn: cfn,
                        });
                    }
                }
            }
        }
        syn::visit::visit_expr_struct(self, es);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*call.func {
            let fn_name = p
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            let prev = if p.path.segments.len() >= 2 {
                Some(p.path.segments[p.path.segments.len() - 2].ident.to_string())
            } else {
                None
            };

            // EodPhase::blocking("name", handle) / EodPhase::non_blocking("name", handle)
            if prev.as_deref() == Some("EodPhase")
                && matches!(fn_name.as_str(), "blocking" | "non_blocking")
                && call.args.len() >= 2
            {
                let pname = extract_const_str(&call.args[0], self.str_consts)
                    .unwrap_or_else(|| compact_tokens(&call.args[0]).trim_matches('"').to_string());
                let chain = extract_ident_chain(&call.args[1]);
                self.phase_defs.push(PhaseDefFact {
                    owner_struct: self.cur_owner.clone(),
                    fn_name: self.cur_fn.clone(),
                    phase_name: pname,
                    blocking: fn_name == "blocking",
                    handle_chain: chain,
                    loc: span_loc(self.rel_path, call),
                });
            }

            // build_eod_plan(core_price.refresh_exchange_rates_phase(), ...)
            if fn_name == "build_eod_plan" && !call.args.is_empty() {
                let mut methods = Vec::new();
                for arg in &call.args {
                    if let syn::Expr::MethodCall(mc) = arg {
                        methods.push(mc.method.to_string());
                    } else {
                        methods.push(compact_tokens(arg));
                    }
                }
                self.plan_calls.push(PlanCallFact {
                    fn_name,
                    arg_methods: methods,
                });
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        let mname = mc.method.to_string();

        // OutboxTriggers / EphemeralTriggers: .register(Trigger, &handle) or .with(Trigger, &handle)
        if matches!(mname.as_str(), "register" | "with")
            && is_trigger_builder_receiver(&mc.receiver)
            && mc.args.len() >= 2
            && let Some(trig) = extract_ctor_struct_name(&mc.args[0])
        {
            let target_effect = extract_var_ident(&mc.args[1])
                .and_then(|v| self.effect_vars.get(&v).cloned())
                .or_else(|| extract_ctor_struct_name(&mc.args[1]));
            self.trigger_regs.push(TriggerRegFact {
                trigger_struct: trig,
                target_effect,
                loc: span_loc(self.rel_path, mc),
            });
        }

        if mname == "register"
            && let Some(hk) = detect_host_receiver(&mc.receiver, &self.host_vars)
            && let Some(first) = mc.args.first()
            && let Some(eff_name) = extract_ctor_struct_name(first)
        {
            let sweep_struct = if hk == EffectHostKind::Sweep {
                mc.args.iter().nth(1).and_then(extract_ctor_struct_name)
            } else {
                None
            };
            let max_concurrent = mc
                .args
                .iter()
                .skip(1)
                .find_map(extract_max_concurrent);
            self.regs.push(HostRegFact {
                host_kind: hk,
                effect_struct: eff_name.clone(),
                sweep_struct,
                max_concurrent,
                fn_name: self.cur_fn.clone(),
                file_stem: file_stem_of(self.rel_path),
                loc: span_loc(self.rel_path, mc),
            });

            // SubscriptionHost / EphemeralSubscriptionHost: .register(Effect, Trigger, ...)
            if matches!(
                hk,
                EffectHostKind::Subscription | EffectHostKind::KeyedSubscription
            ) {
                if let Some(trig) = mc.args.iter().nth(1).and_then(extract_ctor_struct_name) {
                    self.trigger_regs.push(TriggerRegFact {
                        trigger_struct: trig,
                        target_effect: Some(eff_name.clone()),
                        loc: span_loc(self.rel_path, mc),
                    });
                } else if let Some(tf) = &mc.turbofish {
                    // KeyedSubscriptionHost::register::<Effect, Sub>(...)
                    let mut types = tf.args.iter().filter_map(|a| match a {
                        syn::GenericArgument::Type(t) => type_last_ident(t),
                        _ => None,
                    });
                    let _ = types.next();
                    if let Some(trig) = types.next() {
                        self.trigger_regs.push(TriggerRegFact {
                            trigger_struct: trig,
                            target_effect: Some(eff_name),
                            loc: span_loc(self.rel_path, mc),
                        });
                    }
                }
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn extract_first_type_arg_ident(ty: &syn::Type) -> Option<String> {
    if let syn::Type::Path(p) = ty
        && let Some(seg) = p.path.segments.last()
        && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
    {
        for arg in &ab.args {
            if let syn::GenericArgument::Type(inner) = arg {
                return type_last_ident(inner);
            }
        }
    }
    None
}

fn extract_var_ident(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => extract_var_ident(&r.expr),
        syn::Expr::Paren(p) => extract_var_ident(&p.expr),
        syn::Expr::Path(p) => p.path.get_ident().map(|i| i.to_string()),
        syn::Expr::MethodCall(mc) if mc.method == "clone" => extract_var_ident(&mc.receiver),
        _ => None,
    }
}

fn extract_ident_chain(expr: &syn::Expr) -> Vec<String> {
    match expr {
        syn::Expr::Reference(r) => extract_ident_chain(&r.expr),
        syn::Expr::Paren(p) => extract_ident_chain(&p.expr),
        syn::Expr::Path(p) => p
            .path
            .segments
            .last()
            .map(|s| vec![s.ident.to_string()])
            .unwrap_or_default(),
        syn::Expr::Field(f) => {
            let mut v = extract_ident_chain(&f.base);
            if let syn::Member::Named(id) = &f.member {
                v.push(id.to_string());
            }
            v
        }
        syn::Expr::MethodCall(mc) => {
            let mut v = extract_ident_chain(&mc.receiver);
            let m = mc.method.to_string();
            if m != "clone" {
                v.push(m);
            }
            v
        }
        _ => Vec::new(),
    }
}

fn file_stem_of(rel_path: &str) -> String {
    std::path::Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

fn detect_registered_effect_name(
    expr: &syn::Expr,
    host_vars: &BTreeMap<String, EffectHostKind>,
) -> Option<String> {
    match expr {
        syn::Expr::Await(a) => detect_registered_effect_name(&a.base, host_vars),
        syn::Expr::Try(t) => detect_registered_effect_name(&t.expr, host_vars),
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            if m == "register" {
                if detect_host_receiver(&mc.receiver, host_vars).is_some() {
                    return mc.args.first().and_then(extract_ctor_struct_name);
                }
            } else if m.starts_with("register_") && m.ends_with("_sweep") {
                for arg in mc.args.iter().skip(1) {
                    if let Some(ctor) = extract_ctor_struct_name(arg) {
                        return Some(ctor);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn detect_call_origin(expr: &syn::Expr) -> Option<(Option<String>, String)> {
    match expr {
        syn::Expr::Await(a) => detect_call_origin(&a.base),
        syn::Expr::Try(t) => detect_call_origin(&t.expr),
        syn::Expr::Reference(r) => detect_call_origin(&r.expr),
        syn::Expr::Paren(p) => detect_call_origin(&p.expr),
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            if m == "clone" {
                return detect_call_origin(&mc.receiver);
            }
            Some((None, m))
        }
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func {
                let fn_name = p.path.segments.last()?.ident.to_string();
                let mod_name = if p.path.segments.len() >= 2 {
                    let prev = p.path.segments[p.path.segments.len() - 2].ident.to_string();
                    if matches!(prev.as_str(), "crate" | "super" | "self" | "effects") {
                        None
                    } else {
                        Some(prev)
                    }
                } else {
                    None
                };
                return Some((mod_name, fn_name));
            }
            None
        }
        _ => None,
    }
}

fn is_trigger_builder_receiver(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
            {
                let ty = p.path.segments[p.path.segments.len() - 2]
                    .ident
                    .to_string();
                return matches!(ty.as_str(), "OutboxTriggers" | "EphemeralTriggers");
            }
            false
        }
        syn::Expr::MethodCall(mc) => {
            matches!(
                mc.method.to_string().as_str(),
                "group" | "with" | "with_batch_window" | "with_max_batch_size"
            ) || is_trigger_builder_receiver(&mc.receiver)
        }
        syn::Expr::Reference(r) => is_trigger_builder_receiver(&r.expr),
        syn::Expr::Paren(p) => is_trigger_builder_receiver(&p.expr),
        syn::Expr::Path(p) => p
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident.to_string().contains("trigger")),
        _ => false,
    }
}

fn extract_trigger_impl(
    rel_path: &str,
    struct_name: &str,
    trigger_kind: &str,
    imp: &syn::ItemImpl,
    str_consts: &BTreeMap<String, String>,
    file_consts: &BTreeMap<String, String>,
) -> TriggerImplFact {
    let mut subscriber = None;
    let mut args_ident = None;
    let mut ephemeral_event = None;
    let mut events = Vec::new();
    let mut flow = Vec::new();

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "SUBSCRIBER" => {
                subscriber = extract_const_str(&c.expr, str_consts)
                    .or_else(|| Some(compact_tokens(&c.expr)));
            }
            syn::ImplItem::Type(t) => match t.ident.to_string().as_str() {
                "Args" => {
                    args_ident = extract_first_type_arg_ident(&t.ty)
                        .filter(|_| {
                            type_last_ident(&t.ty)
                                .is_some_and(|x| matches!(x.as_str(), "Vec" | "Batch" | "Option"))
                        })
                        .or_else(|| type_last_ident(&t.ty));
                }
                "Event" => {
                    ephemeral_event = Some(compact_tokens(&t.ty));
                }
                _ => {}
            },
            syn::ImplItem::Fn(m)
                if matches!(m.sig.ident.to_string().as_str(), "from_event" | "wake_keys_for_event") =>
            {
                let mut ev = TriggerEventVisitor::default();
                ev.visit_block(&m.block);
                for e in ev.events {
                    if !events.contains(&e) {
                        events.push(e);
                    }
                }
                if events.is_empty() {
                    for en in ev.as_event_enums {
                        let wildcard = format!("{en}::*");
                        if !events.contains(&wildcard) {
                            events.push(wildcard);
                        }
                    }
                }
                flow = crate::flow_ir::lower_block(&m.block, false, file_consts);
            }
            _ => {}
        }
    }

    if events.is_empty()
        && let Some(ep) = &ephemeral_event
    {
        events.push(ep.clone());
    }

    TriggerImplFact {
        trigger_struct: struct_name.to_string(),
        trigger_kind: trigger_kind.to_string(),
        subscriber,
        args_ident,
        ephemeral_event,
        events,
        flow,
        loc: span_loc(rel_path, imp),
    }
}

#[derive(Default)]
struct TriggerEventVisitor {
    as_event_enums: Vec<String>,
    events: Vec<String>,
}

impl<'ast> Visit<'ast> for TriggerEventVisitor {
    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if is_noop_trigger_expr(&arm.body) {
            return;
        }
        syn::visit::visit_arm(self, arm);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        if mc.method == "as_event"
            && let Some(tf) = &mc.turbofish
        {
            for arg in &tf.args {
                if let syn::GenericArgument::Type(ty) = arg
                    && let Some(id) = type_last_ident(ty)
                    && !self.as_event_enums.contains(&id)
                {
                    self.as_event_enums.push(id);
                }
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }

    fn visit_pat_tuple_struct(&mut self, p: &'ast syn::PatTupleStruct) {
        self.record_event_path(&p.path);
        syn::visit::visit_pat_tuple_struct(self, p);
    }

    fn visit_pat_struct(&mut self, p: &'ast syn::PatStruct) {
        self.record_event_path(&p.path);
        syn::visit::visit_pat_struct(self, p);
    }

    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        self.record_event_path(&p.path);
        syn::visit::visit_expr_path(self, p);
    }
}

impl TriggerEventVisitor {
    fn record_event_path(&mut self, path: &syn::Path) {
        if path.segments.len() >= 2 {
            let enum_seg = path.segments[path.segments.len() - 2].ident.to_string();
            let var_seg = path.segments[path.segments.len() - 1].ident.to_string();
            let is_variant = var_seg.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if is_variant
                && (enum_seg.ends_with("Event") || self.as_event_enums.contains(&enum_seg))
            {
                let full = format!("{enum_seg}::{var_seg}");
                if !self.events.contains(&full) {
                    self.events.push(full);
                }
            }
        }
    }
}

fn is_noop_trigger_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Block(b) => {
            if b.block.stmts.len() == 1 {
                match &b.block.stmts[0] {
                    syn::Stmt::Expr(e, _) => is_noop_trigger_expr(e),
                    _ => false,
                }
            } else {
                false
            }
        }
        syn::Expr::Return(r) => r.expr.as_deref().is_some_and(is_noop_trigger_expr),
        syn::Expr::Paren(p) => is_noop_trigger_expr(&p.expr),
        syn::Expr::Path(p) => p.path.segments.last().is_some_and(|s| s.ident == "None"),
        syn::Expr::Call(c) => {
            let txt = compact_tokens(c);
            matches!(txt.as_str(), "Ok(None)" | "Vec::new()" | "None")
        }
        syn::Expr::Macro(m) => {
            let txt = compact_tokens(m);
            txt == "vec![]" || txt == "vec! []"
        }
        _ => false,
    }
}

fn extract_plan_builder(
    rel_path: &str,
    f: &syn::ItemFn,
    str_consts: &BTreeMap<String, String>,
) -> Option<PlanBuilderFact> {
    let fn_name = f.sig.ident.to_string();
    let ret_str = compact_tokens(&f.sig.output);
    let plan_name = if ret_str.contains("EodPhases") {
        "EodPlan"
    } else if ret_str.contains("PiiErasurePlan") {
        "PiiErasurePlan"
    } else {
        return None;
    };

    let mut param_vars = Vec::new();
    for input in &f.sig.inputs {
        if let syn::FnArg::Typed(pt) = input
            && compact_tokens(&pt.ty).contains("EodPhase")
            && let Some(v) = pat_ident(&pt.pat)
        {
            param_vars.push(v);
        }
    }

    let mut phases_by_var: BTreeMap<String, PlanPhaseRaw> = BTreeMap::new();
    for pv in &param_vars {
        phases_by_var.insert(
            pv.clone(),
            PlanPhaseRaw {
                var_name: pv.clone(),
                phase_name: None,
                args_ident: None,
                after_vars: Vec::new(),
            },
        );
    }

    let mut ordered_vars: Vec<String> = Vec::new();
    for stmt in &f.block.stmts {
        if let syn::Stmt::Local(local) = stmt
            && let Some(init) = &local.init
            && let Some(var) = pat_ident(&local.pat)
        {
            // Check PiiErasurePhase::new("name", ..., |...| Args::...) with optional .after(&dep)
            if let Some((pname, args_id, afters)) = parse_phase_init_expr(&init.expr, str_consts) {
                let entry = phases_by_var.entry(var.clone()).or_insert_with(|| PlanPhaseRaw {
                    var_name: var.clone(),
                    phase_name: None,
                    args_ident: None,
                    after_vars: Vec::new(),
                });
                if let Some(pn) = pname {
                    entry.phase_name = Some(pn);
                }
                if let Some(ai) = args_id {
                    entry.args_ident = Some(ai);
                }
                for a in afters {
                    if !entry.after_vars.contains(&a) {
                        entry.after_vars.push(a);
                    }
                }
                if !ordered_vars.contains(&var) {
                    ordered_vars.push(var);
                }
            }
        }
    }

    if !param_vars.is_empty() {
        ordered_vars = param_vars.clone();
    }

    let phases: Vec<PlanPhaseRaw> = ordered_vars
        .iter()
        .filter_map(|v| phases_by_var.get(v).cloned())
        .collect();
    if phases.is_empty() {
        return None;
    }

    Some(PlanBuilderFact {
        plan_name: plan_name.to_string(),
        fn_name,
        param_vars,
        phases,
        loc: span_loc(rel_path, f),
    })
}

fn parse_phase_init_expr(
    expr: &syn::Expr,
    str_consts: &BTreeMap<String, String>,
) -> Option<(Option<String>, Option<String>, Vec<String>)> {
    match expr {
        syn::Expr::MethodCall(mc) if mc.method == "after" => {
            let mut afters = Vec::new();
            for arg in &mc.args {
                collect_ref_vars(arg, &mut afters);
            }
            let (pname, args_id, mut inner_afters) =
                parse_phase_init_expr(&mc.receiver, str_consts).unwrap_or((None, None, Vec::new()));
            inner_afters.extend(afters);
            Some((pname, args_id, inner_afters))
        }
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
                && p.path.segments[p.path.segments.len() - 2].ident == "PiiErasurePhase"
                && p.path.segments.last()?.ident == "new"
                && c.args.len() >= 3
            {
                let pname = extract_const_str(&c.args[0], str_consts)
                    .unwrap_or_else(|| compact_tokens(&c.args[0]).trim_matches('"').to_string());
                let args_id = extract_args_ident_from_expr(&c.args[2]);
                return Some((Some(pname), args_id, Vec::new()));
            }
            None
        }
        _ => None,
    }
}

fn collect_ref_vars(expr: &syn::Expr, out: &mut Vec<String>) {
    match expr {
        syn::Expr::Array(arr) => {
            for e in &arr.elems {
                collect_ref_vars(e, out);
            }
        }
        syn::Expr::Reference(r) => collect_ref_vars(&r.expr, out),
        syn::Expr::Path(p) => {
            if let Some(id) = p.path.get_ident() {
                out.push(id.to_string());
            }
        }
        _ => {}
    }
}

fn extract_args_ident_from_expr(expr: &syn::Expr) -> Option<String> {
    let txt = compact_tokens(expr);
    // e.g. `|target| ForgetPartyArgs::from(target.party_ref)` or `EraseDocumentsArgs::from`
    for tok in txt.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if tok.ends_with("Args") {
            return Some(tok.to_string());
        }
    }
    None
}

fn pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(pi) => Some(pi.ident.to_string()),
        syn::Pat::Type(pt) => pat_ident(&pt.pat),
        _ => None,
    }
}

fn host_kind_from_ident(name: &str) -> Option<EffectHostKind> {
    match name {
        "SynchronousHost" => Some(EffectHostKind::Synchronous),
        "JobHost" => Some(EffectHostKind::Job),
        "SweepHost" => Some(EffectHostKind::Sweep),
        "SubscriptionHost" | "EphemeralSubscriptionHost" => Some(EffectHostKind::Subscription),
        "KeyedSubscriptionHost" => Some(EffectHostKind::KeyedSubscription),
        "InboxHost" => Some(EffectHostKind::Inbox),
        "ResidentHost" => Some(EffectHostKind::Resident),
        "IsolatedBatchHost" | "BisectingBatchHost" | "SharedBatchHost" => {
            Some(EffectHostKind::Batch)
        }
        _ => None,
    }
}

fn detect_host_ctor(expr: &syn::Expr) -> Option<EffectHostKind> {
    match expr {
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
            {
                let ty = p.path.segments[p.path.segments.len() - 2]
                    .ident
                    .to_string();
                return host_kind_from_ident(&ty);
            }
            None
        }
        syn::Expr::MethodCall(mc) => detect_host_ctor(&mc.receiver),
        syn::Expr::Reference(r) => detect_host_ctor(&r.expr),
        syn::Expr::Paren(p) => detect_host_ctor(&p.expr),
        _ => None,
    }
}

fn detect_host_receiver(
    expr: &syn::Expr,
    host_vars: &BTreeMap<String, EffectHostKind>,
) -> Option<EffectHostKind> {
    if let Some(hk) = detect_host_ctor(expr) {
        return Some(hk);
    }
    match expr {
        syn::Expr::Path(p) => {
            let var = p.path.segments.last()?.ident.to_string();
            host_vars.get(&var).copied()
        }
        syn::Expr::Reference(r) => detect_host_receiver(&r.expr, host_vars),
        syn::Expr::Paren(p) => detect_host_receiver(&p.expr, host_vars),
        _ => None,
    }
}

fn extract_ctor_struct_name(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => extract_ctor_struct_name(&r.expr),
        syn::Expr::Paren(p) => extract_ctor_struct_name(&p.expr),
        syn::Expr::Struct(s) => s.path.segments.last().map(|seg| seg.ident.to_string()),
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
            {
                let prev = &p.path.segments[p.path.segments.len() - 2];
                return Some(prev.ident.to_string());
            }
            None
        }
        syn::Expr::Path(p) => {
            let id = p.path.segments.last()?.ident.to_string();
            if id.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                Some(id)
            } else {
                None
            }
        }
        syn::Expr::MethodCall(mc) => extract_ctor_struct_name(&mc.receiver),
        _ => None,
    }
}

fn extract_max_concurrent(expr: &syn::Expr) -> Option<String> {
    if let syn::Expr::Struct(s) = expr {
        for f in &s.fields {
            if let syn::Member::Named(id) = &f.member
                && id == "max_concurrent"
            {
                let v = compact_tokens(&f.expr);
                let clean = v
                    .strip_prefix("Some(")
                    .and_then(|r| r.strip_suffix(')'))
                    .unwrap_or(&v)
                    .trim();
                if clean != "None" && !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}
