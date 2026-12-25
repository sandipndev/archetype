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
    pub done: Option<String>,
    pub rejection: Option<String>,
    pub scope_bounds: Vec<String>,
    pub stage_markers: Vec<StageMarkerFact>,
    pub loose_authz: Vec<(usize, EffectAuthz)>,
    pub wakes: Vec<(usize, String)>,
    pub sub_effects: Vec<(usize, String)>,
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
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct HandleFieldFact {
    pub owner_struct: String,
    pub field_name: String,
    pub handle_kind: String, // "job" | "sync"
    pub inner_type: String,
}

impl Hook for EffectHook {
    fn id(&self) -> &'static str {
        "effects"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.rel_path.contains("/test_helpers/") || file.rel_path.contains("test_helpers.rs") {
            return;
        }
        // 1. Collect file-level string/Actor constants and struct visibilities
        let mut str_consts: BTreeMap<String, String> = BTreeMap::new();
        let mut struct_vis: BTreeMap<String, Visibility> = BTreeMap::new();

        for item in &file.ast.items {
            match item {
                syn::Item::Const(c) if !is_cfg_test(&c.attrs) => {
                    let cname = c.ident.to_string();
                    if let Some(val) = extract_const_str(&c.expr, &str_consts) {
                        str_consts.insert(cname, val);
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
                            if let Some((hkind, inner)) = extract_effect_handle_field(&f.ty) {
                                out.effect_handle_fields.push(HandleFieldFact {
                                    owner_struct: sname.clone(),
                                    field_name: ident.to_string(),
                                    handle_kind: hkind.to_string(),
                                    inner_type: inner,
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

        // 2. Extract impl Effect, impl Sweep, impl JobEffectArgs, and host registrations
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
                                if let Some(fact) =
                                    extract_effect_impl(&file.rel_path, &self_ty, vis, imp, &str_consts)
                                {
                                    out.effect_impls.push(fact);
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
                            _ => {}
                        }
                    }

                    // Scan impl method bodies for Host::new(...).register(...)
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(m) = it
                            && !is_cfg_test(&m.attrs)
                        {
                            let mut rv = HostRegVisitor {
                                rel_path: &file.rel_path,
                                host_vars: BTreeMap::new(),
                                regs: Vec::new(),
                            };
                            rv.visit_block(&m.block);
                            out.host_regs.extend(rv.regs);
                        }
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    let mut rv = HostRegVisitor {
                        rel_path: &file.rel_path,
                        host_vars: BTreeMap::new(),
                        regs: Vec::new(),
                    };
                    rv.visit_block(&f.block);
                    out.host_regs.extend(rv.regs);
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

fn extract_effect_handle_field(ty: &syn::Type) -> Option<(&'static str, String)> {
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
                _ => return None,
            };
            if let syn::PathArguments::AngleBracketed(ab) = &seg.arguments {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg
                        && let Some(id) = type_last_ident(inner)
                    {
                        return Some((hkind, id));
                    }
                }
            }
            None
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
) -> Option<EffectImplFact> {
    let mut effect_name = None;
    let mut io = EffectIo::DbOnly;
    let mut pause = EffectPause::NeverPauses;
    let mut inherits = None;
    let mut args = None;
    let mut args_ident = None;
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
    }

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
        done,
        rejection,
        scope_bounds,
        stage_markers,
        loose_authz,
        wakes,
        sub_effects,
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
    host_vars: BTreeMap<String, EffectHostKind>,
    regs: Vec<HostRegFact>,
}

impl<'ast> Visit<'ast> for HostRegVisitor<'_> {
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init
            && let Some(hk) = detect_host_ctor(&init.expr)
            && let Some(var) = pat_ident(&local.pat)
        {
            self.host_vars.insert(var, hk);
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        if mc.method == "register"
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
                effect_struct: eff_name,
                sweep_struct,
                max_concurrent,
                loc: span_loc(self.rel_path, mc),
            });
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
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
