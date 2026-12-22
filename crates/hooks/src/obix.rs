use archetype_ir::{
    EventProjection, EventVariantModel, ParamModel, PublicEventModule, PublisherModel,
};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, has_derive, is_cfg_test, span_loc, truncate, type_last_ident,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct ObixHook;

impl Hook for ObixHook {
    fn id(&self) -> &'static str {
        "obix"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        for item in &file.ast.items {
            match item {
                syn::Item::Enum(e) if !is_cfg_test(&e.attrs) => {
                    if has_derive(&e.attrs, "OutboxEvent") {
                        extract_unified_outbox_enum(file, e, out);
                    } else if e.ident.to_string().ends_with("Event")
                        && (file.rel_path.contains("/public/")
                            || file.rel_path.ends_with("/event.rs"))
                    {
                        extract_module_public_event_enum(file, e, out);
                    }
                }
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) && imp.trait_.is_none() => {
                    if file.rel_path.ends_with("publisher.rs")
                        || type_last_ident(&imp.self_ty).is_some_and(|n| n.ends_with("Publisher"))
                    {
                        extract_publisher_impl(file, imp, out);
                    }
                }
                _ => {}
            }
        }
    }
}

fn extract_unified_outbox_enum(file: &ParsedFile<'_>, e: &syn::ItemEnum, out: &mut FileFacts) {
    for v in &e.variants {
        let target_ty = match &v.fields {
            syn::Fields::Unnamed(u) => u.unnamed.first().and_then(|f| type_last_ident(&f.ty)),
            _ => None,
        };
        if let Some(ev_enum) = target_ty {
            out.source_locs.push((
                format!("public_module:{}", v.ident),
                span_loc(&file.rel_path, v),
            ));
            out.public_event_modules.push(PublicEventModule {
                module_tag: v.ident.to_string(),
                event_enum: ev_enum,
                variants: Vec::new(),
            });
        }
    }
}

fn extract_module_public_event_enum(file: &ParsedFile<'_>, e: &syn::ItemEnum, out: &mut FileFacts) {
    let name = e.ident.to_string();
    let variants: Vec<EventVariantModel> = e
        .variants
        .iter()
        .map(|v| {
            let fields = match &v.fields {
                syn::Fields::Named(n) => n
                    .named
                    .iter()
                    .map(|f| ParamModel {
                        name: f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default(),
                        ty: compact_tokens(&f.ty),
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
            EventVariantModel {
                name: v.ident.to_string(),
                fields,
            }
        })
        .collect();

    if !variants.is_empty() {
        out.source_locs.push((
            format!("public_event_enum:{}::{name}", file.crate_name),
            span_loc(&file.rel_path, e),
        ));
        out.public_event_modules.push(PublicEventModule {
            module_tag: file.crate_name.clone(),
            event_enum: name,
            variants,
        });
    }
}

fn extract_publisher_impl(file: &ParsedFile<'_>, imp: &syn::ItemImpl, out: &mut FileFacts) {
    let Some(pub_name) = type_last_ident(&imp.self_ty) else {
        return;
    };
    let mut mappings = Vec::new();
    let mut target_enum = None;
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

        // Detect `use SomeEvent::*;` wildcard imports and local helper closures inside the fn body
        let mut glob_event_enum: Option<String> = None;
        let mut closure_targets: std::collections::BTreeMap<String, Vec<(String, String)>> =
            std::collections::BTreeMap::new();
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
                        let targets = extract_target_event_variants(&init.expr, &closure_targets);
                        if !targets.is_empty() {
                            closure_targets.insert(pi.ident.to_string(), targets);
                        }
                    }
                }
                _ => {}
            }
        }

        struct PubMatchVisitor<'a> {
            mappings: &'a mut Vec<EventProjection>,
            target_enum: &'a mut Option<String>,
            glob_event_enum: Option<&'a str>,
            closure_targets: &'a std::collections::BTreeMap<String, Vec<(String, String)>>,
        }
        impl<'ast> Visit<'ast> for PubMatchVisitor<'_> {
            fn visit_arm(&mut self, arm: &'ast syn::Arm) {
                if let Some((src_ev, guard)) =
                    extract_source_pat(&arm.pat, arm.guard.as_ref(), self.glob_event_enum)
                {
                    let targets = extract_target_event_variants(&arm.body, self.closure_targets);
                    for (t_enum, t_var) in targets {
                        if self.target_enum.is_none() {
                            *self.target_enum = Some(t_enum.clone());
                        }
                        let proj = EventProjection {
                            source_event: src_ev.clone(),
                            guard: guard.clone(),
                            target_event: format!("{t_enum}::{t_var}"),
                        };
                        if !self.mappings.contains(&proj) {
                            self.mappings.push(proj);
                        }
                    }
                }
                syn::visit::visit_arm(self, arm);
            }
        }
        PubMatchVisitor {
            mappings: &mut mappings,
            target_enum: &mut target_enum,
            glob_event_enum: glob_event_enum.as_deref(),
            closure_targets: &closure_targets,
        }
        .visit_block(&func.block);
    }

    if !mappings.is_empty() {
        out.source_locs.push((
            format!("publisher:{}::{pub_name}", file.crate_name),
            span_loc(&file.rel_path, imp),
        ));
        out.publishers.push(PublisherModel {
            name: pub_name,
            target_event_enum: target_enum,
            channel,
            mappings,
        });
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

fn extract_source_pat(
    pat: &syn::Pat,
    guard: Option<&(syn::Token![if], Box<syn::Expr>)>,
    glob_event_enum: Option<&str>,
) -> Option<(String, Option<String>)> {
    let mut pat_guard = guard.map(|(_, g)| truncate(&compact_tokens(g), 240));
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

fn extract_target_event_variants(
    expr: &syn::Expr,
    closure_targets: &std::collections::BTreeMap<String, Vec<(String, String)>>,
) -> Vec<(String, String)> {
    let mut res = Vec::new();
    struct TargetVisitor<'a> {
        res: &'a mut Vec<(String, String)>,
        closure_targets: &'a std::collections::BTreeMap<String, Vec<(String, String)>>,
    }
    impl<'ast> Visit<'ast> for TargetVisitor<'_> {
        fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
            if let syn::Expr::Path(p) = &*node.func {
                let n = p.path.segments.len();
                if n >= 2 {
                    let en = p.path.segments[n - 2].ident.to_string();
                    let vr = p.path.segments[n - 1].ident.to_string();
                    if en.ends_with("Event") && !self.res.iter().any(|(e, v)| e == &en && v == &vr)
                    {
                        self.res.push((en, vr));
                    }
                } else if n == 1 {
                    let fn_ident = p.path.segments[0].ident.to_string();
                    if let Some(targets) = self.closure_targets.get(&fn_ident) {
                        for (en, vr) in targets {
                            if !self.res.iter().any(|(e, v)| e == en && v == vr) {
                                self.res.push((en.clone(), vr.clone()));
                            }
                        }
                    }
                }
            }
            syn::visit::visit_expr_call(self, node);
        }
    }
    TargetVisitor {
        res: &mut res,
        closure_targets,
    }
    .visit_expr(expr);
    res
}
