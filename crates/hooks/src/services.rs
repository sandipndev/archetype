use archetype_ir::{ParamModel, ServiceCtxKind, SourceLoc, Visibility};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, has_derive, is_cfg_test, is_fault_return_type, result_err_type, span_loc,
    type_last_ident, vis_of,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct ServiceHook;

#[derive(Debug, Clone)]
pub struct ServiceFieldFact {
    pub name: String,
    pub ty: String,
    pub core_ty: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ServiceDefFact {
    pub name: String,
    pub vis: Visibility,
    pub loc: SourceLoc,
    pub fields: Vec<ServiceFieldFact>,
    pub in_service_file: bool,
}

#[derive(Debug, Clone)]
pub struct ServiceImplFact {
    pub struct_name: String,
    pub impl_scope_bounds: Vec<String>,
    pub methods: Vec<ServiceMethodFact>,
}

#[derive(Debug, Clone)]
pub struct ServiceMethodFact {
    pub name: String,
    pub vis: Visibility,
    pub loc: SourceLoc,
    pub ctx_kind: ServiceCtxKind,
    pub params: Vec<ParamModel>,
    pub return_type: String,
    pub rejection: Option<String>,
    pub scope_bounds: Vec<String>,
    pub grants: Vec<String>,
    pub sub_effects: Vec<String>,
    pub flow: Vec<archetype_ir::FlowStmt>,
    pub is_query: bool,
}

impl Hook for ServiceHook {
    fn id(&self) -> &'static str {
        "domain-service"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let in_service_file = file.rel_path.ends_with("/service.rs")
            || file.rel_path == "service.rs"
            || file.rel_path.ends_with("_service.rs");

