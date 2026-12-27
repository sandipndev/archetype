use std::collections::BTreeMap;

use archetype_ir::{FlowMatchArm, FlowStmt};

use crate::ast_util::compact_tokens;

/// Deterministic, syntax-directed Rust AST -> 9-primitive Flow IR lowerer.
///
/// Works uniformly across entity commands/helpers, value object constructors,
/// service operations, effect `run` / `on_spawn` blocks, and outbox/ephemeral
/// `from_event` triggers. Strips pure observability/plumbing noise (`tracing::*`,
/// `.instrument(...)`, `.await`, `.clone()`, `.into()`, `.lift()`) while keeping
/// exact AST identifiers, match guards, and inline resolved `const` literals.
pub fn lower_block(
    block: &syn::Block,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
) -> Vec<FlowStmt> {
    let mut out = Vec::new();
    let len = block.stmts.len();
    for (idx, stmt) in block.stmts.iter().enumerate() {
        let is_tail = idx + 1 == len;
        lower_stmt(stmt, is_tail, is_fault_fn, consts, &mut out);
    }
    out
}

fn lower_stmt(
    stmt: &syn::Stmt,
    is_tail: bool,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
    out: &mut Vec<FlowStmt>,
) {
    match stmt {
        syn::Stmt::Local(local) => {
            let Some(init) = &local.init else {
                return;
            };
            if is_noise_expr(&init.expr) {
                return;
            }
            let pat = clean_pat(&local.pat);
            if pat == "_" && is_pure_noise_binding(&init.expr) {
                return;
            }

            // `let Pat = expr else { diverge };`
            if let Some((_, diverge)) = &init.diverge {
                let mut else_stmts = Vec::new();
                lower_expr(diverge, true, is_fault_fn, consts, &mut else_stmts);
                let expr_s = clean_expr(&init.expr, consts);
                out.push(FlowStmt::If {
                    cond: format!("!matches({expr_s}, {pat})"),
                    then_branch: else_stmts,
                    else_branch: Vec::new(),
                });
                return;
            }

            // Check if init expr is a `match` with real control flow
            let expr = strip_wrappers(&init.expr);
            match expr {
                syn::Expr::Match(m) => {
                    let scrut = clean_expr(&m.expr, consts);
                    let arms = lower_match_arms(m, is_fault_fn, consts);
                    out.push(FlowStmt::Match {
                        expr: format!("{pat} = {scrut}"),
                        arms,
                    });
                }
                _ => {
                    let rhs = clean_expr(&init.expr, consts);
                    if rhs.is_empty() {
                        return;
                    }
                    out.push(FlowStmt::Computes {
                        binding: pat,
                        expr: rhs,
                    });
                }
            }
        }
        syn::Stmt::Macro(m) => {
            lower_macro(&m.mac, is_fault_fn, consts, out);
        }
        syn::Stmt::Expr(expr, semi) => {
            let is_ret = is_tail && semi.is_none();
            lower_expr(expr, is_ret, is_fault_fn, consts, out);
        }
        syn::Stmt::Item(_) => {}
    }
}

fn lower_macro(
    mac: &syn::Macro,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
    out: &mut Vec<FlowStmt>,
) {
    let name = mac
        .path
        .segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_default();
    if is_noise_macro(&name) {
        return;
    }
    if name == "idempotency_guard" {
        let tokens = compact_tokens(&mac.tokens);
        let rule = extract_idempotency_summary(&tokens);
        out.push(FlowStmt::IdempotentOn { rule });
        return;
    }
    if name == "ensure" || name == "bail" {
        let tokens = inline_consts(&compact_tokens(&mac.tokens), consts);
        if is_fault_fn {
            out.push(FlowStmt::Fault {
                err: tokens,
                when: None,
            });
        } else {
            out.push(FlowStmt::Reject {
                err: tokens,
                when: None,
            });
        }
    }
}

