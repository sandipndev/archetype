use archetype_ir::{LedgerLegModel, LedgerPurposeModel, LedgerTemplateModel, Visibility};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, extract_const_or_str, generic_type_args, is_cfg_test, span_loc, truncate,
    type_last_ident,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct CalaHook;

impl Hook for CalaHook {
    fn id(&self) -> &'static str {
        "cala"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        for item in &file.ast.items {
            match item {
                syn::Item::Macro(m) if !is_cfg_test(&m.attrs) => {
                    if m.mac
                        .path
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "purposes")
                    {
                        extract_purposes_macro(file, m, out);
                    }
                }
                syn::Item::Const(c) if !is_cfg_test(&c.attrs) => {
                    if type_last_ident(&c.ty).is_some_and(|n| n == "TemplateFamily") {
                        if let Some(tpl) = extract_template_family(c) {
                            out.source_locs.push((
                                format!("ledger_template:{}::{}", file.crate_name, tpl.code),
                                span_loc(&file.rel_path, c),
                            ));
                            out.ledger_templates.push(tpl);
                        }
                    }
                }
                _ => {}
            }
        }

        extract_legacy_tx_templates(file, out);
    }
}

fn extract_purposes_macro(file: &ParsedFile<'_>, m: &syn::ItemMacro, out: &mut FileFacts) {
    let raw = compact_tokens(&m.mac.tokens);
    let loc = span_loc(&file.rel_path, m);
    for entry in raw.split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = entry.split_once(':') else {
            continue;
        };
        let lhs_tokens: Vec<&str> = lhs.split_whitespace().collect();
        let Some(name) = lhs_tokens.last() else {
            continue;
        };
        if !name.chars().next().is_some_and(|c| c.is_uppercase()) {
            continue;
        }
        let vis = if lhs.contains("pub(crate)") {
            Visibility::PubCrate
        } else if lhs.contains("pub") {
            Visibility::Pub
        } else {
            Visibility::Private
        };
        let flags: Vec<&str> = rhs.split(',').map(|s| s.trim()).collect();
        let normal_balance = flags.first().copied().unwrap_or("Unknown").to_string();
        let entity_account = flags.iter().any(|&f| f == "entity");
        let balance_sheet_side = if flags.iter().any(|&f| f == "off_balance_sheet") {
            "off_bs".to_string()
        } else {
            "on_bs".to_string()
        };

        out.source_locs.push((
            format!("ledger_purpose:{}::{name}", file.crate_name),
            loc.clone(),
        ));
        out.ledger_purposes.push(LedgerPurposeModel {
            name: (*name).to_string(),
            vis,
            normal_balance,
            entity_account,
            balance_sheet_side,
        });
    }
}

fn extract_template_family(c: &syn::ItemConst) -> Option<LedgerTemplateModel> {
    let accounts_type = generic_type_args(&c.ty).first().map(|t| compact_tokens(t));
    let syn::Expr::Struct(es) = &*c.expr else {
        return None;
    };

    let mut code = c.ident.to_string();
    let mut description = None;
    let mut entity_type = None;
    let mut legs = Vec::new();

    for f in &es.fields {
        let fname = compact_tokens(&f.member);
        match fname.as_str() {
            "code" => {
                if let Some(v) = extract_const_or_str(&f.expr) {
                    code = v;
                }
            }
            "description" => {
                description = extract_const_or_str(&f.expr);
            }
            "entity_type" => {
                entity_type = extract_const_or_str(&f.expr);
            }
            "legs" => {
                legs = extract_legs_slice(&f.expr);
            }
            _ => {}
        }
    }

    Some(LedgerTemplateModel {
        code,
        kind: "TemplateFamily".to_string(),
        entity_type,
        accounts_type,
        description,
        legs,
    })
}

