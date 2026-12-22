use archetype_ir::DecisionPolicyModel;

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, truncate, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

pub struct DecisionPolicyHook;

impl Hook for DecisionPolicyHook {
    fn id(&self) -> &'static str {
        "decision-policy"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let mut conclusion_data: Option<ConclusionInfo> = None;
        let mut def_data: Option<DefinitionInfo> = None;

        for item in &file.ast.items {
            let syn::Item::Impl(imp) = item else {
                continue;
            };
            if is_cfg_test(&imp.attrs) {
                continue;
            }
            let Some((_, trait_path, _)) = &imp.trait_ else {
                continue;
            };
            let trait_name = trait_path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            let Some(self_name) = type_last_ident(&imp.self_ty) else {
                continue;
            };

            if trait_name == "ProcessConclusion" {
                let mut info = ConclusionInfo {
                    conclusion_enum: self_name,
                    process_type: String::new(),
                    hold_enum: None,
                    precedence: Vec::new(),
                    reason_rules: Vec::new(),
                    loc: span_loc(&file.rel_path, imp),
                };
                for ii in &imp.items {
                    match ii {
                        syn::ImplItem::Type(t) if t.ident == "Hold" => {
                            info.hold_enum = type_last_ident(&t.ty);
                        }
                        syn::ImplItem::Const(c) if c.ident == "PROCESS_TYPE" => {
                            info.process_type = extract_from_static_arg(&c.expr)
                                .unwrap_or_else(|| truncate(&compact_tokens(&c.expr), 60));
                        }
                        syn::ImplItem::Const(c) if c.ident == "STRONGEST_FIRST" => {
                            info.precedence = extract_array_items(&c.expr);
                        }
                        syn::ImplItem::Fn(f) if f.sig.ident == "reason_requirement" => {
                            info.reason_rules = extract_reason_arms(&f.block);
                        }
                        _ => {}
                    }
                }
                conclusion_data = Some(info);
            } else if trait_name == "ProcessDefinition" {
                let mut info = DefinitionInfo {
                    definition_struct: self_name,
                    variables: Vec::new(),
                    signals: Vec::new(),
                    opens_case: false,
                    loc: span_loc(&file.rel_path, imp),
                };
                for ii in &imp.items {
                    match ii {
                        syn::ImplItem::Const(c) if c.ident == "VARIABLES" => {
                            info.variables = extract_array_items(&c.expr);
                        }
                        syn::ImplItem::Const(c) if c.ident == "SIGNALS" => {
                            info.signals = extract_array_items(&c.expr);
                        }
                        syn::ImplItem::Fn(f) if f.sig.ident == "open_case" => {
                            let body = compact_tokens(&f.block);
                            info.opens_case = body.contains("open(");
                        }
                        _ => {}
                    }
                }
                def_data = Some(info);
            }
        }

        if conclusion_data.is_some() || def_data.is_some() {
            let process_type = conclusion_data
                .as_ref()
                .map(|c| c.process_type.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    def_data
                        .as_ref()
                        .map(|d| d.definition_struct.clone())
                        .unwrap_or_else(|| "unknown".to_string())
                });

            let loc = conclusion_data
                .as_ref()
                .map(|c| c.loc.clone())
                .or_else(|| def_data.as_ref().map(|d| d.loc.clone()));

            if let Some(loc) = loc {
                out.source_locs
                    .push((format!("policy:{}::{process_type}", file.crate_name), loc));
            }

            out.policies.push(DecisionPolicyModel {
                process_type,
                definition_struct: def_data.as_ref().map(|d| d.definition_struct.clone()),
                conclusion_enum: conclusion_data.as_ref().map(|c| c.conclusion_enum.clone()),
                hold_enum: conclusion_data.as_ref().and_then(|c| c.hold_enum.clone()),
                variables: def_data
                    .as_ref()
                    .map(|d| d.variables.clone())
                    .unwrap_or_default(),
                signals: def_data
                    .as_ref()
                    .map(|d| d.signals.clone())
                    .unwrap_or_default(),
                precedence: conclusion_data
                    .as_ref()
                    .map(|c| c.precedence.clone())
                    .unwrap_or_default(),
                holds: Vec::new(),
                reason_rules: conclusion_data
                    .as_ref()
                    .map(|c| c.reason_rules.clone())
                    .unwrap_or_default(),
                opens_case: def_data.as_ref().is_some_and(|d| d.opens_case),
            });
        }
    }
}

struct ConclusionInfo {
    conclusion_enum: String,
    process_type: String,
    hold_enum: Option<String>,
    precedence: Vec<String>,
    reason_rules: Vec<String>,
    loc: archetype_ir::SourceLoc,
}

struct DefinitionInfo {
    definition_struct: String,
    variables: Vec<String>,
    signals: Vec<String>,
    opens_case: bool,
    loc: archetype_ir::SourceLoc,
}

fn extract_from_static_arg(expr: &syn::Expr) -> Option<String> {
    if let syn::Expr::Call(c) = expr
        && let Some(first) = c.args.first()
        && let syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) = first
    {
        return Some(s.value());
    }
    None
}

fn extract_array_items(expr: &syn::Expr) -> Vec<String> {
    match expr {
        syn::Expr::Reference(r) => extract_array_items(&r.expr),
        syn::Expr::Array(arr) => arr
            .elems
            .iter()
            .map(|e| truncate(&compact_tokens(e), 80))
            .collect(),
        _ => Vec::new(),
    }
}

fn extract_reason_arms(block: &syn::Block) -> Vec<String> {
    let mut rules = Vec::new();
    for stmt in &block.stmts {
        if let syn::Stmt::Expr(syn::Expr::Match(m), _) = stmt {
            for arm in &m.arms {
                let pat = compact_tokens(&arm.pat);
                let body = compact_tokens(&arm.body);
                rules.push(format!(
                    "{} => {}",
                    pat.rsplit("::").next().unwrap_or(&pat),
                    body.rsplit("::").next().unwrap_or(&body)
                ));
            }
        }
    }
    rules
}
