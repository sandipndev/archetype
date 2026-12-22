use std::collections::{BTreeMap, BTreeSet};

use archetype_ir::{
    AuthzCheck, EffectModel, HostRegistration, SweepModel, TriggerEventMatch, TriggerModel,
    Visibility,
};
use syn::visit::Visit;

use crate::ast_util::{
    compact_tokens, extract_const_or_str, generic_type_args, is_cfg_test, span_loc, truncate,
    type_last_ident, vis_of,
};
use crate::{FileFacts, Hook, ParsedFile};

pub struct EffectsHook;

const KNOWN_HOSTS: &[&str] = &[
    "SynchronousHost",
    "JobHost",
    "BisectingBatchHost",
    "IsolatedBatchHost",
    "SweepHost",
    "SubscriptionHost",
    "EphemeralSubscriptionHost",
    "KeyedSubscriptionHost",
    "InboxHost",
    "ResidentHost",
];

impl Hook for EffectsHook {
    fn id(&self) -> &'static str {
        "effects"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let mut struct_vis: BTreeMap<String, Visibility> = BTreeMap::new();
        for item in &file.ast.items {
            if let syn::Item::Struct(s) = item {
                struct_vis.insert(s.ident.to_string(), vis_of(&s.vis));
            }
        }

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

            match trait_name.as_str() {
                "Effect" => {
                    let vis = struct_vis
                        .get(&self_name)
                        .copied()
                        .unwrap_or(Visibility::Private);
                    let eff = extract_effect_impl(imp, &self_name, vis);
                    out.source_locs.push((
                        format!("effect:{}::{}", file.crate_name, eff.struct_name),
                        span_loc(&file.rel_path, imp),
                    ));
                    out.effects.push(eff);
                }
                "JobEffectArgs" => {
                    let (q, d) = extract_job_effect_args(imp);
                    out.job_effect_args.insert(self_name, (q, d));
                }
                "OutboxTrigger" | "EphemeralTrigger" => {
                    let channel = if trait_name == "EphemeralTrigger" {
                        "ephemeral"
                    } else {
                        "persistent"
                    };
                    let trig = extract_trigger_impl(imp, &self_name, channel);
                    out.source_locs.push((
                        format!("trigger:{}::{}", file.crate_name, trig.struct_name),
                        span_loc(&file.rel_path, imp),
                    ));
                    out.triggers.push(trig);
                }
                "Sweep" => {
                    let sw = extract_sweep_impl(imp, &self_name);
                    out.source_locs.push((
                        format!("sweep:{}::{}", file.crate_name, sw.struct_name),
                        span_loc(&file.rel_path, imp),
                    ));
                    out.sweeps.push(sw);
                }
                _ => {}
            }
        }

        extract_host_registrations(file, out);
    }
}

fn extract_effect_impl(imp: &syn::ItemImpl, struct_name: &str, vis: Visibility) -> EffectModel {
    let mut name = struct_name.to_string();
    let mut io_cap = "DbOnly".to_string();
    let mut pause_cap = "NeverPauses".to_string();
    let mut authority_cap = "Mints".to_string();
    let mut args_type = "()".to_string();
    let mut done_type = "()".to_string();
    let mut error_type = "HostFault".to_string();

    let mut phases = Vec::new();
    let mut called_services = BTreeSet::new();
    let mut spawned_effects = BTreeSet::new();
    let mut authz_mints = Vec::new();
    let mut uses_io_permit = false;
    let mut inline_calls = BTreeSet::new();

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "NAME" => {
                if let Some(v) = extract_const_or_str(&c.expr) {
                    name = v;
                }
            }
            syn::ImplItem::Type(t) => match t.ident.to_string().as_str() {
                "Capabilities" => {
                    let args = generic_type_args(&t.ty);
                    if let Some(a0) = args.first() {
                        io_cap = compact_tokens(a0);
                    }
                    if let Some(a1) = args.get(1) {
                        pause_cap = compact_tokens(a1);
                    }
                    if let Some(a2) = args.get(2) {
                        authority_cap = compact_tokens(a2);
                    }
                }
                "Args" => args_type = compact_tokens(&t.ty),
                "Done" => done_type = compact_tokens(&t.ty),
                "Error" => error_type = compact_tokens(&t.ty),
                _ => {}
            },
            syn::ImplItem::Fn(f) if f.sig.ident == "run" => {
                let mut v = EffectRunVisitor {
                    phases: &mut phases,
                    called_services: &mut called_services,
                    spawned_effects: &mut spawned_effects,
                    authz_mints: &mut authz_mints,
                    uses_io_permit: &mut uses_io_permit,
                    inline_calls: &mut inline_calls,
                };
                v.visit_block(&f.block);
            }
            _ => {}
        }
    }

    EffectModel {
        name,
        struct_name: struct_name.to_string(),
        vis,
        io_cap,
        pause_cap,
        authority_cap,
        args_type,
        done_type,
        error_type,
        hosts: BTreeSet::new(),
        queue_expr: None,
        dedup_key_expr: None,
        phases,
        called_services,
        spawned_effects,
        authz_mints,
        uses_io_permit,
        inline_calls,
    }
}

