use std::collections::BTreeMap;

use archetype_ir::{IngressRoute, Layer};
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, truncate, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

pub struct GraphqlHook;

impl Hook for GraphqlHook {
    fn id(&self) -> &'static str {
        "graphql"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.layer != Layer::Ingress {
            return;
        }

        let mut payload_rejections: BTreeMap<String, String> = BTreeMap::new();
        for item in &file.ast.items {
            if let syn::Item::Macro(m) = item
                && !is_cfg_test(&m.attrs)
                && m.mac
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "mutation_union_payload")
            {
                let raw = compact_tokens(&m.mac.tokens);
                if let Some((payload_ty, rej_ty)) = parse_mutation_union_payload(&raw) {
                    payload_rejections.insert(payload_ty, rej_ty);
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
            let is_gql_object = imp.attrs.iter().any(|a| {
                a.path()
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "Object" || s.ident == "Subscription")
            });
            if !is_gql_object {
                continue;
            }
            let Some(owner) = type_last_ident(&imp.self_ty) else {
                continue;
            };
            let op_kind = if owner.contains("Mutation") {
                "mutation"
            } else if owner.contains("Query") {
                "query"
            } else if owner.contains("Subscription") {
                "subscription"
            } else {
                continue;
            };

            for impl_item in &imp.items {
                let syn::ImplItem::Fn(func) = impl_item else {
                    continue;
                };
                if is_cfg_test(&func.attrs) {
                    continue;
                }
                let op_name = func.sig.ident.to_string();
                let ret = match &func.sig.output {
                    syn::ReturnType::Type(_, ty) => compact_tokens(ty),
                    syn::ReturnType::Default => String::new(),
                };
                let rejection_family = payload_rejections
                    .iter()
                    .find(|(payload_ty, _)| ret.contains(payload_ty.as_str()))
                    .map(|(_, rej)| rej.clone());

                let mut targets = Vec::new();
                collect_app_calls(&func.block, &mut targets);

                out.source_locs.push((
                    format!("route:{}::{op_kind}::{op_name}", file.crate_name),
                    span_loc(&file.rel_path, func),
                ));
                out.routes.push(IngressRoute {
                    server_crate: file.crate_name.clone(),
                    op_kind: op_kind.to_string(),
                    op_name,
                    target_calls: targets,
                    rejection_family,
                });
            }
        }
    }
}

fn parse_mutation_union_payload(raw: &str) -> Option<(String, String)> {
    let payload_ty = raw
        .split([',', '{', ' '])
        .find(|s| !s.is_empty() && s.chars().next().is_some_and(|c| c.is_uppercase()))?
        .to_string();
    let idx = raw.find("rejection:")?;
    let rest = raw[idx + "rejection:".len()..].trim();
    let rej_ty: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
        .collect();
    let short = rej_ty.rsplit("::").next().unwrap_or(&rej_ty).to_string();
    (!short.is_empty()).then_some((payload_ty, short))
}

fn collect_app_calls(block: &syn::Block, out: &mut Vec<String>) {
    struct AppCallVisitor<'a>(&'a mut Vec<String>);
    impl<'ast> Visit<'ast> for AppCallVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            let full = compact_tokens(node);
            if full.starts_with("app.") && !node.args.is_empty() {
                let chain = extract_call_chain(node);
                if !chain.is_empty() && !self.0.contains(&chain) {
                    self.0.push(truncate(&chain, 80));
                }
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }
    AppCallVisitor(out).visit_block(block);
}

fn extract_call_chain(node: &syn::ExprMethodCall) -> String {
    fn walk(expr: &syn::Expr, parts: &mut Vec<String>) -> bool {
        match expr {
            syn::Expr::Path(p) if p.path.is_ident("app") => {
                parts.push("app".to_string());
                true
            }
            syn::Expr::MethodCall(mc) => {
                if walk(&mc.receiver, parts) {
                    parts.push(mc.method.to_string());
                    true
                } else {
                    false
                }
            }
            syn::Expr::Field(f) => {
                if walk(&f.base, parts) {
                    parts.push(compact_tokens(&f.member));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    let mut parts = Vec::new();
    if walk(&node.receiver, &mut parts) {
        parts.push(node.method.to_string());
        parts.join(".")
    } else {
        String::new()
    }
}
