use std::collections::BTreeMap;

use archetype_ir::SourceLoc;
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

/// Lightweight extractor focused ONLY on:
/// - Item #9 ("Who uses this entity"): function/effect/route call sites & struct types
/// - Item #10a ("What leaves it: public events"): entity-event -> public-event publisher projections
pub struct CallersAndPublishersHook;

#[derive(Debug, Clone)]
pub struct PublisherFragment {
    pub channel: String,
    pub mappings: Vec<RawEventProjection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEventProjection {
    pub source_event: String,
    pub guard: Option<String>,
    pub target_event: String,
    pub loc: SourceLoc,
}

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
    Method(String),
}

#[derive(Debug, Clone)]
pub struct RawChain {
    pub base: ReceiverBase,
    pub steps: Vec<ChainStep>,
    pub has_permit: bool,
}

#[derive(Debug, Clone)]
pub enum RawCall {
    Chain(RawChain, SourceLoc),
    AssocCall {
        type_name: String,
        method: String,
        has_permit: bool,
        loc: SourceLoc,
    },
}

#[derive(Debug, Clone)]
pub struct FnCallFact {
    pub caller_kind: String,
    pub owner_type: Option<String>,
    pub fn_name: String,
    pub file: String,
    pub return_type_ident: Option<String>,
    pub imports: BTreeMap<String, (String, String)>,
    pub param_types: BTreeMap<String, String>,
    pub local_type_hints: BTreeMap<String, String>,
    pub local_expr_bindings: Vec<(String, RawChain)>,
    pub local_fn_bindings: Vec<(String, String)>,
    pub calls: Vec<RawCall>,
}

impl Hook for CallersAndPublishersHook {
    fn id(&self) -> &'static str {
        "entity-callers"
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
        let mut effect_structs_in_file: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();

        for item in &file.ast.items {
            if let syn::Item::Impl(imp) = item
                && !is_cfg_test(&imp.attrs)
                && let Some((_, trait_path, _)) = &imp.trait_
                && trait_path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "Effect")
                && let Some(self_ty) = type_last_ident(&imp.self_ty)
            {
                effect_structs_in_file.insert(self_ty);
            }
        }

        for item in &file.ast.items {
            match item {
                syn::Item::Type(t) if !is_cfg_test(&t.attrs) => {
                    if let Some(target) = unwrap_core_type_ident(&t.ty) {
                        out.type_aliases.push((t.ident.to_string(), target));
                    }
                }
                syn::Item::Mod(m) if !is_cfg_test(&m.attrs) => {
                    if let Some((_, mod_items)) = &m.content {
                        collect_mod_type_aliases(mod_items, &mut out.type_aliases);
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

                    if file.rel_path.ends_with("publisher.rs")
                        || self_ty.ends_with("Publisher")
                    {
                        extract_publisher_impl(&file.rel_path, imp, out);
                    }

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

                        if trait_name == "Effect" || trait_name == "Sweep" {
                            let kind = if trait_name == "Effect" {
                                "effect"
                            } else {
                                "sweep"
                            };
                            for it in &imp.items {
                                if let syn::ImplItem::Fn(m) = it
                                    && !is_cfg_test(&m.attrs)
                                {
                                    out.fn_calls.push(extract_fn_fact(
                                        &file.rel_path,
                                        kind,
                                        Some(self_ty.clone()),
                                        m.sig.ident.to_string(),
                                        &m.sig,
                                        &m.block,
                                        &imports,
                                    ));
                                }
                            }
                            continue;
                        }

                        continue;
                    }

                    let is_gql_object = imp.attrs.iter().any(|a| {
                        a.path()
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "Object" || s.ident == "Subscription")
                    });
                    let caller_kind = if is_gql_object {
                        if self_ty.contains("Mutation") {
                            "mutation"
                        } else if self_ty.contains("Subscription") {
                            "subscription"
                        } else {
                            "query"
                        }
                    } else if effect_structs_in_file.contains(&self_ty) {
                        "effect"
                    } else {
                        "fn"
                    };

                    for it in &imp.items {
                        let syn::ImplItem::Fn(m) = it else {
                            continue;
                        };
                        if is_cfg_test(&m.attrs) {
                            continue;
                        }
                        out.fn_calls.push(extract_fn_fact(
                            &file.rel_path,
                            caller_kind,
                            Some(self_ty.clone()),
                            m.sig.ident.to_string(),
                            &m.sig,
                            &m.block,
                            &imports,
                        ));
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    out.fn_calls.push(extract_fn_fact(
                        &file.rel_path,
                        "fn",
                        None,
                        f.sig.ident.to_string(),
                        &f.sig,
                        &f.block,
                        &imports,
                    ));
                }
                _ => {}
            }
        }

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