struct EffectRunVisitor<'a> {
    phases: &'a mut Vec<String>,
    called_services: &'a mut BTreeSet<String>,
    spawned_effects: &'a mut BTreeSet<String>,
    authz_mints: &'a mut Vec<AuthzCheck>,
    uses_io_permit: &'a mut bool,
    inline_calls: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for EffectRunVisitor<'_> {
    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let m = node.method.to_string();
        match m.as_str() {
            "begin_transactional"
            | "begin_nested_transactional"
            | "into_transactional"
            | "begin_io"
            | "begin_nested_io"
            | "into_io"
            | "pause_until"
            | "pause_for"
            | "wait"
            | "commit_and_retry" => {
                self.phases.push(m.clone());
            }
            "spawn_in_op"
            | "spawn_all_in_op"
            | "spawn_all_with_context_in_op"
            | "persist_and_queue"
            | "persist_and_queue_in_op" => {
                if let Some(field) = self_field_name(&node.receiver) {
                    self.spawned_effects.insert(field);
                }
            }
            "call" => {
                if let Some(arg) = node.args.first() {
                    self.inline_calls.insert(truncate(&compact_tokens(arg), 60));
                }
            }
            "io_permit" => {
                *self.uses_io_permit = true;
            }
            "mint_write"
            | "mint_write_with"
            | "mint_read"
            | "mint_io"
            | "mint_write_for_system_with"
            | "mint_read_for_system"
            | "mint_io_for_system"
            | "mint_write_for_integration_with"
            | "mint_io_for_integration" => {
                let check = parse_mint_call(&m, &node.args);
                self.authz_mints.push(check);
            }
            _ => {
                if let Some(field) = self_field_name(&node.receiver)
                    && field != "use_case"
                    && !matches!(m.as_str(), "clone" | "as_ref")
                {
                    self.called_services.insert(format!("{field}.{m}"));
                }
            }
        }
        syn::visit::visit_expr_method_call(self, node);
    }
}

pub fn parse_mint_call(
    method: &str,
    args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
) -> AuthzCheck {
    let args_vec: Vec<String> = args
        .iter()
        .map(|a| truncate(&compact_tokens(a), 60))
        .collect();
    if method.contains("_for_system") {
        let actor = args_vec.last().cloned();
        AuthzCheck {
            kind: method.to_string(),
            object: None,
            action: None,
            actor,
        }
    } else if method.contains("_for_integration") {
        let n = args_vec.len();
        AuthzCheck {
            kind: method.to_string(),
            object: n.checked_sub(2).and_then(|i| args_vec.get(i).cloned()),
            action: n.checked_sub(1).and_then(|i| args_vec.get(i).cloned()),
            actor: n.checked_sub(3).and_then(|i| args_vec.get(i).cloned()),
        }
    } else {
        let n = args_vec.len();
        AuthzCheck {
            kind: method.to_string(),
            object: n.checked_sub(2).and_then(|i| args_vec.get(i).cloned()),
            action: n.checked_sub(1).and_then(|i| args_vec.get(i).cloned()),
            actor: None,
        }
    }
}

