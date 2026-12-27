use std::collections::BTreeMap;

use archetype_ir::{LedgerPostingEntry, SourceLoc, VelocityLimitModel};
use syn::visit::Visit;

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, type_last_ident};
use crate::{FileFacts, Hook, ParsedFile};

/// Extracts Cala ledger transaction templates (`core_holding::TemplateFamily` / `Pair` and
/// `cala_ledger::NewTxTemplate::builder()`), `NewVelocityLimit::builder()` guards,
/// `AccountId<Purpose>` account structs, and `*Ledger` method -> template references.
pub struct LedgerHook;

#[derive(Debug, Clone)]
pub struct LedgerTemplateFact {
    pub code: String,
    pub const_name: Option<String>,
    pub code_const_name: Option<String>,
    pub side: Option<String>,
    pub entity_type: Option<String>,
    pub accounts_struct: Option<String>,
    pub accounts_type_args: Vec<String>,
    pub journal: Option<String>,
    pub effective: Option<String>,
    pub entries: Vec<LedgerPostingEntry>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct AccountStructFact {
    pub struct_name: String,
    pub generic_params: Vec<String>,
    pub field_purposes: BTreeMap<String, String>,
    pub groups: BTreeMap<String, Vec<String>>,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct VelocityLimitFact {
    pub model: VelocityLimitModel,
    pub loc: SourceLoc,
}

#[derive(Debug, Clone)]
pub struct LedgerMethodPostingFact {
    pub ledger_struct: String,
    pub method_name: String,
    pub referenced_consts: Vec<String>,
    pub called_self_methods: Vec<String>,
}

impl Hook for LedgerHook {
    fn id(&self) -> &'static str {
        "ledger"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        if file.rel_path.contains("/test_helpers/")
            || file.rel_path.contains("test_helpers.rs")
            || file.rel_path.contains("/tests/")
        {
            return;
        }

        // 1. Collect file-level string constants & Leg type aliases (`type AccrualLeg<P> = Leg<AccrualAccounts, P>`)
        let mut str_consts: BTreeMap<String, String> = BTreeMap::new();
        let mut leg_alias_accounts: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();

        for item in &file.ast.items {
            match item {
                syn::Item::Const(c) if !is_cfg_test(&c.attrs) => {
                    if let Some(val) = extract_str_lit(&c.expr) {
                        str_consts.insert(c.ident.to_string(), val);
                    }
                }
                syn::Item::Type(t) if !is_cfg_test(&t.attrs) => {
                    if let Some((acc_struct, acc_args)) = extract_leg_alias_accounts(&t.ty) {
                        leg_alias_accounts.insert(t.ident.to_string(), (acc_struct, acc_args));
                    }
                }
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    if let Some(asf) = extract_account_struct(&file.rel_path, s) {
                        out.account_structs.push(asf);
                    }
                }
                _ => {}
            }
        }

        // 2. Scan items for TemplateFamily / Pair consts, NewTxTemplate::builder(), NewVelocityLimit::builder(), and *Ledger methods
        for item in &file.ast.items {
            match item {
                syn::Item::Const(c) if !is_cfg_test(&c.attrs) => {
                    extract_const_templates(
                        &file.rel_path,
                        c,
                        &str_consts,
                        &leg_alias_accounts,
                        out,
                    );
                }
                syn::Item::Impl(imp) if !is_cfg_test(&imp.attrs) => {
                    let owner = type_last_ident(&imp.self_ty);
                    let is_ledger_struct =
                        owner.as_deref().is_some_and(|n| n.ends_with("Ledger"));
                    // Overlay associated string constants (e.g. `const CODE: &str = "..."`)
                    let mut impl_consts = str_consts.clone();
                    for it in &imp.items {
                        if let syn::ImplItem::Const(ic) = it
                            && !is_cfg_test(&ic.attrs)
                            && let Some(val) = extract_str_lit(&ic.expr)
                        {
                            impl_consts.insert(ic.ident.to_string(), val);
                        }
                    }
                    for it in &imp.items {
                        if let syn::ImplItem::Fn(m) = it
                            && !is_cfg_test(&m.attrs)
                        {
                            let mname = m.sig.ident.to_string();
                            scan_block_for_builders(
                                &file.rel_path,
                                &m.block,
                                &impl_consts,
                                &leg_alias_accounts,
                                span_loc(&file.rel_path, m),
                                out,
                            );
                            if is_ledger_struct
                                && imp.trait_.is_none()
                                && !mname.starts_with("ensure")
                                && mname != "init"
                                && !mname.starts_with("init_")
                                && !mname.starts_with("register")
                                && mname != "bootstrap"
                                && mname != "new"
                            {
                                let fact = extract_ledger_method_postings(
                                    owner.as_deref().unwrap(),
                                    &mname,
                                    &m.block,
                                );
                                if !fact.referenced_consts.is_empty()
                                    || !fact.called_self_methods.is_empty()
                                {
                                    out.ledger_method_postings.push(fact);
                                }
                            }
                        }
                    }
                }
                syn::Item::Fn(f) if !is_cfg_test(&f.attrs) => {
                    scan_block_for_builders(
                        &file.rel_path,
                        &f.block,
                        &str_consts,
                        &leg_alias_accounts,
                        span_loc(&file.rel_path, f),
                        out,
                    );
                }
                _ => {}
            }
        }
    }
}