fn extract_fn_fact(
    rel_path: &str,
    caller_kind: &str,
    owner_type: Option<String>,
    fn_name: String,
    sig: &syn::Signature,
    block: &syn::Block,
    imports: &BTreeMap<String, (String, String)>,
) -> FnCallFact {
    let return_type_ident = match &sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => unwrap_core_type_ident(ty),
    };

    let mut param_types = BTreeMap::new();
    for input in &sig.inputs {
        if let syn::FnArg::Typed(pt) = input
            && let Some(ty) = unwrap_core_type_ident(&pt.ty)
        {
            if let syn::Pat::Ident(pi) = &*pt.pat {
                param_types.insert(pi.ident.to_string(), ty);
            } else if let syn::Pat::TupleStruct(pts) = &*pt.pat
                && pts.elems.len() == 1
                && let Some(inner_var) = pat_ident(&pts.elems[0])
            {
                param_types.insert(inner_var, ty);
            }
        }
    }

    let mut visitor = BodyCallVisitor {
        rel_path,
        local_type_hints: BTreeMap::new(),
        local_expr_bindings: Vec::new(),
        local_fn_bindings: Vec::new(),
        closure_bindings: Vec::new(),
        calls: Vec::new(),
    };
    visitor.visit_block(block);

    FnCallFact {
        caller_kind: caller_kind.to_string(),
        owner_type,
        fn_name,
        file: rel_path.to_string(),
        return_type_ident,
        imports: imports.clone(),
        param_types,
        local_type_hints: visitor.local_type_hints,
        local_expr_bindings: visitor.local_expr_bindings,
        local_fn_bindings: visitor.local_fn_bindings,
        calls: visitor.calls,
    }
}

struct BodyCallVisitor<'a> {
    rel_path: &'a str,
    local_type_hints: BTreeMap<String, String>,
    local_expr_bindings: Vec<(String, RawChain)>,
    local_fn_bindings: Vec<(String, String)>,
    closure_bindings: Vec<(String, RawChain)>,
    calls: Vec<RawCall>,
}

impl BodyCallVisitor<'_> {
    fn resolve_closure_chain(&self, chain: RawChain) -> RawChain {
        if let ReceiverBase::Var(ref name) = chain.base {
            if let Some((_, bound)) = self
                .closure_bindings
                .iter()
                .rev()
                .find(|(n, _)| n == name)
            {
                let mut steps = bound.steps.clone();
                steps.extend(chain.steps);
                return RawChain {
                    base: bound.base.clone(),
                    steps,
                    has_permit: chain.has_permit,
                };
            }
        }
        chain
    }
}

