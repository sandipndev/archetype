use std::collections::BTreeMap;

use archetype_ir::PlanPhase;
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, extract_str_lit, is_cfg_test, span_loc};
use crate::{FileFacts, Hook, ParsedFile};

pub struct PlansHook;

impl Hook for PlansHook {
    fn id(&self) -> &'static str {
        "plans"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.rel_path.ends_with("eod_plan.rs") {
            extract_eod_plan(file, out);
        } else if file.rel_path.ends_with("pii_erasure_plan.rs") {
            extract_pii_plan(file, out);
        }
    }
}

fn extract_eod_plan(file: &ParsedFile<'_>, out: &mut FileFacts) {
    let mut phases: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut all_names: Vec<String> = Vec::new();

    for item in &file.ast.items {
        let syn::Item::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) || func.sig.ident != "build_eod_plan" {
            continue;
        }
        for arg in &func.sig.inputs {
            if let syn::FnArg::Typed(pt) = arg {
                let name = compact_tokens(&pt.pat);
                all_names.push(name.clone());
                phases.entry(name).or_default();
            }
        }
        struct AfterVisitor<'a>(&'a mut BTreeMap<String, Vec<String>>);
        impl<'ast> Visit<'ast> for AfterVisitor<'_> {
            fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
                if node.method == "after"
                    && let syn::Expr::Path(p) = &*node.receiver
                    && let Some(phase_name) = p.path.get_ident().map(|i| i.to_string())
                {
                    let deps = extract_ident_refs(&node.args);
                    self.0.entry(phase_name).or_default().extend(deps);
                }
                syn::visit::visit_expr_method_call(self, node);
            }
        }
        AfterVisitor(&mut phases).visit_block(&func.block);
        let loc = span_loc(&file.rel_path, func);
        for name in all_names.drain(..) {
            let after = phases.remove(&name).unwrap_or_default();
            out.source_locs
                .push((format!("plan:eod::{name}"), loc.clone()));
            out.eod_phases.push(PlanPhase {
                name,
                after,
                backing: None,
            });
        }
    }
}

fn extract_pii_plan(file: &ParsedFile<'_>, out: &mut FileFacts) {
    for item in &file.ast.items {
        let syn::Item::Fn(func) = item else {
            continue;
        };
        if is_cfg_test(&func.attrs) || func.sig.ident != "build_pii_erasure_plan" {
            continue;
        }
        let loc = span_loc(&file.rel_path, func);
        for stmt in &func.block.stmts {
            let syn::Stmt::Local(local) = stmt else {
                continue;
            };
            let Some(init) = &local.init else {
                continue;
            };
            let raw = compact_tokens(&init.expr);
            if !raw.contains("PiiErasurePhase::new") {
                continue;
            }
            let var_name = compact_tokens(&local.pat);
            let mut after = Vec::new();
            let mut phase_label = var_name.clone();
            if let syn::Expr::MethodCall(mc) = &*init.expr
                && mc.method == "after"
            {
                after = extract_ident_refs(&mc.args);
                if let syn::Expr::Call(c) = &*mc.receiver
                    && let Some(first) = c.args.first().and_then(extract_str_lit)
                {
                    phase_label = first;
                }
            } else if let syn::Expr::Call(c) = &*init.expr
                && let Some(first) = c.args.first().and_then(extract_str_lit)
            {
                phase_label = first;
            }
            out.source_locs
                .push((format!("plan:pii::{phase_label}"), loc.clone()));
            out.pii_erasure_phases.push(PlanPhase {
                name: phase_label,
                after,
                backing: Some(var_name),
            });
        }
    }
}

fn extract_ident_refs(
    args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
) -> Vec<String> {
    let mut deps = Vec::new();
    struct RefVisitor<'a>(&'a mut Vec<String>);
    impl<'ast> Visit<'ast> for RefVisitor<'_> {
        fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
            if let Some(id) = node.path.get_ident() {
                let s = id.to_string();
                if !self.0.contains(&s) {
                    self.0.push(s);
                }
            }
        }
    }
    for a in args {
        RefVisitor(&mut deps).visit_expr(a);
    }
    deps
}
