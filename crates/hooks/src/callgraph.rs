use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::SourceLoc;
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

pub struct CallGraphHook;

#[derive(Debug, Clone)]
pub struct StructTypeFact {
    pub struct_name: String,
    pub fields: BTreeMap<String, String>,
    pub deref_target: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ReceiverBase {
    SelfRef,
    Var(String),
}

#[derive(Debug, Clone)]
pub enum ChainStep {
    Field(String),
    Method {
        name: String,
        turbofish: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct RawChain {
    pub base: ReceiverBase,
    pub steps: Vec<ChainStep>,
}

#[derive(Debug, Clone)]
pub enum RawCall {
    Chain(RawChain),
    AssocCall {
        type_name: String,
        method: String,
        turbofish: Vec<String>,
    },
    FreeCall {
        func: String,
        turbofish: Vec<String>,
    },
    EffectSpawn {
        effect_type: String,
    },
    ConstIdent(String),
}

#[derive(Debug, Clone)]
pub struct FnCallFact {
    pub node_id: String,
    pub owner_type: Option<String>,
    pub fn_name: String,
    pub return_type_ident: Option<String>,
    pub is_entry_point: bool,
    pub entry_kind: Option<String>,
    pub body_hash: u64,
    pub loc: SourceLoc,
    pub imports: BTreeMap<String, (String, String)>,
    pub param_types: BTreeMap<String, String>,
    pub local_type_hints: BTreeMap<String, String>,
    pub local_expr_bindings: Vec<(String, RawChain)>,
    pub calls: Vec<RawCall>,
}

impl Hook for CallGraphHook {
    fn id(&self) -> &'static str {
        "callgraph"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let mut imports: BTreeMap<String, (String, String)> = BTreeMap::new();
        for item in &file.ast.items {
            if let syn::Item::Use(u) = item
                && !is_cfg_test(&u.attrs)
            {
                collect_use_tree(&u.tree, &mut Vec::new(), &mut imports);
            }
        }

        let mut deref_targets: BTreeMap<String, String> = BTreeMap::new();

        for item in &file.ast.items {
            match item {
                syn::Item::Type(t) if !is_cfg_test(&t.attrs) => {
                    if let Some(target) = unwrap_core_type_ident(&t.ty) {
                        out.type_aliases.push((t.ident.to_string(), target));
                    }
                }
                syn::Item::Mod(m) if !is_cfg_test(&m.attrs) => {
                    if let Some((_, items)) = &m.content {
                        for sub in items {
                            if let syn::Item::Type(t) = sub
                                && !is_cfg_test(&t.attrs)
                                && let Some(target) = unwrap_core_type_ident(&t.ty)
                            {
                                out.type_aliases.push((t.ident.to_string(), target));
                            }
                        }
                    }
                }
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    let sname = s.ident.to_string();
                    let mut fields = BTreeMap::new();
                    let mut tuple_target = None;
                    match &s.fields {
                        syn::Fields::Named(named) => {
                            for f in &named.named {
                                if let Some(ident) = &f.ident
                                    && let Some(ty) = unwrap_core_type_ident(&f.ty)
                                {
                                    fields.insert(ident.to_string(), ty);
                                }
                            }
                        }
                        syn::Fields::Unnamed(unnamed) if unnamed.unnamed.len() == 1 => {
                            tuple_target = unwrap_core_type_ident(&unnamed.unnamed[0].ty);
                        }
                        _ => {}
                    }
                    out.struct_types.push(StructTypeFact {
                        struct_name: sname,
                        fields,
                        deref_target: tuple_target,
                    });
                }
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) => {
                    let Some(self_ty) = type_last_ident(&imp.self_ty) else {
                        continue;
                    };

                    if let Some((_, trait_path, _)) = &imp.trait_ {
                        let trait_name = trait_path
                            .segments
                            .last()
                            .map(|s| s.ident.to_string())
                            .unwrap_or_default();

                        if trait_name == "Deref" {
                            for it in &imp.items {
                                if let syn::ImplItem::Type(t) = it
                                    && t.ident == "Target"
                                    && let Some(target) = unwrap_core_type_ident(&t.ty)
                                {
                                    deref_targets.insert(self_ty.clone(), target);
                                }
                            }
                            continue;
                        }

                        if trait_name == "Effect" {
                            for it in &imp.items {
                                if let syn::ImplItem::Fn(m) = it
                                    && m.sig.ident == "run"
                                {
                                    let fact = extract_fn_fact(
                                        format!("effect:{}::{self_ty}", file.crate_name),
                                        Some(self_ty.clone()),
                                        "run".to_string(),
                                        &m.sig,
                                        &m.block,
                                        true,
                                        Some("effect".to_string()),
                                        span_loc(&file.rel_path, m),
                                        &imports,
                                    );
                                    out.fn_calls.push(fact);
                                }
                            }
                            continue;
                        }

                        if trait_name == "Sweep" {
                            for it in &imp.items {
                                if let syn::ImplItem::Fn(m) = it
                                    && matches!(m.sig.ident.to_string().as_str(), "shards" | "page")
                                {
                                    let mname = m.sig.ident.to_string();
                                    let fact = extract_fn_fact(
                                        format!("fn:{}::{self_ty}::{mname}", file.crate_name),
                                        Some(self_ty.clone()),
                                        mname,
                                        &m.sig,
                                        &m.block,
                                        false,
                                        None,
                                        span_loc(&file.rel_path, m),
                                        &imports,
                                    );
                                    out.fn_calls.push(fact);
                                }
                            }
                            continue;
                        }

                        // Skip standard boilerplate traits
                        if matches!(
                            trait_name.as_str(),
                            "Clone"
                                | "Debug"
                                | "Display"
                                | "Default"
                                | "PartialEq"
                                | "Eq"
                                | "Hash"
                                | "From"
                                | "TryFrom"
                                | "Into"
                                | "Serialize"
                                | "Deserialize"
                        ) {
                            continue;
                        }
                    }

                    let is_gql_object = imp.attrs.iter().any(|a| {
                        a.path()
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "Object" || s.ident == "Subscription")
                    });
                    let gql_kind = if is_gql_object {
                        if self_ty.contains("Mutation") {
                            Some("mutation")
                        } else if self_ty.contains("Subscription") {
                            Some("subscription")
                        } else if self_ty.contains("Query") {
                            Some("query")
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    for it in &imp.items {
                        let syn::ImplItem::Fn(m) = it else {
                            continue;
                        };
                        if is_cfg_test(&m.attrs) {
                            continue;
                        }
                        let mname = m.sig.ident.to_string();
                        let (node_id, is_entry, entry_kind) = if let Some(gk) = gql_kind {
                            (
                                format!("route:{}::{gk}::{mname}", file.crate_name),
                                true,
                                Some("route".to_string()),
                            )
                        } else {
                            (
                                format!("fn:{}::{self_ty}::{mname}", file.crate_name),
                                false,
                                None,
                            )
                        };
                        let fact = extract_fn_fact(
                            node_id,
                            Some(self_ty.clone()),
                            mname,
                            &m.sig,
                            &m.block,
                            is_entry,
                            entry_kind,
                            span_loc(&file.rel_path, m),
                            &imports,
                        );
                        out.fn_calls.push(fact);
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    let fname = f.sig.ident.to_string();
                    let fact = extract_fn_fact(
                        format!("fn:{}::{fname}", file.crate_name),
                        None,
                        fname,
                        &f.sig,
                        &f.block,
                        false,
                        None,
                        span_loc(&file.rel_path, f),
                        &imports,
                    );
                    out.fn_calls.push(fact);
                }
                _ => {}
            }
        }

        // Attach Deref targets to struct facts
        for (ty, target) in deref_targets {
            if let Some(st) = out.struct_types.iter_mut().find(|s| s.struct_name == ty) {
                st.deref_target = Some(target);
            } else {
                out.struct_types.push(StructTypeFact {
                    struct_name: ty,
                    fields: BTreeMap::new(),
                    deref_target: Some(target),
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_fn_fact(
    node_id: String,
    owner_type: Option<String>,
    fn_name: String,
    sig: &syn::Signature,
    block: &syn::Block,
    is_entry_point: bool,
    entry_kind: Option<String>,
    loc: SourceLoc,
    imports: &BTreeMap<String, (String, String)>,
) -> FnCallFact {
    let body_hash = fnv1a_64(&compact_tokens(block));
    let return_type_ident = match &sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => unwrap_core_type_ident(ty),
    };

    let mut param_types = BTreeMap::new();
    for input in &sig.inputs {
        if let syn::FnArg::Typed(pt) = input
            && let syn::Pat::Ident(pi) = &*pt.pat
            && let Some(ty) = unwrap_core_type_ident(&pt.ty)
        {
            param_types.insert(pi.ident.to_string(), ty);
        }
    }

    let mut visitor = BodyCallVisitor {
        local_type_hints: BTreeMap::new(),
        local_expr_bindings: Vec::new(),
        calls: Vec::new(),
        seen_consts: BTreeSet::new(),
    };
    visitor.visit_block(block);

    FnCallFact {
        node_id,
        owner_type,
        fn_name,
        return_type_ident,
        is_entry_point,
        entry_kind,
        body_hash,
        loc,
        imports: imports.clone(),
        param_types,
        local_type_hints: visitor.local_type_hints,
        local_expr_bindings: visitor.local_expr_bindings,
        calls: visitor.calls,
    }
}

struct BodyCallVisitor {
    local_type_hints: BTreeMap<String, String>,
    local_expr_bindings: Vec<(String, RawChain)>,
    calls: Vec<RawCall>,
    seen_consts: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for BodyCallVisitor {
    fn visit_local(&mut self, local: &'ast syn::Local) {
        // Handle `let (app, sub) = app_and_sub_from_ctx!(ctx);`
        if let Some(init) = &local.init
            && let syn::Expr::Macro(m) = &*init.expr
        {
            let mname = m
                .mac
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            if mname.contains("app_and_sub") || mname.contains("app_from_ctx") {
                self.local_type_hints
                    .insert("app".to_string(), "LanaApp".to_string());
            }
        }

        // Explicit type annotation: `let x: Type = ...;`
        if let syn::Pat::Type(pt) = &local.pat
            && let Some(var) = pat_ident(&pt.pat)
            && let Some(ty) = unwrap_core_type_ident(&pt.ty)
        {
            self.local_type_hints.insert(var, ty);
        }

        if let Some(init) = &local.init
            && let Some(var) = pat_ident(&local.pat)
        {
            if let Some(ty) = infer_direct_expr_type(&init.expr) {
                self.local_type_hints.entry(var.clone()).or_insert(ty);
            } else if let Some(chain) = extract_receiver_chain(&init.expr) {
                self.local_expr_bindings.push((var, chain));
            }
        }

        syn::visit::visit_local(self, local);
    }

    fn visit_expr_for_loop(&mut self, fl: &'ast syn::ExprForLoop) {
        if let Some(var) = pat_ident(&fl.pat) {
            if let Some(chain) = extract_receiver_chain(&fl.expr) {
                self.local_expr_bindings.push((var, chain));
            } else if let syn::Expr::Path(ep) = &*fl.expr
                && ep.path.segments.len() == 1
            {
                // `for basis in pending` — bind `basis` to the same element type as `pending`
                let src = ep.path.segments[0].ident.to_string();
                self.local_expr_bindings.push((
                    var,
                    RawChain {
                        base: ReceiverBase::Var(src),
                        steps: Vec::new(),
                    },
                ));
            }
        }
        syn::visit::visit_expr_for_loop(self, fl);
    }

    fn visit_expr_let(&mut self, el: &'ast syn::ExprLet) {
        if let Some(var) = pat_ident(&el.pat) {
            if let Some(ty) = infer_direct_expr_type(&el.expr) {
                self.local_type_hints.entry(var).or_insert(ty);
            } else if let Some(chain) = extract_receiver_chain(&el.expr) {
                self.local_expr_bindings.push((var, chain));
            }
        }
        syn::visit::visit_expr_let(self, el);
    }

    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        // Descend into GraphQL / guard helper macros whose arguments are normal Rust expressions
        let mname = mac
            .mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if matches!(
            mname.as_str(),
            "exec_mutation_rejected"
                | "maybe_fetch_one"
                | "list_with_cursor"
                | "list_with_combo_cursor"
                | "list_with_cursor_and_id"
                | "forward_connection"
        ) {
            if let Ok(exprs) = syn::parse::Parser::parse2(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
                mac.mac.tokens.clone(),
            ) {
                for expr in &exprs {
                    self.visit_expr(expr);
                }
            }
        }
        syn::visit::visit_expr_macro(self, mac);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        let method = mc.method.to_string();
        // Detect `caller.call(&SomeEffect::new(...), ...)` or `spawn::<SomeEffect>(...)`
        if matches!(
            method.as_str(),
            "call"
                | "execute"
                | "run"
                | "dispatch"
                | "spawn"
                | "spawn_in_op"
                | "spawn_all_in_op"
                | "enqueue"
                | "enqueue_job"
                | "schedule"
                | "run_effect"
        ) {
            for t in turbofish_type_idents(&mc.turbofish) {
                if looks_like_type_name(&t) {
                    self.calls.push(RawCall::EffectSpawn { effect_type: t });
                }
            }
            if let Some(first_arg) = mc.args.first()
                && let Some(eff_ty) = infer_direct_expr_type(first_arg)
            {
                self.calls.push(RawCall::EffectSpawn {
                    effect_type: eff_ty,
                });
            }
        }

        if let Some(chain) = extract_receiver_chain(&syn::Expr::MethodCall(mc.clone())) {
            self.calls.push(RawCall::Chain(chain));
        }

        // Visit arguments (and receiver if not simple chain, so nested calls in args are captured)
        for arg in &mc.args {
            self.visit_expr(arg);
        }
        self.visit_expr(&mc.receiver);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(ep) = &*call.func {
            let segs: Vec<&syn::PathSegment> = ep.path.segments.iter().collect();
            if segs.len() >= 2 {
                let owner = segs[segs.len() - 2].ident.to_string();
                let method_seg = segs[segs.len() - 1];
                let method = method_seg.ident.to_string();
                let turbofish = segment_type_idents(method_seg);
                if looks_like_type_name(&owner) {
                    self.calls.push(RawCall::AssocCall {
                        type_name: owner,
                        method,
                        turbofish,
                    });
                } else {
                    self.calls.push(RawCall::FreeCall {
                        func: method,
                        turbofish,
                    });
                }
            } else if let Some(seg) = segs.first() {
                let func = seg.ident.to_string();
                if !looks_like_type_name(&func) {
                    self.calls.push(RawCall::FreeCall {
                        func,
                        turbofish: segment_type_idents(seg),
                    });
                }
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_path(&mut self, ep: &'ast syn::ExprPath) {
        if let Some(last) = ep.path.segments.last() {
            let ident = last.ident.to_string();
            if ident.len() >= 4
                && ident
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && ident.contains('_')
                && self.seen_consts.insert(ident.clone())
            {
                self.calls.push(RawCall::ConstIdent(ident));
            }
        }
        syn::visit::visit_expr_path(self, ep);
    }

    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {
        // Don't descend into nested inline modules/tests inside functions
    }
}

fn pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(pi) => Some(pi.ident.to_string()),
        syn::Pat::Type(pt) => pat_ident(&pt.pat),
        syn::Pat::Reference(r) => pat_ident(&r.pat),
        syn::Pat::TupleStruct(ts) if ts.elems.len() == 1 => pat_ident(&ts.elems[0]),
        _ => None,
    }
}

fn infer_direct_expr_type(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => infer_direct_expr_type(&r.expr),
        syn::Expr::Paren(p) => infer_direct_expr_type(&p.expr),
        syn::Expr::Group(g) => infer_direct_expr_type(&g.expr),
        syn::Expr::Try(t) => infer_direct_expr_type(&t.expr),
        syn::Expr::Await(a) => infer_direct_expr_type(&a.base),
        syn::Expr::Struct(s) => s.path.segments.last().map(|seg| seg.ident.to_string()),
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(ep) = &*c.func {
                let segs: Vec<&syn::PathSegment> = ep.path.segments.iter().collect();
                if segs.len() >= 2 {
                    let owner = segs[segs.len() - 2].ident.to_string();
                    if looks_like_type_name(&owner) {
                        return Some(owner);
                    }
                } else if let Some(seg) = segs.first() {
                    let s = seg.ident.to_string();
                    if looks_like_type_name(&s) && !matches!(s.as_str(), "Some" | "Ok" | "Err") {
                        return Some(s);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_receiver_chain(expr: &syn::Expr) -> Option<RawChain> {
    let mut steps = Vec::new();
    let mut cur = expr;
    loop {
        match cur {
            syn::Expr::Try(t) => cur = &t.expr,
            syn::Expr::Await(a) => cur = &a.base,
            syn::Expr::Reference(r) => cur = &r.expr,
            syn::Expr::Paren(p) => cur = &p.expr,
            syn::Expr::Group(g) => cur = &g.expr,
            syn::Expr::MethodCall(mc) => {
                steps.push(ChainStep::Method {
                    name: mc.method.to_string(),
                    turbofish: turbofish_type_idents(&mc.turbofish),
                });
                cur = &mc.receiver;
            }
            syn::Expr::Field(f) => {
                if let syn::Member::Named(id) = &f.member {
                    steps.push(ChainStep::Field(id.to_string()));
                    cur = &f.base;
                } else {
                    return None;
                }
            }
            syn::Expr::Path(ep) => {
                if ep.path.segments.len() == 1 {
                    let ident = ep.path.segments[0].ident.to_string();
                    steps.reverse();
                    if steps.is_empty() {
                        return None;
                    }
                    let base = if ident == "self" {
                        ReceiverBase::SelfRef
                    } else {
                        ReceiverBase::Var(ident)
                    };
                    return Some(RawChain { base, steps });
                }
                return None;
            }
            _ => return None,
        }
    }
}

fn turbofish_type_idents(tf: &Option<syn::AngleBracketedGenericArguments>) -> Vec<String> {
    let Some(ab) = tf else {
        return Vec::new();
    };
    ab.args
        .iter()
        .filter_map(|arg| match arg {
            syn::GenericArgument::Type(t) => unwrap_core_type_ident(t),
            _ => None,
        })
        .collect()
}

fn segment_type_idents(seg: &syn::PathSegment) -> Vec<String> {
    match &seg.arguments {
        syn::PathArguments::AngleBracketed(ab) => ab
            .args
            .iter()
            .filter_map(|arg| match arg {
                syn::GenericArgument::Type(t) => unwrap_core_type_ident(t),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn unwrap_core_type_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => unwrap_core_type_ident(&r.elem),
        syn::Type::Paren(p) => unwrap_core_type_ident(&p.elem),
        syn::Type::Group(g) => unwrap_core_type_ident(&g.elem),
        syn::Type::Slice(s) => unwrap_core_type_ident(&s.elem),
        syn::Type::Tuple(t) => {
            for elem in &t.elems {
                if let Some(id) = unwrap_core_type_ident(elem) {
                    return Some(id);
                }
            }
            None
        }
        syn::Type::ImplTrait(it) => {
            // Unwrap `impl Iterator<Item = &PrincipalBasis>` or `impl IntoIterator<Item = T>`
            for bound in &it.bounds {
                if let syn::TypeParamBound::Trait(tb) = bound
                    && let Some(seg) = tb.path.segments.last()
                    && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
                {
                    for arg in &ab.args {
                        if let syn::GenericArgument::AssocType(at) = arg
                            && at.ident == "Item"
                            && let Some(id) = unwrap_core_type_ident(&at.ty)
                        {
                            return Some(id);
                        }
                    }
                }
            }
            None
        }
        syn::Type::Path(p) => {
            let seg = p.path.segments.last()?;
            let name = seg.ident.to_string();
            // Maps: unwrap the VALUE type (last type arg), e.g. HashMap<Id, CreditFacility> -> CreditFacility
            if matches!(name.as_str(), "HashMap" | "BTreeMap")
                && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in ab.args.iter().rev() {
                    if let syn::GenericArgument::Type(inner) = arg
                        && let Some(inner_id) = unwrap_core_type_ident(inner)
                    {
                        return Some(inner_id);
                    }
                }
            }
            // Unwrap wrapper containers to find the domain type inside
            if matches!(
                name.as_str(),
                "Arc"
                    | "Box"
                    | "Option"
                    | "Result"
                    | "Vec"
                    | "BTreeSet"
                    | "HashSet"
                    | "Idempotent"
                    | "Nested"
                    | "RwLock"
                    | "Mutex"
                    | "BatchEffect"
                    | "SweepEffect"
                    | "SynchronousEffect"
                    | "JobEffect"
                    | "EntityEvents"
            ) && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg
                        && let Some(inner_id) = unwrap_core_type_ident(inner)
                    {
                        return Some(inner_id);
                    }
                }
            }
            if looks_like_type_name(&name) {
                if p.path.segments.len() >= 2
                    && let Some(first) = p.path.segments.first()
                {
                    let root = first.ident.to_string();
                    if root.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                        && !matches!(
                            root.as_str(),
                            "std" | "core" | "alloc" | "crate" | "super" | "self"
                        )
                    {
                        return Some(format!("{}::{name}", root.replace('_', "-")));
                    }
                }
                Some(name)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn looks_like_type_name(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && !matches!(
            s,
            "Self"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
                | "Box"
                | "Arc"
                | "Uuid"
                | "DateTime"
                | "Utc"
                | "Decimal"
                | "CurrencyCode"
                | "AnyCurrency"
                | "AnyMinorUnits"
                | "AccountingDate"
                | "Ok"
                | "Err"
                | "Some"
                | "None"
        )
}

fn collect_use_tree(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut BTreeMap<String, (String, String)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            collect_use_tree(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let ident = n.ident.to_string();
            if let Some(root) = prefix.first()
                && !matches!(
                    root.as_str(),
                    "std" | "core" | "alloc" | "crate" | "super" | "self"
                )
                && looks_like_type_name(&ident)
            {
                out.insert(ident.clone(), (root.replace('_', "-"), ident));
            }
        }
        syn::UseTree::Rename(r) => {
            let orig = r.ident.to_string();
            let alias = r.rename.to_string();
            if let Some(root) = prefix.first()
                && !matches!(
                    root.as_str(),
                    "std" | "core" | "alloc" | "crate" | "super" | "self"
                )
                && looks_like_type_name(&alias)
            {
                out.insert(alias, (root.replace('_', "-"), orig));
            }
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_use_tree(item, prefix, out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

fn fnv1a_64(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