impl<'ast> Visit<'ast> for BodyCallVisitor<'_> {
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let syn::Pat::Type(pt) = &local.pat
            && let Some(var) = pat_ident(&pt.pat)
            && let Some(ty) = unwrap_core_type_ident(&pt.ty)
        {
            self.local_type_hints.insert(var, ty);
        }

        if let Some(init) = &local.init {
            if let Some(var) = pat_ident(&local.pat) {
                if let Some(ty) = infer_direct_expr_type(&init.expr) {
                    self.local_type_hints.entry(var.clone()).or_insert(ty);
                } else if let Some(chain) = extract_init_chain(&init.expr) {
                    self.local_expr_bindings.push((var, chain));
                } else if let Some(fn_name) = extract_free_call_name(&init.expr) {
                    self.local_fn_bindings.push((var, fn_name));
                }
            } else if let syn::Pat::Tuple(pt) = &local.pat {
                if let syn::Expr::Macro(em) = strip_expr_wrappers(&init.expr)
                    && let Some(mname) = em.mac.path.segments.last().map(|s| s.ident.to_string())
                    && mname.contains("app")
                    && let Some(first_pat) = pt.elems.first()
                    && let Some(app_var) = pat_ident(first_pat)
                {
                    self.local_type_hints
                        .entry(app_var)
                        .or_insert_with(|| "LanaApp".to_string());
                } else if let syn::Expr::Match(m) = strip_expr_wrappers(&init.expr)
                    && let Some(scrut_chain) = extract_init_chain(&m.expr)
                {
                    // e.g. `let (mut endpoints, next_query) = match page.into_page() { Page::Last { entities } => (entities, None), ... };`
                    for arm in &m.arms {
                        let bound_names = pat_bound_idents(&arm.pat);
                        if let syn::Expr::Tuple(bt) = strip_expr_wrappers(&arm.body) {
                            for (idx, elem) in bt.elems.iter().enumerate() {
                                if let syn::Expr::Path(ep) = strip_expr_wrappers(elem)
                                    && let Some(id) = ep.path.get_ident()
                                    && bound_names.contains(&id.to_string())
                                    && let Some(pat_elem) = pt.elems.iter().nth(idx)
                                    && let Some(var) = pat_ident(pat_elem)
                                {
                                    self.local_expr_bindings.push((var, scrut_chain.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
        if let Some(scrut_chain) = extract_init_chain(&m.expr) {
            for arm in &m.arms {
                if let Some(var) = unwrap_wrapper_pat_ident(&arm.pat) {
                    self.local_expr_bindings.push((var, scrut_chain.clone()));
                }
            }
        }
        syn::visit::visit_expr_match(self, m);
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        // Bind `Self::Customer(customer)` / `Enum::Variant(var)` patterns where Variant is a type name!
        bind_pat_type_hints(&arm.pat, &mut self.local_type_hints);
        syn::visit::visit_arm(self, arm);
    }

    fn visit_expr_for_loop(&mut self, fl: &'ast syn::ExprForLoop) {
        let inner = strip_expr_refs(&fl.expr);
        if let syn::Pat::Tuple(pt) = &*fl.pat
            && pt.elems.len() == 2
            && let syn::Expr::MethodCall(mc) = inner
        {
            let m = mc.method.to_string();
            if m == "enumerate" {
                if let Some(var) = pat_ident(&pt.elems[1])
                    && let Some(chain) = extract_init_chain(&mc.receiver)
                {
                    self.local_expr_bindings.push((var, chain));
                }
            } else if m == "zip" {
                if let Some(v0) = pat_ident(&pt.elems[0])
                    && let Some(c0) = extract_init_chain(&mc.receiver)
                {
                    self.local_expr_bindings.push((v0, c0));
                }
                if let Some(arg) = mc.args.first()
                    && let Some(v1) = pat_ident(&pt.elems[1])
                    && let Some(c1) = extract_init_chain(arg)
                {
                    self.local_expr_bindings.push((v1, c1));
                }
            }
        } else if let Some(var) = pat_ident(&fl.pat)
            && let Some(chain) = extract_init_chain(inner)
        {
            self.local_expr_bindings.push((var, chain));
        }
        syn::visit::visit_expr_for_loop(self, fl);
    }

    fn visit_expr_let(&mut self, el: &'ast syn::ExprLet) {
        bind_pat_type_hints(&el.pat, &mut self.local_type_hints);
        if let Some(var) = pat_ident(&el.pat) {
            if let Some(ty) = infer_direct_expr_type(&el.expr) {
                self.local_type_hints.entry(var).or_insert(ty);
            } else if let Some(chain) = extract_receiver_chain(&el.expr) {
                self.local_expr_bindings.push((var, chain));
            }
        }
        syn::visit::visit_expr_let(self, el);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        if let Some(mut chain) = extract_receiver_chain(&syn::Expr::MethodCall(mc.clone())) {
            chain.has_permit = args_contain_permit(&mc.args);
            let chain = self.resolve_closure_chain(chain);
            self.calls
                .push(RawCall::Chain(chain, span_loc(self.rel_path, mc)));
        }
        let m = mc.method.to_string();
        let is_closure_combinator = matches!(
            m.as_str(),
            "any"
                | "all"
                | "find"
                | "find_map"
                | "filter"
                | "filter_map"
                | "map"
                | "flat_map"
                | "for_each"
                | "position"
                | "partition"
                | "retain"
                | "sort_by"
                | "sort_by_key"
                | "min_by_key"
                | "max_by_key"
                | "try_for_each"
                | "and_then"
                | "map_or"
                | "map_or_else"
                | "is_some_and"
                | "is_ok_and"
                | "inspect"
        );
        let recv_chain = if is_closure_combinator {
            let base_expr = strip_iter_adapters(&mc.receiver);
            extract_init_chain(base_expr).map(|c| self.resolve_closure_chain(c))
        } else {
            None
        };
        for arg in &mc.args {
            if let Some(ref rc) = recv_chain
                && let syn::Expr::Closure(cl) = strip_expr_wrappers(arg)
            {
                let mut pushed = 0usize;
                if let Some(first_pat) = cl.inputs.first()
                    && let Some(var) = pat_ident(first_pat)
                {
                    self.closure_bindings.push((var, rc.clone()));
                    pushed += 1;
                }
                self.visit_expr(&cl.body);
                for _ in 0..pushed {
                    self.closure_bindings.pop();
                }
                continue;
            }
            self.visit_expr(arg);
        }
        self.visit_expr(&mc.receiver);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(ep) = &*call.func {
            let segs: Vec<&syn::PathSegment> = ep.path.segments.iter().collect();
            if segs.len() >= 2 {
                let owner = segs[segs.len() - 2].ident.to_string();
                let method = segs[segs.len() - 1].ident.to_string();
                if looks_like_type_name(&owner) {
                    self.calls.push(RawCall::AssocCall {
                        type_name: owner,
                        method,
                        has_permit: args_contain_permit(&call.args),
                        loc: span_loc(self.rel_path, call),
                    });
                }
            }
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_macro(&mut self, em: &'ast syn::ExprMacro) {
        // Parse comma-separated expressions inside macros like `exec_mutation_rejected!(Payload, Type, ctx, app.credit().foo(...))`
        for expr in parse_macro_arg_exprs(&em.mac.tokens) {
            self.visit_expr(&expr);
        }
        syn::visit::visit_expr_macro(self, em);
    }

    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {}
}

fn strip_iter_adapters(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        expr = strip_expr_wrappers(expr);
        if let syn::Expr::MethodCall(mc) = expr {
            let m = mc.method.to_string();
            if matches!(
                m.as_str(),
                "iter"
                    | "into_iter"
                    | "iter_mut"
                    | "values"
                    | "values_mut"
                    | "par_iter"
                    | "into_par_iter"
                    | "as_slice"
                    | "as_ref"
                    | "as_mut"
                    | "cloned"
                    | "copied"
                    | "filter"
                    | "rev"
                    | "take"
                    | "skip"
                    | "peekable"
            ) {
                expr = &mc.receiver;
                continue;
            }
        }
        return expr;
    }
}

fn strip_expr_refs(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Reference(r) => expr = &r.expr,
            syn::Expr::Paren(p) => expr = &p.expr,
            syn::Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}

fn strip_expr_wrappers(mut expr: &syn::Expr) -> &syn::Expr {
    loop {
        match expr {
            syn::Expr::Reference(r) => expr = &r.expr,
            syn::Expr::Paren(p) => expr = &p.expr,
            syn::Expr::Group(g) => expr = &g.expr,
            syn::Expr::Try(t) => expr = &t.expr,
            syn::Expr::Await(a) => expr = &a.base,
            syn::Expr::Block(b) if b.block.stmts.len() == 1 => {
                if let syn::Stmt::Expr(e, None) = &b.block.stmts[0] {
                    expr = e;
                } else {
                    return expr;
                }
            }
            _ => return expr,
        }
    }
}

fn pat_bound_idents(pat: &syn::Pat) -> Vec<String> {
    let mut out = Vec::new();
    fn rec(p: &syn::Pat, out: &mut Vec<String>) {
        match p {
            syn::Pat::Ident(pi) => out.push(pi.ident.to_string()),
            syn::Pat::Reference(r) => rec(&r.pat, out),
            syn::Pat::Paren(p) => rec(&p.pat, out),
            syn::Pat::Tuple(t) => {
                for e in &t.elems {
                    rec(e, out);
                }
            }
            syn::Pat::TupleStruct(ts) => {
                for e in &ts.elems {
                    rec(e, out);
                }
            }
            syn::Pat::Struct(s) => {
                for f in &s.fields {
                    rec(&f.pat, out);
                }
            }
            _ => {}
        }
    }
    rec(pat, &mut out);
    out
}

fn unwrap_wrapper_pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::TupleStruct(ts) if ts.elems.len() == 1 => {
            let v = ts.path.segments.last()?.ident.to_string();
            if matches!(v.as_str(), "Some" | "Ok" | "Executed" | "Created" | "Found") {
                pat_ident(&ts.elems[0])
            } else {
                None
            }
        }
        syn::Pat::Reference(r) => unwrap_wrapper_pat_ident(&r.pat),
        syn::Pat::Paren(p) => unwrap_wrapper_pat_ident(&p.pat),
        _ => None,
    }
}

fn extract_free_call_name(expr: &syn::Expr) -> Option<String> {
    let inner = strip_expr_wrappers(expr);
    if let syn::Expr::Call(c) = inner
        && let syn::Expr::Path(ep) = &*c.func
    {
        let seg = ep.path.segments.last()?;
        let name = seg.ident.to_string();
        if name.chars().next().is_some_and(|ch| ch.is_ascii_lowercase()) {
            return Some(name);
        }
    }
    None
}

fn extract_init_chain(expr: &syn::Expr) -> Option<RawChain> {
    let inner = strip_expr_wrappers(expr);
    if let syn::Expr::Match(m) = inner {
        if let Some(scrut) = extract_init_chain(&m.expr) {
            for arm in &m.arms {
                let bound = pat_bound_idents(&arm.pat);
                let tail = match &*arm.body {
                    syn::Expr::Block(b) => b.block.stmts.last().and_then(|s| match s {
                        syn::Stmt::Expr(e, None) => Some(e),
                        _ => None,
                    }),
                    other => Some(other),
                };
                if let Some(syn::Expr::Path(ep)) = tail.map(strip_expr_wrappers)
                    && let Some(id) = ep.path.get_ident()
                    && bound.contains(&id.to_string())
                {
                    return Some(scrut);
                }
            }
        }
        for arm in &m.arms {
            if let Some(ch) = extract_init_chain(&arm.body) {
                return Some(ch);
            }
        }
        return None;
    }
    extract_receiver_chain_inner(expr, true)
}

fn bind_pat_type_hints(pat: &syn::Pat, hints: &mut BTreeMap<String, String>) {
    match pat {
        syn::Pat::TupleStruct(ts) if ts.elems.len() == 1 => {
            if let Some(seg) = ts.path.segments.last() {
                let variant = seg.ident.to_string();
                if looks_like_type_name(&variant)
                    && let Some(var) = pat_ident(&ts.elems[0])
                {
                    hints.entry(var).or_insert(variant);
                }
            }
            for e in &ts.elems {
                bind_pat_type_hints(e, hints);
            }
        }
        syn::Pat::Or(or) => {
            for c in &or.cases {
                bind_pat_type_hints(c, hints);
            }
        }
        syn::Pat::Reference(r) => bind_pat_type_hints(&r.pat, hints),
        syn::Pat::Paren(p) => bind_pat_type_hints(&p.pat, hints),
        syn::Pat::Tuple(t) => {
            for e in &t.elems {
                bind_pat_type_hints(e, hints);
            }
        }
        _ => {}
    }
}

fn pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(pi) => Some(pi.ident.to_string()),
        syn::Pat::Type(pt) => pat_ident(&pt.pat),
        syn::Pat::Reference(r) => pat_ident(&r.pat),
        syn::Pat::Paren(p) => pat_ident(&p.pat),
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
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_receiver_chain(expr: &syn::Expr) -> Option<RawChain> {
    extract_receiver_chain_inner(expr, false)
}

fn extract_receiver_chain_inner(expr: &syn::Expr, allow_bare_var: bool) -> Option<RawChain> {
    let mut steps = Vec::new();
    let mut cur = expr;
    loop {
        match cur {
            syn::Expr::Try(t) => cur = &t.expr,
            syn::Expr::Await(a) => cur = &a.base,
            syn::Expr::Reference(r) => cur = &r.expr,
            syn::Expr::Paren(p) => cur = &p.expr,
            syn::Expr::Group(g) => cur = &g.expr,
            syn::Expr::Index(idx) => cur = &idx.expr,
            syn::Expr::MethodCall(mc) => {
                steps.push(ChainStep::Method(mc.method.to_string()));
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
                    if steps.is_empty() && !allow_bare_var {
                        return None;
                    }
                    let base = if ident == "self" {
                        ReceiverBase::SelfRef
                    } else {
                        ReceiverBase::Var(ident)
                    };
                    return Some(RawChain {
                        base,
                        steps,
                        has_permit: false,
                    });
                }
                return None;
            }
            _ => return None,
        }
    }
}

pub fn unwrap_core_type_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => unwrap_core_type_ident(&r.elem),
        syn::Type::Paren(p) => unwrap_core_type_ident(&p.elem),
        syn::Type::Group(g) => unwrap_core_type_ident(&g.elem),
        syn::Type::Slice(s) => unwrap_core_type_ident(&s.elem),
        syn::Type::Tuple(t) => t.elems.iter().find_map(unwrap_core_type_ident),
        syn::Type::TraitObject(to) => to.bounds.iter().find_map(|b| match b {
            syn::TypeParamBound::Trait(tb) => {
                let seg = tb.path.segments.last()?;
                let name = seg.ident.to_string();
                if looks_like_type_name(&name) {
                    Some(name)
                } else {
                    None
                }
            }
            _ => None,
        }),
        syn::Type::ImplTrait(it) => {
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
                    | "EntityEvents"
                    | "Extension"
            ) && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg {
                        let res = unwrap_core_type_ident(inner);
                        if name == "Result" {
                            // Never fall through to the `E` error type parameter of `Result<T, E>`!
                            return res;
                        }
                        if res.is_some() {
                            return res;
                        }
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
                | "NaiveDate"
                | "Decimal"
                | "CurrencyCode"
                | "AnyCurrency"
                | "AnyMinorUnits"
                | "Ok"
                | "Err"
                | "Some"
                | "None"
        )
}

fn collect_use_tree(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    imports: &mut BTreeMap<String, (String, String)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            collect_use_tree(&p.tree, prefix, imports);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            if let Some(root) = prefix.first()
                && !matches!(
                    root.as_str(),
                    "std" | "core" | "alloc" | "crate" | "super" | "self"
                )
            {
                let name = n.ident.to_string();
                if looks_like_type_name(&name) {
                    imports.insert(name.clone(), (root.replace('_', "-"), name));
                }
            }
        }
        syn::UseTree::Rename(r) => {
            if let Some(root) = prefix.first()
                && !matches!(
                    root.as_str(),
                    "std" | "core" | "alloc" | "crate" | "super" | "self"
                )
            {
                let orig = r.ident.to_string();
                let alias = r.rename.to_string();
                if looks_like_type_name(&orig) {
                    imports.insert(alias, (root.replace('_', "-"), orig));
                }
            }
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                collect_use_tree(item, prefix, imports);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

fn extract_publisher_impl(rel_path: &str, imp: &syn::ItemImpl, out: &mut FileFacts) {
    let mut mappings = Vec::new();
    let mut channel = "persistent".to_string();

    for item in &imp.items {
        let syn::ImplItem::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) {
            continue;
        }
        let body_str = compact_tokens(&func.block);
        if body_str.contains("publish_ephemeral") {
            channel = "ephemeral".to_string();
        }
        if !body_str.contains("publish") {
            continue;
        }

        let mut glob_event_enum: Option<String> = None;
        let mut closure_targets: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for stmt in &func.block.stmts {
            match stmt {
                syn::Stmt::Item(syn::Item::Use(u)) => {
                    if let Some(ev) = extract_glob_event_enum(&u.tree) {
                        glob_event_enum = Some(ev);
                    }
                }
                syn::Stmt::Local(loc) => {
                    if let syn::Pat::Ident(pi) = &loc.pat
                        && let Some(init) = &loc.init
                    {
                        let empty = std::collections::BTreeSet::new();
                        let targets =
                            extract_target_event_variants(&init.expr, &closure_targets, &empty);
                        if !targets.is_empty() {
                            closure_targets.insert(pi.ident.to_string(), targets);
                        }
                    }
                }
                _ => {}
            }
        }

        struct PubMatchVisitor<'a> {
            rel_path: &'a str,
            mappings: &'a mut Vec<RawEventProjection>,
            glob_event_enum: Option<&'a str>,
            closure_targets: &'a BTreeMap<String, Vec<(String, String)>>,
        }
        impl<'ast> Visit<'ast> for PubMatchVisitor<'_> {
            fn visit_arm(&mut self, arm: &'ast syn::Arm) {
                let src_pats =
                    extract_source_pats(&arm.pat, arm.guard.as_ref(), self.glob_event_enum);
                if !src_pats.is_empty() {
                    let src_enums: std::collections::BTreeSet<&str> = src_pats
                        .iter()
                        .filter_map(|(s, _)| s.split("::").next())
                        .collect();
                    let targets = extract_target_event_variants(
                        &arm.body,
                        self.closure_targets,
                        &src_enums,
                    );
                    let loc = span_loc(self.rel_path, arm);
                    for (src_ev, guard) in src_pats {
                        for (t_enum, t_var) in &targets {
                            let proj = RawEventProjection {
                                source_event: src_ev.clone(),
                                guard: guard.clone(),
                                target_event: format!("{t_enum}::{t_var}"),
                                loc: loc.clone(),
                            };
                            if !self.mappings.iter().any(|m| {
                                m.source_event == proj.source_event
                                    && m.target_event == proj.target_event
                                    && m.guard == proj.guard
                            }) {
                                self.mappings.push(proj);
                            }
                        }
                    }
                }
                syn::visit::visit_arm(self, arm);
            }
        }
        PubMatchVisitor {
            rel_path,
            mappings: &mut mappings,
            glob_event_enum: glob_event_enum.as_deref(),
            closure_targets: &closure_targets,
        }
        .visit_block(&func.block);

        // Fallback for unconditional single-variant publishers without a `match &event.event`
        // (e.g. `new_events.map(|event| PublicX::try_new(&event.event).map(CoreCreditEvent::LossAllowanceAssessed))`).
        let before_count = mappings.len();
        let last_persisted_enum = func.sig.inputs.iter().find_map(|arg| {
            let syn::FnArg::Typed(pt) = arg else {
                return None;
            };
            let ty_str = compact_tokens(&pt.ty);
            if ty_str.contains("LastPersisted<") {
                let inner = ty_str.rsplit(',').next()?.trim().trim_end_matches('>').trim();
                let ev = inner.rsplit("::").next().unwrap_or(inner).trim();
                if ev.ends_with("Event") {
                    return Some(ev.to_string());
                }
            }
            None
        });
        if let Some(src_enum) = last_persisted_enum {
            let already_has_src = mappings
                .iter()
                .any(|m| m.source_event.starts_with(&format!("{src_enum}::")));
            if !already_has_src && mappings.len() == before_count {
                let mut excl = std::collections::BTreeSet::new();
                excl.insert(src_enum.as_str());
                let targets = extract_target_event_variants_in_block(
                    &func.block,
                    &closure_targets,
                    &excl,
                );
                let loc = span_loc(rel_path, func);
                for (t_enum, t_var) in targets {
                    let proj = RawEventProjection {
                        source_event: format!("{src_enum}::*"),
                        guard: None,
                        target_event: format!("{t_enum}::{t_var}"),
                        loc: loc.clone(),
                    };
                    if !mappings.iter().any(|m| {
                        m.source_event == proj.source_event && m.target_event == proj.target_event
                    }) {
                        mappings.push(proj);
                    }
                }
            }
        }
    }

    if !mappings.is_empty() {
        out.publishers.push(PublisherFragment { channel, mappings });
    }
}

fn extract_glob_event_enum(tree: &syn::UseTree) -> Option<String> {
    match tree {
        syn::UseTree::Path(p) => {
            if matches!(*p.tree, syn::UseTree::Glob(_)) {
                let name = p.ident.to_string();
                if name.ends_with("Event") {
                    return Some(name);
                }
            }
            extract_glob_event_enum(&p.tree)
        }
        syn::UseTree::Group(g) => g.items.iter().find_map(extract_glob_event_enum),
        _ => None,
    }
}

fn extract_source_pats(
    pat: &syn::Pat,
    guard: Option<&(syn::Token![if], Box<syn::Expr>)>,
    glob_event_enum: Option<&str>,
) -> Vec<(String, Option<String>)> {
    if let syn::Pat::Or(or) = pat {
        let mut out = Vec::new();
        for case in &or.cases {
            out.extend(extract_source_pats(case, guard, glob_event_enum));
        }
        return out;
    }
    if let syn::Pat::Reference(r) = pat {
        return extract_source_pats(&r.pat, guard, glob_event_enum);
    }
    if let syn::Pat::Paren(p) = pat {
        return extract_source_pats(&p.pat, guard, glob_event_enum);
    }
    extract_source_pat(pat, guard, glob_event_enum)
        .into_iter()
        .collect()
}

fn extract_source_pat(
    pat: &syn::Pat,
    guard: Option<&(syn::Token![if], Box<syn::Expr>)>,
    glob_event_enum: Option<&str>,
) -> Option<(String, Option<String>)> {
    let mut pat_guard = guard.map(|(_, g)| compact_tokens(g));
    match pat {
        syn::Pat::Struct(s) => {
            let n = s.path.segments.len();
            let src = if n >= 2 {
                format!(
                    "{}::{}",
                    s.path.segments[n - 2].ident,
                    s.path.segments[n - 1].ident
                )
            } else if n == 1
                && let Some(ev) = glob_event_enum
            {
                format!("{ev}::{}", s.path.segments[0].ident)
            } else {
                return None;
            };
            let field_filters: Vec<String> = s
                .fields
                .iter()
                .filter_map(|fp| {
                    let p_txt = compact_tokens(&fp.pat);
                    let m_txt = compact_tokens(&fp.member);
                    if p_txt != m_txt && p_txt != "_" && !p_txt.starts_with("ref ") {
                        Some(format!("{m_txt} == {p_txt}"))
                    } else {
                        None
                    }
                })
                .collect();
            if !field_filters.is_empty() {
                let f = field_filters.join(" && ");
                pat_guard = Some(match pat_guard {
                    Some(g) => format!("{f} && {g}"),
                    None => f,
                });
            }
            Some((src, pat_guard))
        }
        syn::Pat::TupleStruct(ts) => {
            let n = ts.path.segments.len();
            let src = if n >= 2 {
                format!(
                    "{}::{}",
                    ts.path.segments[n - 2].ident,
                    ts.path.segments[n - 1].ident
                )
            } else if n == 1
                && let Some(ev) = glob_event_enum
            {
                format!("{ev}::{}", ts.path.segments[0].ident)
            } else {
                return None;
            };
            Some((src, pat_guard))
        }
        syn::Pat::Path(p) => {
            let n = p.path.segments.len();
            let src = if n >= 2 {
                format!(
                    "{}::{}",
                    p.path.segments[n - 2].ident,
                    p.path.segments[n - 1].ident
                )
            } else if n == 1
                && let Some(ev) = glob_event_enum
            {
                format!("{ev}::{}", p.path.segments[0].ident)
            } else {
                return None;
            };
            Some((src, pat_guard))
        }
        syn::Pat::Ident(pi)
            if pi
                .ident
                .to_string()
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase()) =>
        {
            let ev = glob_event_enum?;
            Some((format!("{ev}::{}", pi.ident), pat_guard))
        }
        _ => None,
    }
}

fn extract_target_event_variants_in_block(
    block: &syn::Block,
    closure_targets: &BTreeMap<String, Vec<(String, String)>>,
    excluded_enums: &std::collections::BTreeSet<&str>,
) -> Vec<(String, String)> {
    let mut res = Vec::new();
    for stmt in &block.stmts {
        let expr = match stmt {
            syn::Stmt::Local(l) => l.init.as_ref().map(|i| &*i.expr),
            syn::Stmt::Expr(e, _) => Some(e),
            _ => None,
        };
        if let Some(e) = expr {
            for tv in extract_target_event_variants(e, closure_targets, excluded_enums) {
                if !res.contains(&tv) {
                    res.push(tv);
                }
            }
        }
    }
    res
}

fn extract_target_event_variants(
    expr: &syn::Expr,
    closure_targets: &BTreeMap<String, Vec<(String, String)>>,
    excluded_enums: &std::collections::BTreeSet<&str>,
) -> Vec<(String, String)> {
    let mut res = Vec::new();
    struct TargetVisitor<'a> {
        res: &'a mut Vec<(String, String)>,
        closure_targets: &'a BTreeMap<String, Vec<(String, String)>>,
        excluded_enums: &'a std::collections::BTreeSet<&'a str>,
    }
    impl TargetVisitor<'_> {
        fn record_event(&mut self, en: String, vr: String) {
            if en.ends_with("Event")
                && !self.excluded_enums.contains(en.as_str())
                && vr.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && !self.res.iter().any(|(e, v)| e == &en && v == &vr)
            {
                self.res.push((en, vr));
            }
        }

        fn scan_token_stream(&mut self, ts: proc_macro2::TokenStream) {
            let trees: Vec<proc_macro2::TokenTree> = ts.into_iter().collect();
            let mut i = 0;
            while i < trees.len() {
                match &trees[i] {
                    proc_macro2::TokenTree::Group(g) => {
                        self.scan_token_stream(g.stream());
                    }
                    proc_macro2::TokenTree::Ident(id) => {
                        let en = id.to_string();
                        if en.ends_with("Event")
                            && i + 3 < trees.len()
                            && matches!(&trees[i + 1], proc_macro2::TokenTree::Punct(p) if p.as_char() == ':')
                            && matches!(&trees[i + 2], proc_macro2::TokenTree::Punct(p) if p.as_char() == ':')
                            && let proc_macro2::TokenTree::Ident(var_id) = &trees[i + 3]
                        {
                            self.record_event(en, var_id.to_string());
                            i += 4;
                            continue;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        }
    }
    impl<'ast> Visit<'ast> for TargetVisitor<'_> {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = &*node.func {
                let n = p.path.segments.len();
                if n >= 2 {
                    let en = p.path.segments[n - 2].ident.to_string();
                    let vr = p.path.segments[n - 1].ident.to_string();
                    self.record_event(en, vr);
                } else if n == 1 {
                    let fn_ident = p.path.segments[0].ident.to_string();
                    if let Some(targets) = self.closure_targets.get(&fn_ident) {
                        for (en, vr) in targets {
                            self.record_event(en.clone(), vr.clone());
                        }
                    }
                }
            }
            syn::visit::visit_expr_call(self, node);
        }

        fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
            let n = node.path.segments.len();
            if n >= 2 {
                let en = node.path.segments[n - 2].ident.to_string();
                let vr = node.path.segments[n - 1].ident.to_string();
                self.record_event(en, vr);
            }
            syn::visit::visit_expr_path(self, node);
        }

        fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
            let n = node.path.segments.len();
            if n >= 2 {
                let en = node.path.segments[n - 2].ident.to_string();
                let vr = node.path.segments[n - 1].ident.to_string();
                self.record_event(en, vr);
            }
            syn::visit::visit_expr_struct(self, node);
        }

        fn visit_macro(&mut self, node: &'ast syn::Macro) {
            self.scan_token_stream(node.tokens.clone());
            syn::visit::visit_macro(self, node);
        }
    }
    TargetVisitor {
        res: &mut res,
        closure_targets,
        excluded_enums,
    }
    .visit_expr(expr);
    res
}