fn self_field_name(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Field(f) => {
            if matches!(&*f.base, syn::Expr::Path(p) if p.path.is_ident("self"))
                && let syn::Member::Named(id) = &f.member
            {
                return Some(id.to_string());
            }
            None
        }
        syn::Expr::Reference(r) => self_field_name(&r.expr),
        _ => None,
    }
}

fn extract_job_effect_args(imp: &syn::ItemImpl) -> (Option<String>, Option<String>) {
    let mut queue = None;
    let mut dedup = None;
    for item in &imp.items {
        if let syn::ImplItem::Fn(f) = item {
            match f.sig.ident.to_string().as_str() {
                "queue" => queue = Some(truncate(&compact_tokens(&f.block), 80)),
                "dedup_key" => dedup = Some(truncate(&compact_tokens(&f.block), 80)),
                _ => {}
            }
        }
    }
    (queue, dedup)
}

fn extract_trigger_impl(imp: &syn::ItemImpl, struct_name: &str, channel: &str) -> TriggerModel {
    let mut subscriber = struct_name.to_string();
    let mut collapse_key = None;
    let mut matched_events = Vec::new();

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "SUBSCRIBER" => {
                if let Some(v) = extract_const_or_str(&c.expr) {
                    subscriber = v;
                }
            }
            syn::ImplItem::Fn(f) if f.sig.ident == "collapse_key" => {
                collapse_key = Some(truncate(&compact_tokens(&f.block), 80));
            }
            syn::ImplItem::Fn(f) if f.sig.ident == "from_event" => {
                matched_events = extract_trigger_matches(&f.block);
            }
            _ => {}
        }
    }

    TriggerModel {
        subscriber,
        struct_name: struct_name.to_string(),
        channel: channel.to_string(),
        matched_events,
        collapse_key,
        target_effect: None,
    }
}

fn extract_trigger_matches(block: &syn::Block) -> Vec<TriggerEventMatch> {
    let mut out = Vec::new();
    let mut event_enum_hint: Option<String> = None;

    struct HintVisitor<'a>(&'a mut Option<String>);
    impl<'ast> Visit<'ast> for HintVisitor<'_> {
        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            if node.method == "as_event"
                && let Some(tf) = &node.turbofish
            {
                for arg in &tf.args {
                    if let syn::GenericArgument::Type(t) = arg
                        && let Some(name) = type_last_ident(t)
                    {
                        *self.0 = Some(name);
                    }
                }
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }
    HintVisitor(&mut event_enum_hint).visit_block(block);

    let mut filter_notes: Vec<String> = Vec::new();
    struct FilterVisitor<'a>(&'a mut Vec<String>);
    impl<'ast> Visit<'ast> for FilterVisitor<'_> {
        fn visit_expr_if(&mut self, node: &'ast syn::ExprIf) {
            let then_txt = compact_tokens(&node.then_branch);
            if then_txt.contains("return None") {
                self.0
                    .push(format!("!({})", truncate(&compact_tokens(&node.cond), 70)));
            }
            syn::visit::visit_expr_if(self, node);
        }
    }
    FilterVisitor(&mut filter_notes).visit_block(block);

    struct PatVisitor<'a> {
        hint: Option<&'a str>,
        filters: &'a [String],
        out: &'a mut Vec<TriggerEventMatch>,
    }
    impl<'ast> Visit<'ast> for PatVisitor<'_> {
        fn visit_pat(&mut self, pat: &'ast syn::Pat) {
            let path = match pat {
                syn::Pat::TupleStruct(ts) => Some(&ts.path),
                syn::Pat::Struct(s) => Some(&s.path),
                syn::Pat::Path(p) => Some(&p.path),
                _ => None,
            };
            if let Some(path) = path
                && path.segments.len() >= 2
            {
                let n = path.segments.len();
                let enum_name = path.segments[n - 2].ident.to_string();
                let var_name = path.segments[n - 1].ident.to_string();
                if enum_name.ends_with("Event") || self.hint.is_some_and(|h| h == enum_name) {
                    let filter = if self.filters.is_empty() {
                        None
                    } else {
                        Some(self.filters.join(" && "))
                    };
                    if !self.out.iter().any(|m| {
                        m.event_enum.as_deref() == Some(&enum_name) && m.variant == var_name
                    }) {
                        self.out.push(TriggerEventMatch {
                            event_enum: Some(enum_name),
                            variant: var_name,
                            filter,
                        });
                    }
                }
            }
            syn::visit::visit_pat(self, pat);
        }
    }
    PatVisitor {
        hint: event_enum_hint.as_deref(),
        filters: &filter_notes,
        out: &mut out,
    }
    .visit_block(block);

    out
}

