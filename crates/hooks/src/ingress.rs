use std::collections::BTreeMap;

use archetype_ir::{EntrypointKind, GqlSchemaItem, GqlSchemaKind, Layer, ParamModel, SourceLoc};
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, has_derive, is_cfg_test, span_loc, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

/// Extracts external ingress entrypoints (GraphQL Query/Mutation/Subscription roots and Axum HTTP routes)
/// plus structural External I/O method definitions (`IoPermit`-gated methods in `lib/*` crates).
pub struct IngressHook;

#[derive(Debug, Clone)]
pub struct EntrypointFact {
    pub name: String,
    pub kind: EntrypointKind,
    pub owner_type: Option<String>,
    pub handler_fn: String,
    pub file: String,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    pub events: Vec<String>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct ExternalIoMethodFact {
    pub owner_type: Option<String>,
    pub fn_name: String,
}

impl Hook for IngressHook {
    fn id(&self) -> &'static str {
        "ingress"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.rel_path.contains("/test_helpers/")
            || file.rel_path.contains("test_helpers.rs")
            || file.rel_path.contains("/tests/")
        {
            return;
        }

        // 1. Structural External I/O methods in `lib/*` crates (`permit: IoPermit<'_>`)
        if file.layer == Layer::Lib
            && !matches!(
                file.crate_name.as_str(),
                "use-case" | "effects" | "io-permit" | "es-entity"
            )
        {
            extract_external_io_methods(&file.ast, out);
        }

        // 2. GraphQL roots (`#[Object] impl Query / Mutation`, `#[Subscription] impl Subscription`)
        //    and HTTP routes (`.route("/path", post(handler))`) in ingress / app crates.
        if !matches!(file.layer, Layer::Ingress | Layer::App) {
            return;
        }
        if file.crate_name == "admin-cli"
            || file.rel_path.ends_with("/debug.rs")
            || file.rel_path.contains("/channels/")
            || file.rel_path.ends_with("/local_storage.rs")
        {
            return;
        }

        let mut free_fns: BTreeMap<String, (&syn::ItemFn, SourceLoc)> = BTreeMap::new();
        for item in &file.ast.items {
            if let syn::Item::Fn(f) = item
                && !is_cfg_test(&f.attrs)
            {
                free_fns.insert(f.sig.ident.to_string(), (f, span_loc(&file.rel_path, f)));
            }
        }

        for item in &file.ast.items {
            match item {
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) && imp.trait_.is_none() => {
                    let Some(self_ty) = type_last_ident(&imp.self_ty) else {
                        continue;
                    };
                    let has_gql_object = imp.attrs.iter().any(|a| {
                        a.path()
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "Object")
                    });
                    let has_gql_sub = imp.attrs.iter().any(|a| {
                        a.path()
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "Subscription")
                    });

                    let kind = if has_gql_sub && self_ty == "Subscription" {
                        Some(EntrypointKind::GqlSubscription)
                    } else if has_gql_object && self_ty == "Mutation" {
                        Some(EntrypointKind::GqlMutation)
                    } else if has_gql_object && self_ty == "Query" {
                        Some(EntrypointKind::GqlQuery)
                    } else {
                        None
                    };

                    if let Some(ep_kind) = kind {
                        for it in &imp.items {
                            let syn::ImplItem::Fn(m) = it else {
                                continue;
                            };
                            if is_cfg_test(&m.attrs) {
                                continue;
                            }
                            let fn_name = m.sig.ident.to_string();
                            let params = extract_gql_params(&m.sig);
                            let return_type = extract_gql_return_type(&m.sig, ep_kind);
                            let events = if ep_kind == EntrypointKind::GqlSubscription {
                                extract_subscription_events(&m.block)
                            } else {
                                Vec::new()
                            };
                            out.entrypoints.push(EntrypointFact {
                                name: fn_name.clone(),
                                kind: ep_kind,
                                owner_type: Some(self_ty.clone()),
                                handler_fn: fn_name,
                                file: file.rel_path.clone(),
                                params,
                                return_type,
                                events,
                                loc: span_loc(&file.rel_path, m),
                            });
                        }
                    }