fn args_contain_permit(args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>) -> bool {
    struct PermitFinder(bool);
    impl<'ast> Visit<'ast> for PermitFinder {
        fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
            if mc.method == "permit" {
                self.0 = true;
                return;
            }
            syn::visit::visit_expr_method_call(self, mc);
        }
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            if p.path.segments.last().is_some_and(|s| s.ident == "permit") {
                self.0 = true;
                return;
            }
            syn::visit::visit_expr_path(self, p);
        }
    }
    let mut f = PermitFinder(false);
    for a in args {
        f.visit_expr(a);
        if f.0 {
            return true;
        }
    }
    false
}

fn parse_macro_arg_exprs(tokens: &proc_macro2::TokenStream) -> Vec<syn::Expr> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for tt in tokens.clone() {
        let is_comma = matches!(&tt, proc_macro2::TokenTree::Punct(p) if p.as_char() == ',');
        if is_comma {
            if !cur.is_empty() {
                let ts: proc_macro2::TokenStream = cur.drain(..).collect();
                if let Ok(expr) = syn::parse2::<syn::Expr>(ts) {
                    out.push(expr);
                }
            }
        } else {
            cur.push(tt);
        }
    }
    if !cur.is_empty() {
        let ts: proc_macro2::TokenStream = cur.into_iter().collect();
        if let Ok(expr) = syn::parse2::<syn::Expr>(ts) {
            out.push(expr);
        }
    }
    out
}

fn collect_mod_type_aliases(items: &[syn::Item], out: &mut Vec<(String, String)>) {
    for item in items {
        match item {
            syn::Item::Type(t) if !is_cfg_test(&t.attrs) => {
                if let Some(target) = unwrap_core_type_ident(&t.ty) {
                    out.push((t.ident.to_string(), target));
                }
            }
            syn::Item::Mod(m) if !is_cfg_test(&m.attrs) => {
                if let Some((_, sub_items)) = &m.content {
                    collect_mod_type_aliases(sub_items, out);
                }
            }
            _ => {}
        }
    }
}