fn extract_sweep_impl(imp: &syn::ItemImpl, struct_name: &str) -> SweepModel {
    let mut name = struct_name.to_string();
    let mut args_type = "()".to_string();
    let mut item_type = "()".to_string();
    let mut shard_type = "()".to_string();
    let mut error_type = "()".to_string();

    for item in &imp.items {
        match item {
            syn::ImplItem::Const(c) if c.ident == "NAME" => {
                if let Some(v) = extract_const_or_str(&c.expr) {
                    name = v;
                }
            }
            syn::ImplItem::Type(t) => match t.ident.to_string().as_str() {
                "Args" => args_type = compact_tokens(&t.ty),
                "Item" => item_type = compact_tokens(&t.ty),
                "Shard" => shard_type = compact_tokens(&t.ty),
                "Error" => error_type = compact_tokens(&t.ty),
                _ => {}
            },
            _ => {}
        }
    }

    SweepModel {
        name,
        struct_name: struct_name.to_string(),
        args_type,
        item_type,
        shard_type,
        error_type,
    }
}

fn extract_host_registrations(file: &ParsedFile<'_>, out: &mut FileFacts) {
    struct RegVisitor<'a> {
        file: &'a ParsedFile<'a>,
        current_fn: String,
        local_hosts: BTreeMap<String, String>,
        local_spawners: BTreeMap<String, String>,
        out: &'a mut FileFacts,
    }

    impl RegVisitor<'_> {
        fn resolve_host_kind(&self, expr: &syn::Expr) -> Option<String> {
            match expr {
                syn::Expr::Call(c) => {
                    if let syn::Expr::Path(p) = &*c.func
                        && p.path.segments.len() >= 2
                    {
                        let ty = p.path.segments[p.path.segments.len() - 2].ident.to_string();
                        if KNOWN_HOSTS.contains(&ty.as_str())
                            || ty == "OutboxTriggers"
                            || ty == "EphemeralTriggers"
                            || ty.ends_with("Host")
                        {
                            return Some(ty);
                        }
                    }
                    None
                }
                syn::Expr::Path(p) => {
                    let id = p.path.segments.last()?.ident.to_string();
                    self.local_hosts.get(&id).cloned()
                }
                syn::Expr::MethodCall(mc) => self.resolve_host_kind(&mc.receiver),
                syn::Expr::Reference(r) => self.resolve_host_kind(&r.expr),
                _ => None,
            }
        }
    }

    impl<'ast> Visit<'ast> for RegVisitor<'_> {
        fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
            if is_cfg_test(&node.attrs) {
                return;
            }
            let prev = std::mem::replace(&mut self.current_fn, node.sig.ident.to_string());
            let prev_h = std::mem::take(&mut self.local_hosts);
            let prev_s = std::mem::take(&mut self.local_spawners);
            syn::visit::visit_impl_item_fn(self, node);
            self.current_fn = prev;
            self.local_hosts = prev_h;
            self.local_spawners = prev_s;
        }

        fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
            if is_cfg_test(&node.attrs) {
                return;
            }
            let prev = std::mem::replace(&mut self.current_fn, node.sig.ident.to_string());
            let prev_h = std::mem::take(&mut self.local_hosts);
            let prev_s = std::mem::take(&mut self.local_spawners);
            syn::visit::visit_item_fn(self, node);
            self.current_fn = prev;
            self.local_hosts = prev_h;
            self.local_spawners = prev_s;
        }

        fn visit_local(&mut self, node: &'ast syn::Local) {
            if let Some(init) = &node.init
                && let Some(var_name) = pat_ident(&node.pat)
            {
                if let Some(hk) = self.resolve_host_kind(&init.expr)
                    && matches!(&*init.expr, syn::Expr::Call(_))
                {
                    self.local_hosts.insert(var_name.clone(), hk);
                }
                if let syn::Expr::MethodCall(mc) = &*init.expr
                    && (mc.method == "register" || mc.method == "register_with")
                    && let Some(eff) = mc.args.first().and_then(arg_type_name)
                {
                    self.local_spawners.insert(var_name, eff);
                }
            }
            syn::visit::visit_local(self, node);
        }

        fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
            let m = node.method.to_string();
            if matches!(
                m.as_str(),
                "register" | "register_with" | "register_ephemeral" | "with"
            ) && let Some(host_kind) = self.resolve_host_kind(&node.receiver)
            {
                if host_kind == "OutboxTriggers" || host_kind == "EphemeralTriggers" {
                    let trig = node.args.first().and_then(arg_type_name);
                    let spawner_var = node.args.get(1).and_then(arg_ident_or_type);
                    let eff = spawner_var
                        .as_deref()
                        .and_then(|v| self.local_spawners.get(v).cloned())
                        .or(spawner_var);
                    if let (Some(t), Some(e)) = (trig, eff) {
                        self.out.hosts.push(HostRegistration {
                            host_kind: host_kind.clone(),
                            effect_struct: e,
                            trigger_struct: Some(t),
                            sweep_struct: None,
                            in_fn: self.current_fn.clone(),
                        });
                    }
                } else {
                    let eff = node.args.first().and_then(arg_type_name);
                    let second = node.args.get(1).and_then(arg_type_name);
                    if let Some(e) = eff {
                        let (trig, sw) = match host_kind.as_str() {
                            "SweepHost" => (None, second),
                            "SubscriptionHost"
                            | "EphemeralSubscriptionHost"
                            | "KeyedSubscriptionHost" => (second, None),
                            _ => (None, None),
                        };
                        if !KNOWN_HOSTS.contains(&host_kind.as_str()) {
                            self.out.warnings.push(archetype_ir::ParserWarning {
                                hook: "effects".to_string(),
                                crate_name: self.file.crate_name.clone(),
                                message: format!(
                                    "unrecognized host `{host_kind}` registering `{e}`"
                                ),
                                file: Some(self.file.rel_path.clone()),
                            });
                        }
                        self.out.hosts.push(HostRegistration {
                            host_kind,
                            effect_struct: e,
                            trigger_struct: trig,
                            sweep_struct: sw,
                            in_fn: self.current_fn.clone(),
                        });
                    }
                }
            }
            syn::visit::visit_expr_method_call(self, node);
        }
    }

    let mut v = RegVisitor {
        file,
        current_fn: String::new(),
        local_hosts: BTreeMap::new(),
        local_spawners: BTreeMap::new(),
        out,
    };
    v.visit_file(&file.ast);
}