                    // Also scan impl method bodies for Axum `.route(...)`
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(m) = it
                            && !is_cfg_test(&m.attrs)
                        {
                            collect_axum_routes(&file.rel_path, &m.block, &free_fns, out);
                        }
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    collect_axum_routes(&file.rel_path, &f.block, &free_fns, out);
                }
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    let kind = if has_derive(&s.attrs, "InputObject") {
                        Some(GqlSchemaKind::Input)
                    } else if has_derive(&s.attrs, "SimpleObject") {
                        Some(GqlSchemaKind::Type)
                    } else {
                        None
                    };
                    if let Some(gk) = kind {
                        let mut fields = Vec::new();
                        if let syn::Fields::Named(named) = &s.fields {
                            for f in &named.named {
                                if let Some(id) = &f.ident {
                                    fields.push(ParamModel {
                                        name: id.to_string(),
                                        ty: compact_tokens(&f.ty),
                                    });
                                }
                            }
                        }
                        out.gql_schema.push((
                            GqlSchemaItem {
                                name: s.ident.to_string(),
                                kind: gk,
                                domain_type: None,
                                fields,
                                variants: Vec::new(),
                                rejects: Vec::new(),
                            },
                            span_loc(&file.rel_path, s),
                        ));
                    }
                }
                syn::Item::Enum(e) if !is_cfg_test(&e.attrs) => {
                    if has_derive(&e.attrs, "Enum") {
                        let variants = e.variants.iter().map(|v| v.ident.to_string()).collect();
                        out.gql_schema.push((
                            GqlSchemaItem {
                                name: e.ident.to_string(),
                                kind: GqlSchemaKind::Enum,
                                domain_type: None,
                                fields: Vec::new(),
                                variants,
                                rejects: Vec::new(),
                            },
                            span_loc(&file.rel_path, e),
                        ));
                    }
                }
                syn::Item::Macro(m) if !is_cfg_test(&m.attrs) => {
                    let mname = m
                        .mac
                        .path
                        .segments
                        .last()
                        .map(|s| s.ident.to_string())
                        .unwrap_or_default();
                    if mname == "rejection_scalar" || mname.ends_with("_scalar") {
                        if let Some((sname, def_str)) = extract_scalar_macro_info(&m.mac.tokens) {
                            out.gql_schema.push((
                                GqlSchemaItem {
                                    name: sname,
                                    kind: GqlSchemaKind::Scalar,
                                    domain_type: Some(def_str),
                                    fields: Vec::new(),
                                    variants: Vec::new(),
                                    rejects: Vec::new(),
                                },
                                span_loc(&file.rel_path, m),
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn extract_external_io_methods(ast: &syn::File, out: &mut FileFacts) {
    for item in &ast.items {
        match item {
            syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) => {
                let owner = type_last_ident(&imp.self_ty);
                for it in &imp.items {
                    if let syn::ImplItem::Fn(m) = it
                        && !is_cfg_test(&m.attrs)
                        && sig_takes_io_permit(&m.sig)
                    {
                        out.external_io_methods.push(ExternalIoMethodFact {
                            owner_type: owner.clone(),
                            fn_name: m.sig.ident.to_string(),
                        });
                    }
                }
            }
            syn::Item::Trait(tr) if !is_cfg_test(&tr.attrs) => {
                let owner = Some(tr.ident.to_string());
                for it in &tr.items {
                    if let syn::TraitItem::Fn(m) = it
                        && !is_cfg_test(&m.attrs)
                        && sig_takes_io_permit(&m.sig)
                    {
                        out.external_io_methods.push(ExternalIoMethodFact {
                            owner_type: owner.clone(),
                            fn_name: m.sig.ident.to_string(),
                        });
                    }
                }
            }
            syn::Item::Fn(f) if !is_cfg_test(&f.attrs) && sig_takes_io_permit(&f.sig) => {
                out.external_io_methods.push(ExternalIoMethodFact {
                    owner_type: None,
                    fn_name: f.sig.ident.to_string(),
                });
            }
            _ => {}
        }
    }
}

fn sig_takes_io_permit(sig: &syn::Signature) -> bool {
    sig.inputs.iter().any(|arg| {
        if let syn::FnArg::Typed(pt) = arg {
            compact_tokens(&pt.ty).contains("IoPermit")
        } else {
            false
        }
    })
}

fn extract_scalar_macro_info(tokens: &proc_macro2::TokenStream) -> Option<(String, String)> {
    // Strip leading `#[...]` attributes (like `#[doc = "..."]`) and `pub(...)` visibility
    // so we grab the actual scalar type identifier (e.g. `RiskWeightPct`, `DecisionReason`).
    let tts: Vec<proc_macro2::TokenTree> = tokens.clone().into_iter().collect();
    let mut i = 0;
    while i < tts.len() {
        if let proc_macro2::TokenTree::Punct(p) = &tts[i]
            && p.as_char() == '#'
            && matches!(tts.get(i + 1), Some(proc_macro2::TokenTree::Group(_)))
        {
            i += 2;
            continue;
        }
        if let proc_macro2::TokenTree::Ident(id) = &tts[i]
            && id == "pub"
        {
            i += 1;
            if matches!(tts.get(i), Some(proc_macro2::TokenTree::Group(_))) {
                i += 1;
            }
            continue;
        }
        break;
    }

    let mut name: Option<String> = None;
    let mut rest_stream = proc_macro2::TokenStream::new();
    for tt in &tts[i..] {
        if name.is_none()
            && let proc_macro2::TokenTree::Ident(id) = tt
        {
            let s = id.to_string();
            if s.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                name = Some(s);
            }
        }
        rest_stream.extend(std::iter::once(tt.clone()));
    }

    let sname = name?;
    let def_str = compact_tokens(&rest_stream);
    Some((sname, def_str))
}

fn extract_gql_params(sig: &syn::Signature) -> Vec<ParamModel> {
    let mut out = Vec::new();
    for input in &sig.inputs {
        let syn::FnArg::Typed(pt) = input else {
            continue;
        };
        let ty_str = compact_tokens(&pt.ty);
        if ty_str.contains("Context<") || ty_str == "&Context" || ty_str.ends_with("::Context") {
            continue;
        }
        let name = match &*pt.pat {
            syn::Pat::Ident(pi) => pi.ident.to_string(),
            _ => compact_tokens(&pt.pat),
        };
        if name == "ctx" || name == "_ctx" {
            continue;
        }
        out.push(ParamModel { name, ty: ty_str });
    }
    out
}

fn extract_gql_return_type(sig: &syn::Signature, kind: EntrypointKind) -> String {
    let syn::ReturnType::Type(_, ty) = &sig.output else {
        return "()".to_string();
    };
    let raw = compact_tokens(ty);
    let inner = unwrap_result_ok(&raw).unwrap_or(raw);
    if kind == EntrypointKind::GqlSubscription {
        // `impl Stream<Item = Option<OrFault<Customer>>>` -> `Stream<Customer>`
        if let Some(pos) = inner.find("Item = ") {
            let mut item = inner[pos + "Item = ".len()..].trim().to_string();
            if item.ends_with('>') {
                item.pop();
            }
            let item = unwrap_single_generic(&item, "Option").unwrap_or(item);
            let item = unwrap_single_generic(&item, "OrFault").unwrap_or(item);
            return format!("Stream<{}>", item.trim());
        }
    }
    inner
}

fn unwrap_result_ok(raw: &str) -> Option<String> {
    let rest = raw
        .strip_prefix("Result<")
        .or_else(|| raw.split("::Result<").nth(1))?;
    let mut depth = 0usize;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => {
                if depth == 0 {
                    return Some(rest[..idx].trim().to_string());
                }
                depth -= 1;
            }
            ',' if depth == 0 => {
                return Some(rest[..idx].trim().to_string());
            }
            _ => {}
        }
    }
    None
}

fn unwrap_single_generic(raw: &str, wrapper: &str) -> Option<String> {
    let pref = format!("{wrapper}<");
    let inner = raw.trim().strip_prefix(&pref)?.strip_suffix('>')?;
    Some(inner.trim().to_string())
}

fn collect_axum_routes(
    rel_path: &str,
    block: &syn::Block,
    free_fns: &BTreeMap<String, (&syn::ItemFn, SourceLoc)>,
    out: &mut FileFacts,
) {
    let mut v = AxumRouteVisitor {
        rel_path,
        routes: Vec::new(),
    };
    v.visit_block(block);

    for (verb, path, handler_fn, route_loc) in v.routes {
        if path == "/"
            || path == "/health"
            || path == "/index.html"
            || path.starts_with("/graphql")
            || path.starts_with("/profile/")
            || path.starts_with("/local-storage")
        {
            continue;
        }
        let (params, loc) = if let Some((f, floc)) = free_fns.get(&handler_fn) {
            let mut ps = Vec::new();
            for inp in &f.sig.inputs {
                if let syn::FnArg::Typed(pt) = inp {
                    let ty = compact_tokens(&pt.ty);
                    if ty.starts_with("Path<") {
                        let inner = unwrap_single_generic(&ty, "Path").unwrap_or(ty);
                        ps.push(ParamModel {
                            name: "path".to_string(),
                            ty: inner,
                        });
                    }
                }
            }
            (ps, floc.clone())
        } else {
            (Vec::new(), route_loc)
        };
        out.entrypoints.push(EntrypointFact {
            name: format!("{verb} {path}"),
            kind: EntrypointKind::HttpRoute,
            owner_type: None,
            handler_fn,
            file: rel_path.to_string(),
            params,
            return_type: "Response".to_string(),
            events: Vec::new(),
            loc,
        });
    }
}

struct AxumRouteVisitor<'a> {
    rel_path: &'a str,
    routes: Vec<(String, String, String, SourceLoc)>,
}