fn extract_str_lit(expr: &syn::Expr) -> Option<String> {
    if let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(s),
        ..
    }) = expr
    {
        Some(s.value())
    } else {
        None
    }
}

fn extract_leg_alias_accounts(ty: &syn::Type) -> Option<(String, Vec<String>)> {
    let syn::Type::Path(p) = ty else {
        return None;
    };
    let seg = p.path.segments.last()?;
    if seg.ident != "Leg" && seg.ident != "AmountLeg" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(ab) = &seg.arguments else {
        return None;
    };
    let first = ab.args.first()?;
    if let syn::GenericArgument::Type(inner) = first {
        extract_struct_and_type_args(inner)
    } else {
        None
    }
}

fn extract_struct_and_type_args(ty: &syn::Type) -> Option<(String, Vec<String>)> {
    let syn::Type::Path(p) = ty else {
        return None;
    };
    let seg = p.path.segments.last()?;
    let name = seg.ident.to_string();
    let mut args = Vec::new();
    if let syn::PathArguments::AngleBracketed(ab) = &seg.arguments {
        for arg in &ab.args {
            if let syn::GenericArgument::Type(t) = arg
                && let Some(id) = type_last_ident(t)
            {
                args.push(id);
            }
        }
    }
    Some((name, args))
}

fn extract_account_struct(rel_path: &str, s: &syn::ItemStruct) -> Option<AccountStructFact> {
    let syn::Fields::Named(named) = &s.fields else {
        return None;
    };
    let mut field_purposes = BTreeMap::new();
    for f in &named.named {
        let Some(fname) = &f.ident else {
            continue;
        };
        if let Some(purpose) = extract_account_id_purpose(&f.ty) {
            field_purposes.insert(fname.to_string(), purpose);
        }
    }
    if field_purposes.is_empty() {
        return None;
    }
    let generic_params: Vec<String> = s
        .generics
        .type_params()
        .map(|tp| tp.ident.to_string())
        .collect();
    Some(AccountStructFact {
        struct_name: s.ident.to_string(),
        generic_params,
        field_purposes,
        groups: BTreeMap::new(),
        loc: span_loc(rel_path, s),
    })
}