        let file_consts = crate::flow_ir::extract_file_consts(&file.ast);
        for item in &file.ast.items {
            match item {
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    let name = s.ident.to_string();
                    if !is_candidate_service_struct(&name, in_service_file, &s.attrs) {
                        continue;
                    }
                    let mut fields = Vec::new();
                    if let syn::Fields::Named(named) = &s.fields {
                        for f in &named.named {
                            let Some(ident) = &f.ident else {
                                continue;
                            };
                            let ty = compact_tokens(&f.ty);
                            if ty.contains("PhantomData") {
                                continue;
                            }
                            let core_ty = unwrap_dep_type_ident(&f.ty);
                            fields.push(ServiceFieldFact {
                                name: ident.to_string(),
                                ty,
                                core_ty,
                            });
                        }
                    }
                    out.service_defs.push(ServiceDefFact {
                        name,
                        vis: vis_of(&s.vis),
                        loc: span_loc(&file.rel_path, s),
                        fields,
                        in_service_file,
                    });
                }
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) && imp.trait_.is_none() => {
                    let Some(struct_name) = type_last_ident(&imp.self_ty) else {
                        continue;
                    };
                    let direct_match = struct_name.ends_with("Service") || in_service_file;
                    if !direct_match && is_excluded_non_service_name(&struct_name) {
                        continue;
                    }
                    let impl_scope_bounds = extract_scope_bounds(&imp.generics);
                    let mut methods = Vec::new();
                    for it in &imp.items {
                        let syn::ImplItem::Fn(m) = it else {
                            continue;
                        };
                        if is_cfg_test(&m.attrs) {
                            continue;
                        }
                        if let Some(mf) = extract_service_method(&file.rel_path, m, &file_consts) {
                            methods.push(mf);
                        }
                    }
                    let has_ctx = methods.iter().any(|m| {
                        matches!(m.ctx_kind, ServiceCtxKind::Write | ServiceCtxKind::Query)
                    });
                    if !methods.is_empty() && (direct_match || has_ctx) {
                        out.service_impls.push(ServiceImplFact {
                            struct_name,
                            impl_scope_bounds,
                            methods,
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

fn is_excluded_non_service_name(name: &str) -> bool {
    const EXCLUDED_SUFFIXES: &[&str] = &[
        "Config",
        "Error",
        "Fault",
        "Rejection",
        "Builder",
        "Args",
        "Input",
        "Output",
        "Event",
        "Publisher",
        "Repo",
        "Params",
        "Filters",
        "Scope",
        "Spawner",
        "Client",
        "Store",
        "Cache",
        "State",
        "Row",
        "Record",
        "Item",
        "Result",
        "Response",
        "Request",
        "Inner",
        "Ledger",
        "Effect",
        "Job",
        "Sweep",
        "Projection",
        "Consumer",
        "Handler",
        "Resolver",
        "View",
        "Query",
        "Mutation",
    ];
    EXCLUDED_SUFFIXES.iter().any(|s| name.ends_with(s))
}

fn is_candidate_service_struct(
    name: &str,
    in_service_file: bool,
    attrs: &[syn::Attribute],
) -> bool {
    if has_derive(attrs, "EsEntity")
        || has_derive(attrs, "EsRepo")
        || has_derive(attrs, "EsEvent")
        || has_derive(attrs, "Builder")
        || has_derive(attrs, "Rejection")
        || has_derive(attrs, "Serialize")
        || has_derive(attrs, "Deserialize")
    {
        return false;
    }
    if name.ends_with("Service") {
        return true;
    }
    if in_service_file {
        return !is_excluded_non_service_name(name) && !name.ends_with("Handle");
    }
    // Outside `service.rs`, still capture candidate structs (like `AccountingCalendar` or
    // `PolicyHandle`) so the linker can promote those with domain execution-context methods.
    !is_excluded_non_service_name(name)
}

fn extract_service_method(
    rel_path: &str,
    m: &syn::ImplItemFn,
    file_consts: &std::collections::BTreeMap<String, String>,
) -> Option<ServiceMethodFact> {
    let name = m.sig.ident.to_string();
    // Skip constructors, builders, and host-registration wiring boilerplate
    if matches!(name.as_str(), "new" | "init" | "default")
        || name.starts_with("from_")
        || name.starts_with("with_")
        || name.starts_with("register_")
    {
        return None;
    }
    // Must be a &self / &mut self / self method
    let has_receiver = m
        .sig
        .inputs
        .first()
        .is_some_and(|arg| matches!(arg, syn::FnArg::Receiver(_)));
    if !has_receiver {
        return None;
    }
    // Skip plain field getters (0 non-self params, single field/clone expr)
    if m.sig.inputs.len() == 1 && is_plain_field_getter(&m.block) {
        return None;
    }

    let mut ctx_kind = ServiceCtxKind::None;
    let mut params = Vec::new();
    for input in &m.sig.inputs {
        let syn::FnArg::Typed(pt) = input else {
            continue;
        };
        let ty_str = compact_tokens(&pt.ty);
        if let Some(detected) = detect_ctx_kind(&ty_str) {
            if ctx_kind == ServiceCtxKind::None || detected == ServiceCtxKind::Write {
                ctx_kind = detected;
            }
            continue;
        }
        let pname = compact_tokens(&pt.pat);
        let clean_name = pname
            .strip_prefix("mut ")
            .unwrap_or(&pname)
            .trim()
            .to_string();
        params.push(ParamModel {
            name: clean_name,
            ty: ty_str,
        });
    }

    let return_type = match &m.sig.output {
        syn::ReturnType::Default => "()".to_string(),
        syn::ReturnType::Type(_, ty) => compact_tokens(ty),
    };
    let rejection = extract_rejection_type(&return_type);
    let scope_bounds = extract_scope_bounds(&m.sig.generics);

    let mut body_visitor = ServiceBodyVisitor::default();
    body_visitor.visit_block(&m.block);
    body_visitor.grants.sort();
    body_visitor.grants.dedup();

    let is_query = match ctx_kind {
        ServiceCtxKind::Query => true,
        ServiceCtxKind::Write | ServiceCtxKind::Io | ServiceCtxKind::Caller => false,
        ServiceCtxKind::None => is_query_like_name(&name),
    };

    let is_fault = is_fault_return_type(&return_type);
    let flow = crate::flow_ir::lower_block(&m.block, is_fault, file_consts);

    Some(ServiceMethodFact {
        name,
        vis: vis_of(&m.vis),
        loc: span_loc(rel_path, m),
        ctx_kind,
        params,
        return_type,
        rejection,
        scope_bounds,
        grants: body_visitor.grants,
        sub_effects: body_visitor.sub_effects,
        flow,
        is_query,
    })
}

fn detect_ctx_kind(ty: &str) -> Option<ServiceCtxKind> {
    if ty.contains("AuthedWriteCtx")
        || ty.contains("WriteContext")
        || ty.contains("InternalWriteCtx")
        || ty.contains("AtomicOperation")
        || ty.contains("DbOp")
    {
        return Some(ServiceCtxKind::Write);
    }
    if ty.contains("AuthedQueryCtx") || ty.contains("QueryContext") || ty.contains("ReadContext") {
        return Some(ServiceCtxKind::Query);
    }
    if ty.contains("AuthedIoCtx") || ty.contains("IoContext") || ty.contains("IoPermit") {
        return Some(ServiceCtxKind::Io);
    }
    if ty.contains("DbCaller") || ty.contains("Caller<") || ty.ends_with("Caller") {
        return Some(ServiceCtxKind::Caller);
    }
    None
}

fn is_query_like_name(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "find_",
        "maybe_find_",
        "list_",
        "get_",
        "has_",
        "is_",
        "count_",
        "load_",
        "fetch_",
        "check_",
        "query_",
        "search_",
        "resolve_",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_plain_field_getter(block: &syn::Block) -> bool {
    if block.stmts.len() != 1 {
        return false;
    }
    let expr = match &block.stmts[0] {
        syn::Stmt::Expr(e, None) => e,
        _ => return false,
    };
    is_self_field_expr(expr)
}

fn is_self_field_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Reference(r) => is_self_field_expr(&r.expr),
        syn::Expr::Field(f) => match &*f.base {
            syn::Expr::Path(p) => p.path.is_ident("self"),
            other => is_self_field_expr(other),
        },
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            matches!(m.as_str(), "clone" | "as_ref" | "deref")
                && mc.args.is_empty()
                && is_self_field_expr(&mc.receiver)
        }
        syn::Expr::Paren(p) => is_self_field_expr(&p.expr),
        _ => false,
    }
}

fn extract_rejection_type(ret: &str) -> Option<String> {
    let err = result_err_type(ret)?
        .trim()
        .trim_end_matches(',')
        .trim();
    if err.is_empty() {
        return None;
    }
    // Check fault after stripping trailing comma
    let err_last = err.rsplit("::").next().unwrap_or(err).trim();
    let err_base = err_last.split('<').next().unwrap_or(err_last).trim();
    if err_base == "Fatal" || err_base.ends_with("Fault") || is_fault_return_type(ret) {
        return None;
    }
    // Unwrap WithDenied<...> if present
    let inner = unwrap_named_generic(err, "WithDenied")
        .unwrap_or(err)
        .trim()
        .trim_end_matches(',')
        .trim();
    // Unwrap *Fail<R> / Fail<R, ...> / UseCaseFail<R>
    if let Some(fail_inner) = unwrap_fail_rejection(inner) {
        let trimmed = fail_inner.trim().trim_end_matches(',').trim();
        if trimmed.is_empty() || trimmed == "Infallible" || trimmed == "!" {
            return None;
        }
        return Some(trimmed.to_string());
    }
    // Non-fault domain error enum / rejection struct
    let last = inner.rsplit("::").next().unwrap_or(inner).trim();
    let base = last.split('<').next().unwrap_or(last).trim();
    if base.ends_with("Fault")
        || base == "Fatal"
        || base == "EsEntityError"
        || base == "HostFault"
        || base == "UseCaseFault"
    {
        return None;
    }
    Some(inner.to_string())
}

fn unwrap_named_generic<'a>(ty: &'a str, wrapper: &str) -> Option<&'a str> {
    let trimmed = ty.trim();
    let idx = trimmed.find(&format!("{wrapper}<"))?;
    let start = idx + wrapper.len() + 1;
    let rest = trimmed.get(start..)?.strip_suffix('>')?;
    Some(rest.trim())
}

fn unwrap_fail_rejection(ty: &str) -> Option<&str> {
    let trimmed = ty.trim();
    let open = trimmed.find('<')?;
    let head = trimmed[..open].trim();
    let head_last = head.rsplit("::").next().unwrap_or(head).trim();
    if head_last != "Fail" && !head_last.ends_with("Fail") {
        return None;
    }
    let inner = trimmed[open + 1..].strip_suffix('>')?;
    // First type argument before top-level comma
    let mut depth = 0usize;
    for (i, ch) in inner.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return Some(inner[..i].trim()),
            _ => {}
        }
    }
    Some(inner.trim())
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

fn unwrap_dep_type_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => unwrap_dep_type_ident(&r.elem),
        syn::Type::Paren(p) => unwrap_dep_type_ident(&p.elem),
        syn::Type::Group(g) => unwrap_dep_type_ident(&g.elem),
        syn::Type::Path(p) => {
            let seg = p.path.segments.last()?;
            let name = seg.ident.to_string();
            if matches!(
                name.as_str(),
                "Arc" | "Box" | "Option" | "RwLock" | "Mutex" | "Rc"
            ) && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
            {
                for arg in &ab.args {
                    if let syn::GenericArgument::Type(inner) = arg {
                        return unwrap_dep_type_ident(inner);
                    }
                }
            }
            if p.path.segments.len() >= 2 {
                let first = p.path.segments[0].ident.to_string();
                if !matches!(first.as_str(), "self" | "super" | "crate" | "std" | "core") {
                    return Some(format!("{}::{}", first.replace('_', "-"), name));
                }
            }
            Some(name)
        }
        _ => None,
    }
}