fn extract_legs_slice(expr: &syn::Expr) -> Vec<LedgerLegModel> {
    let mut legs = Vec::new();
    struct LegVisitor<'a>(&'a mut Vec<LedgerLegModel>);
    impl<'ast> Visit<'ast> for LegVisitor<'_> {
        fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
            let ty_name = node
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            if ty_name.ends_with("Leg") {
                let mut account = String::new();
                let mut direction = String::new();
                let mut layer = String::new();
                let mut amount = None;
                for f in &node.fields {
                    match compact_tokens(&f.member).as_str() {
                        "account" => account = simplify_closure_field(&f.expr),
                        "direction" => {
                            let d = compact_tokens(&f.expr);
                            direction = d.rsplit("::").next().unwrap_or(&d).to_string();
                        }
                        "layer" => {
                            let l = compact_tokens(&f.expr);
                            layer = l.rsplit("::").next().unwrap_or(&l).to_string();
                        }
                        "amount" => {
                            amount = Some(simplify_closure_field(&f.expr));
                        }
                        _ => {}
                    }
                }
                if !account.is_empty() || !direction.is_empty() {
                    self.0.push(LedgerLegModel {
                        account,
                        direction,
                        layer,
                        amount,
                    });
                }
            }
            syn::visit::visit_expr_struct(self, node);
        }
    }
    LegVisitor(&mut legs).visit_expr(expr);
    legs
}

fn simplify_closure_field(expr: &syn::Expr) -> String {
    if let syn::Expr::Closure(cl) = expr {
        let body = compact_tokens(&cl.body);
        if let Some((_, rhs)) = body.split_once('.') {
            return rhs.to_string();
        }
        return truncate(&body, 50);
    }
    truncate(&compact_tokens(expr), 50)
}

fn extract_legacy_tx_templates(file: &ParsedFile<'_>, out: &mut FileFacts) {
    if !file.source.contains("NewTxTemplate") {
        return;
    }

    struct LegacyVisitor<'a> {
        file: &'a ParsedFile<'a>,
        out: &'a mut FileFacts,
    }
    impl<'ast> Visit<'ast> for LegacyVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            if node.method == "build" && compact_tokens(&node.receiver).contains("NewTxTemplate") {
                let chain = compact_tokens(&node.receiver);
                if let Some(code) = extract_builder_str_arg(&node.receiver, "code") {
                    let legs = extract_legacy_entries(&node.receiver);
                    let id = format!("ledger_template:{}::{code}", self.file.crate_name);
                    if !self.out.ledger_templates.iter().any(|t| t.code == code) {
                        self.out
                            .source_locs
                            .push((id, span_loc(&self.file.rel_path, node)));
                        self.out.ledger_templates.push(LedgerTemplateModel {
                            code,
                            kind: "NewTxTemplate".to_string(),
                            entity_type: None,
                            accounts_type: None,
                            description: extract_builder_str_arg(&node.receiver, "description")
                                .or_else(|| Some(truncate(&chain, 60))),
                            legs,
                        });
                    }
                }
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }
    LegacyVisitor { file, out }.visit_file(&file.ast);
}

fn extract_builder_str_arg(expr: &syn::Expr, method_name: &str) -> Option<String> {
    match expr {
        syn::Expr::MethodCall(mc) => {
            if mc.method == method_name {
                return mc.args.first().and_then(extract_const_or_str);
            }
            extract_builder_str_arg(&mc.receiver, method_name)
        }
        _ => None,
    }
}

fn extract_legacy_entries(expr: &syn::Expr) -> Vec<LedgerLegModel> {
    let mut legs = Vec::new();
    struct EntryVisitor<'a>(&'a mut Vec<LedgerLegModel>);
    impl<'ast> Visit<'ast> for EntryVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            if node.method == "build" && compact_tokens(&node.receiver).contains("TxTemplateEntry")
            {
                let account = extract_builder_str_arg(&node.receiver, "account_id")
                    .unwrap_or_else(|| "cel".to_string());
                let direction = extract_builder_str_arg(&node.receiver, "direction")
                    .unwrap_or_else(|| "cel".to_string());
                let layer = extract_builder_str_arg(&node.receiver, "layer")
                    .unwrap_or_else(|| "cel".to_string());
                let amount = extract_builder_str_arg(&node.receiver, "units");
                self.0.push(LedgerLegModel {
                    account: truncate(&account, 50),
                    direction: truncate(&direction, 30),
                    layer: truncate(&layer, 30),
                    amount: amount.map(|a| truncate(&a, 50)),
                });
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }
    EntryVisitor(&mut legs).visit_expr(expr);
    legs
}