fn pat_ident(pat: &syn::Pat) -> Option<String> {
    match pat {
        syn::Pat::Ident(i) => Some(i.ident.to_string()),
        syn::Pat::Type(t) => pat_ident(&t.pat),
        _ => None,
    }
}

fn arg_type_name(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => arg_type_name(&r.expr),
        syn::Expr::Paren(p) => arg_type_name(&p.expr),
        syn::Expr::Group(g) => arg_type_name(&g.expr),
        syn::Expr::Struct(s) => s.path.segments.last().map(|seg| seg.ident.to_string()),
        syn::Expr::Call(c) => match &*c.func {
            syn::Expr::Path(p) if p.path.segments.len() >= 2 => {
                let seg = &p.path.segments[p.path.segments.len() - 2].ident;
                let s = seg.to_string();
                s.chars()
                    .next()
                    .is_some_and(|ch| ch.is_uppercase())
                    .then_some(s)
            }
            syn::Expr::Path(p) if p.path.segments.len() == 1 => {
                let s = p.path.segments[0].ident.to_string();
                s.chars()
                    .next()
                    .is_some_and(|ch| ch.is_uppercase())
                    .then_some(s)
            }
            _ => None,
        },
        syn::Expr::Path(p) => {
            let s = p.path.segments.last()?.ident.to_string();
            s.chars()
                .next()
                .is_some_and(|ch| ch.is_uppercase())
                .then_some(s)
        }
        _ => None,
    }
}

fn arg_ident_or_type(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Reference(r) => arg_ident_or_type(&r.expr),
        syn::Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => arg_type_name(expr),
    }
}