fn extract_account_id_purpose(ty: &syn::Type) -> Option<String> {
    let syn::Type::Path(p) = ty else {
        return None;
    };
    let seg = p.path.segments.last()?;
    if seg.ident != "AccountId" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(ab) = &seg.arguments else {
        return None;
    };
    for arg in &ab.args {
        if let syn::GenericArgument::Type(inner) = arg
            && let Some(id) = type_last_ident(inner)
        {
            return Some(id);
        }
    }
    None
}

fn extract_const_templates(
    rel_path: &str,
    c: &syn::ItemConst,
    str_consts: &BTreeMap<String, String>,
    leg_alias_accounts: &BTreeMap<String, (String, Vec<String>)>,
    out: &mut FileFacts,
) {
    let const_name = c.ident.to_string();
    let loc = span_loc(rel_path, c);

    // Check `Pair<OnAccounts, OffAccounts> = Pair { on: TemplateFamily { .. }, off: TemplateFamily { .. } }`
    if let syn::Expr::Struct(es) = &*c.expr {
        let sname = es
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if sname == "Pair" {
            let (on_acc, off_acc) = extract_pair_account_types(&c.ty);
            for f in &es.fields {
                if let syn::Member::Named(fname) = &f.member {
                    let side = match fname.to_string().as_str() {
                        "on" => "on",
                        "off" => "off",
                        _ => continue,
                    };
                    let (acc_s, acc_args) = if side == "on" {
                        on_acc.clone().unwrap_or_default()
                    } else {
                        off_acc.clone().unwrap_or_default()
                    };
                    if let Some(tpl) = parse_template_family_expr(
                        &f.expr,
                        Some(const_name.clone()),
                        Some(side.to_string()),
                        acc_s,
                        acc_args,
                        str_consts,
                        leg_alias_accounts,
                        loc.clone(),
                    ) {
                        out.ledger_templates.push(tpl);
                    }
                }
            }
            return;
        }
        if sname == "TemplateFamily" {
            let (acc_struct, acc_args, side) = extract_template_family_type_meta(&c.ty);
            if let Some(tpl) = parse_template_family_expr(
                &c.expr,
                Some(const_name),
                Some(side),
                acc_struct,
                acc_args,
                str_consts,
                leg_alias_accounts,
                loc,
            ) {
                out.ledger_templates.push(tpl);
            }
        }
    }
}

fn extract_pair_account_types(
    ty: &syn::Type,
) -> (
    Option<(Option<String>, Vec<String>)>,
    Option<(Option<String>, Vec<String>)>,
) {
    let syn::Type::Path(p) = ty else {
        return (None, None);
    };
    let Some(seg) = p.path.segments.last() else {
        return (None, None);
    };
    let syn::PathArguments::AngleBracketed(ab) = &seg.arguments else {
        return (None, None);
    };
    let types: Vec<&syn::Type> = ab
        .args
        .iter()
        .filter_map(|a| match a {
            syn::GenericArgument::Type(t) => Some(t),
            _ => None,
        })
        .collect();
    let on = types
        .first()
        .and_then(|t| extract_struct_and_type_args(t))
        .map(|(s, a)| (Some(s), a));
    let off = types
        .get(1)
        .and_then(|t| extract_struct_and_type_args(t))
        .map(|(s, a)| (Some(s), a));
    (on, off)
}