fn lower_expr(
    expr: &syn::Expr,
    is_tail: bool,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
    out: &mut Vec<FlowStmt>,
) {
    if is_noise_expr(expr) {
        return;
    }
    match expr {
        syn::Expr::Block(b) => {
            let sub = lower_block(&b.block, is_fault_fn, consts);
            out.extend(sub);
        }
        syn::Expr::Async(a) => {
            let sub = lower_block(&a.block, is_fault_fn, consts);
            out.extend(sub);
        }
        syn::Expr::Group(g) => lower_expr(&g.expr, is_tail, is_fault_fn, consts, out),
        syn::Expr::Paren(p) => lower_expr(&p.expr, is_tail, is_fault_fn, consts, out),
        syn::Expr::Await(a) => lower_expr(&a.base, is_tail, is_fault_fn, consts, out),
        syn::Expr::Macro(m) => lower_macro(&m.mac, is_fault_fn, consts, out),
        syn::Expr::Return(ret) => {
            if let Some(val) = &ret.expr {
                lower_return_value(val, is_fault_fn, consts, out);
            } else {
                out.push(FlowStmt::Return {
                    expr: "()".to_string(),
                });
            }
        }
        syn::Expr::If(i) => {
            let cond = clean_expr(&i.cond, consts);
            let then_branch = lower_block(&i.then_branch, is_fault_fn, consts);
            let mut else_branch = Vec::new();
            if let Some((_, eb)) = &i.else_branch {
                lower_expr(eb, is_tail, is_fault_fn, consts, &mut else_branch);
            }
            // Collapse single-statement `if cond { reject E }` -> `reject E when cond`
            if else_branch.is_empty() && then_branch.len() == 1 {
                match &then_branch[0] {
                    FlowStmt::Reject { err, when: None } => {
                        out.push(FlowStmt::Reject {
                            err: err.clone(),
                            when: Some(cond),
                        });
                        return;
                    }
                    FlowStmt::Fault { err, when: None } => {
                        out.push(FlowStmt::Fault {
                            err: err.clone(),
                            when: Some(cond),
                        });
                        return;
                    }
                    _ => {}
                }
            }
            if !then_branch.is_empty() || !else_branch.is_empty() {
                out.push(FlowStmt::If {
                    cond,
                    then_branch,
                    else_branch,
                });
            }
        }
        syn::Expr::Match(m) => {
            let scrut = clean_expr(&m.expr, consts);
            let arms = lower_match_arms(m, is_fault_fn, consts);
            if !arms.is_empty() {
                out.push(FlowStmt::Match { expr: scrut, arms });
            }
        }
        syn::Expr::ForLoop(fl) => {
            let pat = clean_pat(&fl.pat);
            let iter = clean_expr(&fl.expr, consts);
            let body = lower_block(&fl.body, is_fault_fn, consts);
            if !body.is_empty() {
                out.push(FlowStmt::For { pat, iter, body });
            }
        }
        syn::Expr::While(wl) => {
            let cond = clean_expr(&wl.cond, consts);
            let body = lower_block(&wl.body, is_fault_fn, consts);
            if !body.is_empty() {
                out.push(FlowStmt::Loop {
                    cond: Some(cond),
                    body,
                });
            }
        }
        syn::Expr::Loop(lp) => {
            let body = lower_block(&lp.body, is_fault_fn, consts);
            if !body.is_empty() {
                out.push(FlowStmt::Loop { cond: None, body });
            }
        }
        syn::Expr::MethodCall(mc) => {
            let mname = mc.method.to_string();
            // `self.events.push(...)` -> Emit
            if mname == "push"
                && compact_tokens(&mc.receiver).ends_with("events")
                && let Some(arg) = mc.args.first()
            {
                out.push(FlowStmt::Emit {
                    event: clean_expr(arg, consts),
                });
                return;
            }
            // `io.pause_for(...)` / `Wake::pause_for(...)` -> Pause
            if matches!(
                mname.as_str(),
                "pause_for" | "pause_until" | "wake_on" | "suspend"
            ) {
                out.push(FlowStmt::Pause {
                    expr: clean_expr(expr, consts),
                });
                return;
            }
            if is_tail {
                lower_return_value(expr, is_fault_fn, consts, out);
            } else {
                let s = clean_expr(expr, consts);
                if !s.is_empty() {
                    out.push(FlowStmt::Call { expr: s });
                }
            }
        }
        syn::Expr::Call(c) => {
            let fn_s = compact_tokens(&c.func);
            if fn_s.ends_with("pause_for")
                || fn_s.ends_with("pause_until")
                || fn_s.starts_with("Wake::")
            {
                out.push(FlowStmt::Pause {
                    expr: clean_expr(expr, consts),
                });
                return;
            }
            if is_tail {
                lower_return_value(expr, is_fault_fn, consts, out);
            } else {
                let s = clean_expr(expr, consts);
                if !s.is_empty() {
                    out.push(FlowStmt::Call { expr: s });
                }
            }
        }
        syn::Expr::Try(t) => {
            lower_expr(&t.expr, is_tail, is_fault_fn, consts, out);
        }
        _ => {
            if is_tail {
                lower_return_value(expr, is_fault_fn, consts, out);
            } else {
                let s = clean_expr(expr, consts);
                if !s.is_empty() && s != "()" {
                    out.push(FlowStmt::Call { expr: s });
                }
            }
        }
    }
}

