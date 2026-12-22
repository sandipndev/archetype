use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    AuthzCheck, ParamModel, PermissionSetModel, ServiceMethodModel, ServiceModel,
    SurfaceMethodModel, SurfaceModel, Visibility,
};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, fn_return_type, is_cfg_test, span_loc, truncate, type_last_ident, vis_of,
};
use crate::effects::parse_mint_call;
use crate::{FileFacts, Hook, ParsedFile};

pub struct UseCaseHook;

impl Hook for UseCaseHook {
    fn id(&self) -> &'static str {
        "use-case"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let is_service_file =
            file.rel_path.ends_with("/service.rs") || file.rel_path == "src/service.rs";
        let is_surface_file = file.rel_path.ends_with("/lib.rs")
            || file.rel_path.ends_with("/mod.rs")
            || file.rel_path == "src/lib.rs";

        for item in &file.ast.items {
            if let syn::Item::Macro(m) = item
                && !is_cfg_test(&m.attrs)
                && m.mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "permission_set")
            {
                extract_permission_set(file, m, out);
            }
        }

        if is_service_file {
            extract_services(file, out);
        }
        if is_surface_file
            && !file.rel_path.contains("/effects/")
            && !file.rel_path.contains("/ledger/")
            && !file.rel_path.contains("/public/")
        {
            extract_surfaces(file, out);
        }
    }
}