fn extract_template_family_type_meta(ty: &syn::Type) -> (Option<String>, Vec<String>, String) {
    let mut acc_struct = None;
    let mut acc_args = Vec::new();
    let mut side = "on".to_string();

    if let syn::Type::Path(p) = ty
        && let Some(seg) = p.path.segments.last()
        && let syn::PathArguments::AngleBracketed(ab) = &seg.arguments
    {
        let types: Vec<&syn::Type> = ab
            .args
            .iter()
            .filter_map(|a| match a {
                syn::GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect();
        if let Some(first) = types.first()
            && let Some((s, a)) = extract_struct_and_type_args(first)
        {
            acc_struct = Some(s);
            acc_args = a;
        }
        if let Some(third) = types.get(2)
            && type_last_ident(third).as_deref() == Some("Off")
        {
            side = "off".to_string();
        }
    }
    (acc_struct, acc_args, side)
}

#[allow(clippy::too_many_arguments)]
fn parse_template_family_expr(
    expr: &syn::Expr,
    const_name: Option<String>,
    side: Option<String>,
    mut accounts_struct: Option<String>,
    mut accounts_type_args: Vec<String>,
    str_consts: &BTreeMap<String, String>,
    leg_alias_accounts: &BTreeMap<String, (String, Vec<String>)>,
    loc: SourceLoc,
) -> Option<LedgerTemplateFact> {
    let syn::Expr::Struct(es) = expr else {
        return None;
    };
    let mut code = None;
    let mut code_const_name = None;
    let mut entity_type = None;
    let mut entries = Vec::new();

    for f in &es.fields {
        let syn::Member::Named(fname) = &f.member else {
            continue;
        };
        match fname.to_string().as_str() {
            "code" => {
                if let Some(s) = extract_str_lit(&f.expr) {
                    code = Some(s);
                } else if let syn::Expr::Path(p) = &f.expr
                    && let Some(id) = p.path.segments.last().map(|s| s.ident.to_string())
                {
                    code_const_name = Some(id.clone());
                    code = str_consts.get(&id).cloned().or(Some(id));
                }
            }
            "entity_type" => {
                if let Some(s) = extract_str_lit(&f.expr) {
                    entity_type = Some(s);
                } else {
                    let raw = compact_tokens(&f.expr);
                    let tail = raw.rsplit("::").next().unwrap_or(&raw).to_string();
                    entity_type = str_consts.get(&tail).cloned().or(Some(tail));
                }
            }
            "legs" => {
                let arr_expr = match &f.expr {
                    syn::Expr::Reference(r) => &*r.expr,
                    other => other,
                };
                if let syn::Expr::Array(arr) = arr_expr {
                    for elem in &arr.elems {
                        let leg_expr = match elem {
                            syn::Expr::Reference(r) => &*r.expr,
                            other => other,
                        };
                        if let Some((entry, leg_ty_name)) = parse_leg_struct_expr(leg_expr) {
                            if accounts_struct.is_none()
                                && let Some((as_name, as_args)) =
                                    leg_alias_accounts.get(&leg_ty_name)
                            {
                                accounts_struct = Some(as_name.clone());
                                accounts_type_args = as_args.clone();
                            }
                            entries.push(entry);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let code = code?;
    Some(LedgerTemplateFact {
        code,
        const_name,
        code_const_name,
        side,
        entity_type,
        accounts_struct,
        accounts_type_args,
        journal: None,
        effective: None,
        entries,
        loc,
    })
}

fn parse_leg_struct_expr(expr: &syn::Expr) -> Option<(LedgerPostingEntry, String)> {
    let syn::Expr::Struct(es) = expr else {
        return None;
    };
    let leg_ty_name = es
        .path
        .segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_default();
    let mut account = None;
    let mut direction = None;
    let mut layer = None;
    let mut units = None;

    for f in &es.fields {
        let syn::Member::Named(fname) = &f.member else {
            continue;
        };
        match fname.to_string().as_str() {
            "account" => {
                // `|a| a.receivable` -> `"receivable"`
                if let syn::Expr::Closure(cl) = &f.expr {
                    if let syn::Expr::Field(ef) = &*cl.body
                        && let syn::Member::Named(id) = &ef.member
                    {
                        account = Some(id.to_string());
                    } else {
                        account = Some(compact_tokens(&cl.body));
                    }
                } else {
                    account = Some(compact_tokens(&f.expr));
                }
            }
            "direction" => {
                let raw = compact_tokens(&f.expr);
                let tail = raw.rsplit("::").next().unwrap_or(&raw);
                direction = Some(tail.to_ascii_uppercase());
            }
            "layer" => {
                let raw = compact_tokens(&f.expr);
                let tail = raw.rsplit("::").next().unwrap_or(&raw);
                layer = Some(tail.to_ascii_uppercase());
            }
            "amount" => {
                let raw = compact_tokens(&f.expr);
                let tail = raw.rsplit("::").next().unwrap_or(&raw);
                units = Some(tail.to_string());
            }
            _ => {}
        }
    }

    Some((
        LedgerPostingEntry {
            direction: direction?,
            layer: layer?,
            account: account?,
            units,
            currency: None,
            entry_type: None,
        },
        leg_ty_name,
    ))
}

fn scan_block_for_builders(
    rel_path: &str,
    block: &syn::Block,
    str_consts: &BTreeMap<String, String>,
    leg_alias_accounts: &BTreeMap<String, (String, Vec<String>)>,
    fn_loc: SourceLoc,
    out: &mut FileFacts,
) {
    // Also check inner `const FOO: TemplateFamily<...> = ...;` inside functions
    for stmt in &block.stmts {
        if let syn::Stmt::Item(syn::Item::Const(c)) = stmt
            && !is_cfg_test(&c.attrs)
        {
            extract_const_templates(rel_path, c, str_consts, leg_alias_accounts, out);
        }
    }

    let mut bv = BuilderVisitor {
        rel_path,
        str_consts,
        tx_code: None,
        tx_code_const: None,
        tx_journal: None,
        tx_effective: None,
        tx_entries: Vec::new(),
        has_tx_template: false,
        vel_name: None,
        vel_balances: Vec::new(),
        vel_loc: None,
    };
    bv.visit_block(block);

    if bv.has_tx_template
        && let Some(code) = bv.tx_code
        && !bv.tx_entries.is_empty()
    {
        out.ledger_templates.push(LedgerTemplateFact {
            code,
            const_name: None,
            code_const_name: bv.tx_code_const,
            side: None,
            entity_type: None,
            accounts_struct: None,
            accounts_type_args: Vec::new(),
            journal: bv.tx_journal,
            effective: bv.tx_effective,
            entries: bv.tx_entries,
            loc: fn_loc.clone(),
        });
    }

    if let Some(vname) = bv.vel_name {
        let vloc = bv.vel_loc.unwrap_or(fn_loc);
        for (layer, direction, amount, condition) in bv.vel_balances {
            out.velocity_limits.push(VelocityLimitFact {
                model: VelocityLimitModel {
                    name: vname.clone(),
                    layer,
                    direction,
                    amount,
                    condition,
                },
                loc: vloc.clone(),
            });
        }
    }
}

struct BuilderVisitor<'a> {
    rel_path: &'a str,
    str_consts: &'a BTreeMap<String, String>,
    tx_code: Option<String>,
    tx_code_const: Option<String>,
    tx_journal: Option<String>,
    tx_effective: Option<String>,
    tx_entries: Vec<LedgerPostingEntry>,
    has_tx_template: bool,
    vel_name: Option<String>,
    vel_balances: Vec<(String, String, String, Option<String>)>,
    vel_loc: Option<SourceLoc>,
}

impl<'ast> Visit<'ast> for BuilderVisitor<'_> {
    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        if mac.mac.path.is_ident("vec")
            && let Ok(elems) = mac.mac.parse_body_with(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
            )
        {
            for elem in &elems {
                self.visit_expr(elem);
            }
        }
        syn::visit::visit_expr_macro(self, mac);
    }

    fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
        // Handle static tuple-array table mapped into `NewTxTemplateEntry::builder()`:
        // `[("ROLE", "account", "currency", "amount", "DEBIT", ...), ...].into_iter().map(|(...)| NewTxTemplateEntry::builder()...)`
        if mc.method == "map"
            && let Some(expanded) = try_expand_tuple_array_entries(mc, self.str_consts)
        {
            self.tx_entries.extend(expanded);
            return;
        }

        if mc.method == "build" {
            let mut chain: Vec<(String, Vec<&syn::Expr>)> = Vec::new();
            let root = collect_builder_chain(&mc.receiver, &mut chain);
            match root.as_deref() {
                Some("NewTxTemplate") => {
                    self.has_tx_template = true;
                    for (m, args) in &chain {
                        if m == "code"
                            && let Some(arg) = args.first()
                        {
                            if let Some(s) = extract_str_lit(arg) {
                                self.tx_code = Some(s);
                            } else if let syn::Expr::Path(p) = arg
                                && let Some(id) =
                                    p.path.segments.last().map(|s| s.ident.to_string())
                                && id
                                    .chars()
                                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                            {
                                self.tx_code_const = Some(id.clone());
                                if let Some(resolved) = self.str_consts.get(&id) {
                                    self.tx_code = Some(resolved.clone());
                                } else if id.contains('_') {
                                    // Crate-level or cross-module uppercase template const (resolved in linker)
                                    self.tx_code = Some(id);
                                }
                            }
                        }
                    }
                }
                Some("NewTxTemplateTransaction") => {
                    for (m, args) in &chain {
                        let Some(arg) = args.first() else { continue };
                        let val = clean_cel_arg(arg, self.str_consts);
                        if m == "journal_id" {
                            self.tx_journal = Some(val);
                        } else if m == "effective" {
                            self.tx_effective = Some(val);
                        }
                    }
                }
                Some("NewTxTemplateEntry") => {
                    if let Some(entry) = parse_tx_entry_chain(&chain, self.str_consts, &BTreeMap::new()) {
                        self.tx_entries.push(entry);
                    }
                }
                Some("NewVelocityLimit") => {
                    self.vel_loc = Some(span_loc(self.rel_path, mc));
                    for (m, args) in &chain {
                        if m == "name"
                            && let Some(arg) = args.first()
                        {
                            if let Some(s) = extract_str_lit(arg) {
                                self.vel_name = Some(s);
                            } else if let syn::Expr::Path(p) = arg
                                && let Some(id) =
                                    p.path.segments.last().map(|s| s.ident.to_string())
                                && id
                                    .chars()
                                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                            {
                                self.vel_name =
                                    Some(self.str_consts.get(&id).cloned().unwrap_or(id));
                            }
                        }
                    }
                }
                Some("NewBalanceLimit") => {
                    let mut layer = None;
                    let mut direction = None;
                    let mut amount = None;
                    let mut cond = None;
                    for (m, args) in &chain {
                        match m.as_str() {
                            "layer" => {
                                if let Some(a) = args.first() {
                                    layer = Some(clean_cel_arg(a, self.str_consts));
                                }
                            }
                            "enforcement_direction" => {
                                if let Some(a) = args.first() {
                                    direction = Some(clean_cel_arg(a, self.str_consts));
                                }
                            }
                            "amount" => {
                                if let Some(a) = args.first() {
                                    amount = Some(clean_cel_arg(a, self.str_consts));
                                }
                            }
                            "always_active" => {
                                cond = Some("always_active".to_string());
                            }
                            "condition" => {
                                if let Some(a) = args.first() {
                                    cond = Some(clean_cel_arg(a, self.str_consts));
                                }
                            }
                            _ => {}
                        }
                    }
                    if let (Some(l), Some(d), Some(a)) = (layer, direction, amount) {
                        self.vel_balances.push((l, d, a, cond));
                    }
                }
                _ => {}
            }
        }
        syn::visit::visit_expr_method_call(self, mc);
    }
}

fn parse_tx_entry_chain(
    chain: &[(String, Vec<&syn::Expr>)],
    str_consts: &BTreeMap<String, String>,
    subst: &BTreeMap<String, String>,
) -> Option<LedgerPostingEntry> {
    let mut direction = None;
    let mut layer = None;
    let mut account = None;
    let mut units = None;
    let mut currency = None;
    let mut entry_type = None;
    for (m, args) in chain {
        let Some(arg) = args.first() else { continue };
        let val = eval_cel_arg(arg, str_consts, subst);
        match m.as_str() {
            "direction" => direction = Some(val),
            "layer" => layer = Some(val),
            "account_id" => account = Some(val),
            "units" => units = Some(val),
            "currency" => currency = Some(val),
            "entry_type" => entry_type = Some(val),
            _ => {}
        }
    }
    Some(LedgerPostingEntry {
        direction: direction?,
        layer: layer?,
        account: account?,
        units,
        currency,
        entry_type,
    })
}

fn try_expand_tuple_array_entries(
    mc: &syn::ExprMethodCall,
    str_consts: &BTreeMap<String, String>,
) -> Option<Vec<LedgerPostingEntry>> {
    // Receiver should be `[...].into_iter()` or `[...].iter()`
    let syn::Expr::MethodCall(iter_mc) = &*mc.receiver else {
        return None;
    };
    if iter_mc.method != "into_iter" && iter_mc.method != "iter" {
        return None;
    }
    let syn::Expr::Array(arr) = &*iter_mc.receiver else {
        return None;
    };
    let syn::Expr::Closure(cl) = mc.args.first()? else {
        return None;
    };
    let pat = cl.inputs.first()?;
    let param_names = extract_pat_tuple_idents(pat)?;
    if param_names.is_empty() {
        return None;
    }

    // Find the `NewTxTemplateEntry::builder()...build()` chain inside the closure body
    struct EntryFinder<'a> {
        chain: Option<Vec<(String, Vec<&'a syn::Expr>)>>,
    }
    impl<'a> Visit<'a> for EntryFinder<'a> {
        fn visit_expr_method_call(&mut self, mc: &'a syn::ExprMethodCall) {
            if self.chain.is_none() && mc.method == "build" {
                let mut ch = Vec::new();
                if collect_builder_chain(&mc.receiver, &mut ch).as_deref()
                    == Some("NewTxTemplateEntry")
                {
                    self.chain = Some(ch);
                    return;
                }
            }
            syn::visit::visit_expr_method_call(self, mc);
        }
    }
    let mut finder = EntryFinder { chain: None };
    finder.visit_expr(&cl.body);
    let chain = finder.chain?;

    let mut out = Vec::new();
    for elem in &arr.elems {
        let syn::Expr::Tuple(tup) = elem else {
            continue;
        };
        if tup.elems.len() != param_names.len() {
            continue;
        }
        let mut subst = BTreeMap::new();
        for (pname, val_expr) in param_names.iter().zip(tup.elems.iter()) {
            let v = clean_cel_arg(val_expr, str_consts);
            subst.insert(pname.clone(), v);
        }
        if let Some(entry) = parse_tx_entry_chain(&chain, str_consts, &subst) {
            out.push(entry);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn extract_pat_tuple_idents(pat: &syn::Pat) -> Option<Vec<String>> {
    match pat {
        syn::Pat::Tuple(pt) => {
            let mut names = Vec::new();
            for p in &pt.elems {
                match p {
                    syn::Pat::Ident(pi) => names.push(pi.ident.to_string()),
                    syn::Pat::Wild(_) => names.push("_".to_string()),
                    _ => return None,
                }
            }
            Some(names)
        }
        syn::Pat::Reference(pr) => extract_pat_tuple_idents(&pr.pat),
        _ => None,
    }
}

fn eval_cel_arg(
    expr: &syn::Expr,
    str_consts: &BTreeMap<String, String>,
    subst: &BTreeMap<String, String>,
) -> String {
    if subst.is_empty() {
        return clean_cel_arg(expr, str_consts);
    }
    // 1. Direct variable reference matching closure param
    if let syn::Expr::Path(p) = expr
        && let Some(id) = p.path.segments.last().map(|s| s.ident.to_string())
        && let Some(val) = subst.get(&id)
    {
        return val.clone();
    }
    // 2. `format!("params.{account}")` or `format!("'{CODE}_{role}'")`
    if let syn::Expr::Macro(em) = expr
        && em.mac.path.is_ident("format")
        && let Ok(args) = em.mac.parse_body_with(
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
        )
        && let Some(fmt_str) = args.first().and_then(extract_str_lit)
    {
        let mut s = fmt_str;
        // Replace `{ident}` placeholders from `subst` and `str_consts`
        for (k, v) in subst {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        for (k, v) in str_consts {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        // Replace positional `{}` args
        for extra in args.iter().skip(1) {
            let v = eval_cel_arg(extra, str_consts, subst);
            if let Some(pos) = s.find("{}") {
                s.replace_range(pos..pos + 2, &v);
            }
        }
        let trimmed = s.trim();
        if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
        return trimmed.to_string();
    }
    clean_cel_arg(expr, str_consts)
}

fn collect_builder_chain<'a>(
    expr: &'a syn::Expr,
    out: &mut Vec<(String, Vec<&'a syn::Expr>)>,
) -> Option<String> {
    match expr {
        syn::Expr::MethodCall(mc) => {
            let root = collect_builder_chain(&mc.receiver, out);
            out.push((mc.method.to_string(), mc.args.iter().collect()));
            root
        }
        syn::Expr::Call(c) => {
            if let syn::Expr::Path(p) = &*c.func
                && p.path.segments.len() >= 2
                && p.path.segments.last().is_some_and(|s| s.ident == "builder")
            {
                return Some(p.path.segments[p.path.segments.len() - 2].ident.to_string());
            }
            None
        }
        syn::Expr::Paren(p) => collect_builder_chain(&p.expr, out),
        syn::Expr::Reference(r) => collect_builder_chain(&r.expr, out),
        _ => None,
    }
}

fn clean_cel_arg(expr: &syn::Expr, str_consts: &BTreeMap<String, String>) -> String {
    let raw = if let Some(s) = extract_str_lit(expr) {
        s
    } else if let syn::Expr::Path(p) = expr
        && let Some(id) = p.path.segments.last().map(|s| s.ident.to_string())
    {
        str_consts.get(&id).cloned().unwrap_or(id)
    } else {
        compact_tokens(expr)
    };
    let trimmed = raw.trim();
    if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn extract_ledger_method_postings(
    ledger_struct: &str,
    method_name: &str,
    block: &syn::Block,
) -> LedgerMethodPostingFact {
    struct PostingVisitor {
        consts: Vec<String>,
        self_calls: Vec<String>,
    }
    impl<'ast> Visit<'ast> for PostingVisitor {
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            if let Some(seg) = p.path.segments.last() {
                let id = seg.ident.to_string();
                if id.len() >= 4
                    && id
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    && !matches!(id.as_str(), "SETTLED" | "PENDING" | "DEBIT" | "CREDIT")
                    && !self.consts.contains(&id)
                {
                    self.consts.push(id);
                }
            }
            syn::visit::visit_expr_path(self, p);
        }

        fn visit_expr_method_call(&mut self, mc: &'ast syn::ExprMethodCall) {
            if let syn::Expr::Path(p) = &*mc.receiver
                && p.path.is_ident("self")
            {
                let m = mc.method.to_string();
                if !self.self_calls.contains(&m) {
                    self.self_calls.push(m);
                }
            }
            syn::visit::visit_expr_method_call(self, mc);
        }
    }

    let mut pv = PostingVisitor {
        consts: Vec::new(),
        self_calls: Vec::new(),
    };
    pv.visit_block(block);

    LedgerMethodPostingFact {
        ledger_struct: ledger_struct.to_string(),
        method_name: method_name.to_string(),
        referenced_consts: pv.consts,
        called_self_methods: pv.self_calls,
    }
}