fn lower_match_arms(
    m: &syn::ExprMatch,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
) -> Vec<FlowMatchArm> {
    let mut arms = Vec::new();
    for arm in &m.arms {
        let pat = clean_pat(&arm.pat);
        let guard = arm
            .guard
            .as_ref()
            .map(|(_, g)| clean_expr(g, consts));
        let mut body = Vec::new();
        lower_expr(&arm.body, true, is_fault_fn, consts, &mut body);
        // Skip trivial empty `{}` arms unless they are wildcard guards with meaning
        if body.is_empty() && compact_tokens(&arm.body) == "{}" {
            continue;
        }
        arms.push(FlowMatchArm { pat, guard, body });
    }
    arms
}

fn lower_return_value(
    val: &syn::Expr,
    is_fault_fn: bool,
    consts: &BTreeMap<String, String>,
    out: &mut Vec<FlowStmt>,
) {
    let unwrapped = strip_wrappers(val);
    if let syn::Expr::Call(c) = unwrapped {
        let func = compact_tokens(&c.func);
        if func == "Err" || func.ends_with("::Err") {
            let err_s = c
                .args
                .first()
                .map(|a| clean_expr(a, consts))
                .unwrap_or_else(|| "Err".to_string());
            if is_fault_fn || err_s.contains("Fault") {
                out.push(FlowStmt::Fault {
                    err: err_s,
                    when: None,
                });
            } else {
                out.push(FlowStmt::Reject {
                    err: err_s,
                    when: None,
                });
            }
            return;
        }
        if func == "Ok" || func.ends_with("::Ok") {
            let ok_s = c
                .args
                .first()
                .map(|a| clean_expr(a, consts))
                .unwrap_or_else(|| "()".to_string());
            if ok_s != "()" && ok_s != "Idempotent::Executed(())" {
                let trimmed = ok_s
                    .strip_prefix("Idempotent::Executed(")
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(&ok_s)
                    .to_string();
                if trimmed != "()" {
                    out.push(FlowStmt::Return { expr: trimmed });
                }
            }
            return;
        }
    }
    if let syn::Expr::MethodCall(mc) = unwrapped {
        let mname = mc.method.to_string();
        if matches!(
            mname.as_str(),
            "pause_for" | "pause_until" | "wake_on" | "suspend"
        ) {
            out.push(FlowStmt::Pause {
                expr: clean_expr(unwrapped, consts),
            });
            return;
        }
    }
    let s = clean_expr(unwrapped, consts);
    if !s.is_empty() && s != "()" && s != "{}" {
        out.push(FlowStmt::Return { expr: s });
    }
}

fn strip_wrappers(expr: &syn::Expr) -> &syn::Expr {
    match expr {
        syn::Expr::Paren(p) => strip_wrappers(&p.expr),
        syn::Expr::Group(g) => strip_wrappers(&g.expr),
        syn::Expr::Await(a) => strip_wrappers(&a.base),
        syn::Expr::Try(t) => strip_wrappers(&t.expr),
        _ => expr,
    }
}