fn extract_services(file: &ParsedFile<'_>, out: &mut FileFacts) {
    let mut services: BTreeMap<String, ServiceModel> = BTreeMap::new();

    for item in &file.ast.items {
        if let syn::Item::Struct(s) = item
            && !is_cfg_test(&s.attrs)
        {
            let name = s.ident.to_string();
            let fields = match &s.fields {
                syn::Fields::Named(n) => n
                    .named
                    .iter()
                    .map(|f| ParamModel {
                        name: f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default(),
                        ty: compact_tokens(&f.ty),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let has_service_shape = name.ends_with("Service")
                || fields.iter().any(|f| {
                    f.ty.contains("Repo") || f.ty.contains("Service") || f.ty.contains("Ledger")
                });
            if has_service_shape {
                out.source_locs.push((
                    format!("service:{}::{name}", file.crate_name),
                    span_loc(&file.rel_path, s),
                ));
                services.insert(
                    name.clone(),
                    ServiceModel {
                        name,
                        vis: vis_of(&s.vis),
                        fields,
                        methods: BTreeMap::new(),
                    },
                );
            }
        }
    }

    for item in &file.ast.items {
        let syn::Item::Impl(imp) = item else {
            continue;
        };
        if is_cfg_test(&imp.attrs) || imp.trait_.is_some() {
            continue;
        }
        let Some(self_name) = type_last_ident(&imp.self_ty) else {
            continue;
        };
        let Some(svc) = services.get_mut(&self_name) else {
            continue;
        };

        for impl_item in &imp.items {
            let syn::ImplItem::Fn(func) = impl_item else {
                continue;
            };
            if is_cfg_test(&func.attrs) {
                continue;
            }
            let fn_name = func.sig.ident.to_string();
            if matches!(fn_name.as_str(), "new" | "try_new" | "init") {
                continue;
            }
            let ctx_kind = detect_ctx_kind(&func.sig);
            let mut v = ServiceBodyVisitor::default();
            v.visit_block(&func.block);

            out.source_locs.push((
                format!("service_fn:{}::{self_name}::{fn_name}", file.crate_name),
                span_loc(&file.rel_path, func),
            ));

            svc.methods.insert(
                fn_name.clone(),
                ServiceMethodModel {
                    name: fn_name,
                    vis: vis_of(&func.vis),
                    is_async: func.sig.asyncness.is_some(),
                    ctx_kind,
                    return_type: fn_return_type(&func.sig),
                    authz_checks: v.authz_checks,
                    scopes: v.scopes,
                    steps: v.steps,
                    uses_io_permit: v.uses_io_permit || sig_takes_io_permit(&func.sig),
                    ledger_posts: v.ledger_posts,
                },
            );
        }
    }

    for (_, svc) in services {
        if !svc.methods.is_empty() {
            out.services.push(svc);
        }
    }
}

fn detect_ctx_kind(sig: &syn::Signature) -> Option<String> {
    for arg in &sig.inputs {
        if let syn::FnArg::Typed(pt) = arg {
            let ty = compact_tokens(&pt.ty);
            for kw in [
                "AuthedWriteCtx",
                "AuthedQueryCtx",
                "AuthedIoCtx",
                "WriteContext",
                "ReadContext",
                "IoContext",
                "DbCaller",
                "Caller",
                "AtomicOperation",
            ] {
                if ty.contains(kw) {
                    return Some(kw.to_string());
                }
            }
        }
    }
    None
}

fn sig_takes_io_permit(sig: &syn::Signature) -> bool {
    sig.inputs.iter().any(|arg| match arg {
        syn::FnArg::Typed(pt) => compact_tokens(&pt.ty).contains("IoPermit"),
        _ => false,
    })
}

#[derive(Default)]
struct ServiceBodyVisitor {
    authz_checks: Vec<AuthzCheck>,
    scopes: BTreeSet<String>,
    steps: Vec<String>,
    uses_io_permit: bool,
    ledger_posts: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ServiceBodyVisitor {
    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let syn::Pat::Type(pt) = &node.pat
            && let Some(scope_ty) = type_last_ident(&pt.ty)
            && scope_ty.ends_with("Scope")
        {
            self.scopes.insert(scope_ty);
        }
        syn::visit::visit_local(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let m = node.method.to_string();
        match m.as_str() {
            "check" => {
                if node.args.len() >= 2 {
                    self.authz_checks.push(AuthzCheck {
                        kind: "ctx.check".to_string(),
                        object: Some(truncate(&compact_tokens(&node.args[0]), 60)),
                        action: Some(truncate(&compact_tokens(&node.args[1]), 60)),
                        actor: None,
                    });
                    self.steps.push(format!(
                        "authz({}, {})",
                        truncate(&compact_tokens(&node.args[0]), 40),
                        truncate(&compact_tokens(&node.args[1]), 40)
                    ));
                }
            }
            "io_permit" => {
                self.uses_io_permit = true;
            }
            "post" | "post_all" => {
                let args_txt = compact_tokens(&node.args);
                if let Some(idx) = args_txt.find("templates::") {
                    let rest = &args_txt[idx + "templates::".len()..];
                    let code: String = rest
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !code.is_empty() {
                        self.ledger_posts.insert(code.clone());
                        self.steps.push(format!("ledger.post({code})"));
                    }
                }
            }
            "create_in_op" | "create_all_in_op" | "update_in_op" | "update_all_in_op" => {
                let recv = truncate(&compact_tokens(&node.receiver), 40);
                self.steps.push(format!("persist {recv}.{m}"));
            }
            "start_process" | "abandon_process" => {
                self.steps.push(format!("policy.{m}"));
            }
            "spawn_in_op" | "spawn_all_in_op" | "spawn_all_with_context_in_op" => {
                let recv = truncate(&compact_tokens(&node.receiver), 40);
                self.steps.push(format!("spawn {recv}"));
            }
            _ if m.starts_with("find_") || m.starts_with("maybe_find_") => {
                let recv = truncate(&compact_tokens(&node.receiver), 40);
                if recv.starts_with("self.") {
                    self.steps.push(format!("load {recv}.{m}"));
                }
            }
            _ if m.starts_with("assert_") || m.starts_with("check_") => {
                let recv = truncate(&compact_tokens(&node.receiver), 40);
                self.steps.push(format!("guard {recv}.{m}"));
            }
            _ => {}
        }
        syn::visit::visit_expr_method_call(self, node);
    }
}

fn extract_surfaces(file: &ParsedFile<'_>, out: &mut FileFacts) {
    let mut struct_vis: BTreeMap<String, Visibility> = BTreeMap::new();
    for item in &file.ast.items {
        if let syn::Item::Struct(s) = item {
            struct_vis.insert(s.ident.to_string(), vis_of(&s.vis));
        }
    }

    let mut surfaces: BTreeMap<String, SurfaceModel> = BTreeMap::new();
    for item in &file.ast.items {
        let syn::Item::Impl(imp) = item else {
            continue;
        };
        if is_cfg_test(&imp.attrs) || imp.trait_.is_some() {
            continue;
        }
        let Some(self_name) = type_last_ident(&imp.self_ty) else {
            continue;
        };

        for impl_item in &imp.items {
            let syn::ImplItem::Fn(func) = impl_item else {
                continue;
            };
            if is_cfg_test(&func.attrs) || func.sig.asyncness.is_none() {
                continue;
            }
            let fn_name = func.sig.ident.to_string();
            if matches!(fn_name.as_str(), "init" | "init_boxed" | "start_poll") {
                continue;
            }
            let takes_sub = func.sig.inputs.iter().any(|a| match a {
                syn::FnArg::Typed(pt) => {
                    let ty = compact_tokens(&pt.ty);
                    let pat = compact_tokens(&pt.pat);
                    pat == "sub" || ty.contains("SubjectOf") || ty == "Subject"
                }
                _ => false,
            });
            if !takes_sub {
                continue;
            }

            let mut v = SurfaceBodyVisitor::default();
            v.visit_block(&func.block);

            out.source_locs.push((
                format!("surface:{}::{self_name}::{fn_name}", file.crate_name),
                span_loc(&file.rel_path, func),
            ));

            let surf = surfaces
                .entry(self_name.clone())
                .or_insert_with(|| SurfaceModel {
                    name: self_name.clone(),
                    vis: struct_vis
                        .get(&self_name)
                        .copied()
                        .unwrap_or(Visibility::Pub),
                    methods: BTreeMap::new(),
                });

            surf.methods.insert(
                fn_name.clone(),
                SurfaceMethodModel {
                    name: fn_name,
                    vis: vis_of(&func.vis),
                    return_type: fn_return_type(&func.sig),
                    delegates_to: v.delegates_to,
                    authz_mints: v.authz_mints,
                },
            );
        }
    }

    for (_, s) in surfaces {
        out.surfaces.push(s);
    }
}

#[derive(Default)]
struct SurfaceBodyVisitor {
    delegates_to: Vec<String>,
    authz_mints: Vec<AuthzCheck>,
}

impl<'ast> Visit<'ast> for SurfaceBodyVisitor {
    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let m = node.method.to_string();
        if m.starts_with("mint_") {
            self.authz_mints.push(parse_mint_call(&m, &node.args));
        } else if m == "execute" {
            let recv = truncate(&compact_tokens(&node.receiver), 50);
            self.delegates_to.push(format!("effect {recv}"));
        } else if let syn::Expr::Field(f) = &*node.receiver
            && matches!(&*f.base, syn::Expr::Path(p) if p.path.is_ident("self"))
            && let syn::Member::Named(id) = &f.member
            && id != "use_case"
        {
            self.delegates_to.push(format!("{id}.{m}"));
        }
        syn::visit::visit_expr_method_call(self, node);
    }
}

fn extract_permission_set(file: &ParsedFile<'_>, m: &syn::ItemMacro, out: &mut FileFacts) {
    let raw = compact_tokens(&m.mac.tokens);
    let mut parts = raw.split(',');
    let Some(name_raw) = parts.next() else {
        return;
    };
    let name = name_raw.trim().trim_matches('"').to_string();
    let perms: Vec<String> = parts
        .map(|p| truncate(p.trim(), 80))
        .filter(|p| !p.is_empty())
        .collect();
    if !name.is_empty() {
        out.source_locs.push((
            format!("permission_set:{}::{name}", file.crate_name),
            span_loc(&file.rel_path, m),
        ));
        out.permission_sets.push(PermissionSetModel {
            name,
            permissions: perms,
        });
    }
}