#[derive(Default)]
struct ServiceBodyVisitor {
    grants: Vec<String>,
    sub_effects: Vec<String>,
}

impl<'ast> Visit<'ast> for ServiceBodyVisitor {
    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        let mname = mc.method.to_string();
        if mname == "attach_grant"
            && let Some(tf) = &mc.turbofish
        {
            for arg in &tf.args {
                if let syn::GenericArgument::Type(ty) = arg {
                    let s = compact_tokens(ty);
                    if !s.is_empty() {
                        self.grants.push(s);
                    }
                }
            }
        } else if mname == "call"
            && let Some(first_arg) = mc.args.first()
            && let Some(eff) = extract_effect_ctor_name(first_arg)
            && !self.sub_effects.contains(&eff)
        {
            self.sub_effects.push(eff);
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn extract_effect_ctor_name(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => extract_effect_ctor_name(&r.expr),
        syn::Expr::Paren(p) => extract_effect_ctor_name(&p.expr),
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
            {
                let last = p.path.segments.last()?.ident.to_string();
                if matches!(last.as_str(), "new" | "default") {
                    let prev = &p.path.segments[p.path.segments.len() - 2];
                    return Some(prev.ident.to_string());
                }
            }
            None
        }
        syn::Expr::Struct(s) => s.path.segments.last().map(|seg| seg.ident.to_string()),
        _ => None,
    }
}