fn is_noise_macro(name: &str) -> bool {
    matches!(
        name,
        "info"
            | "debug"
            | "trace"
            | "warn"
            | "error"
            | "event"
            | "span"
            | "info_span"
            | "debug_span"
            | "trace_span"
            | "instrument"
            | "println"
            | "eprintln"
            | "dbg"
    )
}

fn is_noise_expr(expr: &syn::Expr) -> bool {
    match expr {
        syn::Expr::Macro(m) => {
            let name = m
                .mac
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            is_noise_macro(&name)
        }
        syn::Expr::MethodCall(mc) => {
            let m = mc.method.to_string();
            if m == "record" {
                let r = compact_tokens(&mc.receiver);
                if r.contains("Span::current") || r.contains("tracing::Span") {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn is_pure_noise_binding(expr: &syn::Expr) -> bool {
    let s = compact_tokens(expr);
    s.contains("Span::current") || s.contains("tracing::")
}

fn clean_pat(pat: &syn::Pat) -> String {
    let raw = compact_tokens(pat);
    raw.strip_prefix("mut ")
        .unwrap_or(&raw)
        .trim()
        .to_string()
}

/// Clean Rust plumbing from an expression string while keeping exact AST identifiers
/// and inlining known module-level `const` values (e.g. `EC_ROLLUP_DEADLINE (6h)`).
pub fn clean_expr(expr: &syn::Expr, consts: &BTreeMap<String, String>) -> String {
    let mut s = strip_dot_await(&compact_tokens(expr));
    for noise in [
        ".clone()",
        ".into()",
        ".lift()",
        "&mut * ctx, ",
        "&mut * ctx",
        "&mut *ctx, ",
        "&mut *ctx",
        "tx.ctx(), ",
        "tx.ctx()",
        "&mut * op, ",
        "&mut * op",
        "&mut *op, ",
        "&mut *op",
    ] {
        s = s.replace(noise, "");
    }
    // Collapse redundant whitespace
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    inline_consts(&out, consts)
}

/// Strip `.await` ONLY when not followed by an identifier character (so `.await_frontier` stays intact!).
fn strip_dot_await(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(".await") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + ".await".len()..];
        let next_is_ident = after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if next_is_ident {
            out.push_str(".await");
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Inline known module-local `const` literal values right after their symbol name:
/// `EC_ROLLUP_DEADLINE` -> `EC_ROLLUP_DEADLINE (6h)`
pub fn inline_consts(text: &str, consts: &BTreeMap<String, String>) -> String {
    if consts.is_empty() {
        return text.to_string();
    }
    let mut result = String::with_capacity(text.len() + 32);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_uppercase() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &text[start..i];
            result.push_str(ident);
            // Don't double-annotate if already followed by ` (`
            let rest = &text[i..];
            if !rest.starts_with(" (")
                && let Some(val) = consts.get(ident)
            {
                result.push_str(&format!(" ({val})"));
            }
        } else {
            let ch = text[i..].chars().next().unwrap();
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    result
}

/// Recursively inline known crate-level `const` literal values across all Flow IR expressions.
pub fn inline_consts_in_flow(stmts: &mut [FlowStmt], consts: &BTreeMap<String, String>) {
    if consts.is_empty() {
        return;
    }
    for st in stmts {
        match st {
            FlowStmt::IdempotentOn { rule } => *rule = inline_consts(rule, consts),
            FlowStmt::Computes { expr, .. }
            | FlowStmt::Call { expr }
            | FlowStmt::Pause { expr }
            | FlowStmt::Return { expr } => *expr = inline_consts(expr, consts),
            FlowStmt::Emit { event } => *event = inline_consts(event, consts),
            FlowStmt::Reject { err, when } | FlowStmt::Fault { err, when } => {
                *err = inline_consts(err, consts);
                if let Some(w) = when {
                    *w = inline_consts(w, consts);
                }
            }
            FlowStmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                *cond = inline_consts(cond, consts);
                inline_consts_in_flow(then_branch, consts);
                inline_consts_in_flow(else_branch, consts);
            }
            FlowStmt::Match { expr, arms } => {
                *expr = inline_consts(expr, consts);
                for arm in arms {
                    if let Some(g) = &mut arm.guard {
                        *g = inline_consts(g, consts);
                    }
                    inline_consts_in_flow(&mut arm.body, consts);
                }
            }
            FlowStmt::For { iter, body, .. } => {
                *iter = inline_consts(iter, consts);
                inline_consts_in_flow(body, consts);
            }
            FlowStmt::Loop { cond, body } => {
                if let Some(c) = cond {
                    *c = inline_consts(c, consts);
                }
                inline_consts_in_flow(body, consts);
            }
        }
    }
}

/// Extract file-level scalar/duration/string constants (`const FOO: T = ...;`)
/// for deterministic inline annotation.
pub fn extract_file_consts(file: &syn::File) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for item in &file.items {
        if let syn::Item::Const(c) = item
            && !crate::ast_util::is_cfg_test(&c.attrs)
        {
            let name = c.ident.to_string();
            if let Some(val) = format_const_expr(&c.expr) {
                out.insert(name, val);
            }
        }
    }
    out
}

fn eval_simple_int(expr: &syn::Expr) -> Option<u64> {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(i),
            ..
        }) => i.base10_parse::<u64>().ok(),
        syn::Expr::Paren(p) => eval_simple_int(&p.expr),
        syn::Expr::Binary(b) => {
            let l = eval_simple_int(&b.left)?;
            let r = eval_simple_int(&b.right)?;
            match b.op {
                syn::BinOp::Mul(_) => l.checked_mul(r),
                syn::BinOp::Add(_) => l.checked_add(r),
                _ => None,
            }
        }
        _ => None,
    }
}

fn format_const_expr(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Lit(l) => match &l.lit {
            syn::Lit::Str(s) => Some(format!("\"{}\"", s.value())),
            syn::Lit::Int(i) => Some(i.to_string()),
            syn::Lit::Float(f) => Some(f.to_string()),
            syn::Lit::Bool(b) => Some(b.value.to_string()),
            _ => None,
        },
        syn::Expr::Macro(m) => {
            let name = m
                .mac
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();
            if matches!(name.as_str(), "dec" | "qty") {
                Some(compact_tokens(&m.mac.tokens))
            } else {
                None
            }
        }
        syn::Expr::Call(c) => {
            let f = compact_tokens(&c.func);
            let last_seg = f.rsplit("::").next().unwrap_or(&f);
            let is_dur = f.contains("Duration::") || f.contains("TimeDelta::");
            if is_dur && let Some(first_arg) = c.args.first() {
                let num_opt = eval_simple_int(first_arg);
                let arg_s = compact_tokens(first_arg);
                return match last_seg {
                    "from_secs" | "seconds" => {
                        if let Some(n) = num_opt {
                            if n >= 3600 && n % 3600 == 0 {
                                Some(format!("{}h", n / 3600))
                            } else if n >= 60 && n % 60 == 0 {
                                Some(format!("{}m", n / 60))
                            } else {
                                Some(format!("{n}s"))
                            }
                        } else {
                            Some(format!("{arg_s}s"))
                        }
                    }
                    "from_millis" | "milliseconds" => Some(format!("{arg_s}ms")),
                    "from_mins" | "minutes" => Some(format!("{arg_s}m")),
                    "from_hours" | "hours" => Some(format!("{arg_s}h")),
                    "days" => Some(format!("{arg_s}d")),
                    _ => None,
                };
            }
            None
        }
        _ => None,
    }
}

fn extract_idempotency_summary(tokens: &str) -> String {
    if let Some(pos) = tokens.find("already_applied") {
        let rest = &tokens[pos..];
        let cleaned = rest
            .strip_prefix("already_applied:")
            .or_else(|| rest.strip_prefix("already_applied :"))
            .unwrap_or(rest)
            .trim()
            .trim_end_matches(',')
            .trim();
        return cleaned.to_string();
    }
    tokens.to_string()
}