impl<'ast> Visit<'ast> for AxumRouteVisitor<'_> {
    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        if mc.method == "route"
            && mc.args.len() >= 2
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(path_lit),
                ..
            }) = &mc.args[0]
        {
            let path = path_lit.value();
            let mut handlers = Vec::new();
            extract_axum_method_handlers(&mc.args[1], &mut handlers);
            let loc = span_loc(self.rel_path, mc);
            for (verb, hfn) in handlers {
                self.routes.push((verb, path.clone(), hfn, loc.clone()));
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn extract_axum_method_handlers(expr: &syn::Expr, out: &mut Vec<(String, String)>) {
    match expr {
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && let Some(verb_seg) = p.path.segments.last()
            {
                let verb = verb_seg.ident.to_string();
                if matches!(verb.as_str(), "get" | "post" | "put" | "delete" | "patch")
                    && let Some(arg) = c.args.first()
                    && let Some(hfn) = extract_fn_ident(arg)
                {
                    out.push((verb.to_ascii_uppercase(), hfn));
                }
            }
        }
        syn::Expr::MethodCall(mc) => {
            extract_axum_method_handlers(&mc.receiver, out);
            let verb = mc.method.to_string();
            if matches!(verb.as_str(), "get" | "post" | "put" | "delete" | "patch")
                && let Some(arg) = mc.args.first()
                && let Some(hfn) = extract_fn_ident(arg)
            {
                out.push((verb.to_ascii_uppercase(), hfn));
            }
        }
        _ => {}
    }
}

fn extract_fn_ident(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

fn extract_subscription_events(block: &syn::Block) -> Vec<String> {
    let mut v = SubEventVisitor::default();
    v.visit_block(block);
    v.events
}

#[derive(Default)]
struct SubEventVisitor {
    events: Vec<String>,
}

impl<'ast> Visit<'ast> for SubEventVisitor {
    fn visit_pat_tuple_struct(&mut self, p: &'ast syn::PatTupleStruct) {
        self.record(&p.path);
        syn::visit::visit_pat_tuple_struct(self, p);
    }

    fn visit_pat_struct(&mut self, p: &'ast syn::PatStruct) {
        self.record(&p.path);
        syn::visit::visit_pat_struct(self, p);
    }

    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        self.record(&p.path);
        syn::visit::visit_expr_path(self, p);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.scan_tokens(mac.tokens.clone());
        syn::visit::visit_macro(self, mac);
    }
}

impl SubEventVisitor {
    fn scan_tokens(&mut self, ts: proc_macro2::TokenStream) {
        let tts: Vec<proc_macro2::TokenTree> = ts.into_iter().collect();
        let mut i = 0;
        while i < tts.len() {
            if let proc_macro2::TokenTree::Group(g) = &tts[i] {
                self.scan_tokens(g.stream());
            } else if i + 3 < tts.len()
                && let proc_macro2::TokenTree::Ident(enum_id) = &tts[i]
                && let proc_macro2::TokenTree::Punct(p1) = &tts[i + 1]
                && let proc_macro2::TokenTree::Punct(p2) = &tts[i + 2]
                && let proc_macro2::TokenTree::Ident(var_id) = &tts[i + 3]
                && p1.as_char() == ':'
                && p2.as_char() == ':'
            {
                let en = enum_id.to_string();
                let vr = var_id.to_string();
                let is_variant = vr.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                if is_variant && en.ends_with("Event") {
                    let full = format!("{en}::{vr}");
                    if !self.events.contains(&full) {
                        self.events.push(full);
                    }
                }
            }
            i += 1;
        }
    }

    fn record(&mut self, path: &syn::Path) {
        if path.segments.len() >= 2 {
            let enum_seg = path.segments[path.segments.len() - 2].ident.to_string();
            let var_seg = path.segments[path.segments.len() - 1].ident.to_string();
            let is_variant = var_seg.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            if is_variant && enum_seg.ends_with("Event") {
                let full = format!("{enum_seg}::{var_seg}");
                if !self.events.contains(&full) {
                    self.events.push(full);
                }
            }
        }
    }
}
