use archetype_ir::{ParamModel, SourceLoc, Visibility};
use quote::ToTokens;
use syn::spanned::Spanned;

pub fn vis_of(vis: &syn::Visibility) -> Visibility {
    match vis {
        syn::Visibility::Public(_) => Visibility::Pub,
        syn::Visibility::Restricted(r) => {
            let p = compact_tokens(&r.path);
            if p == "crate" {
                Visibility::PubCrate
            } else {
                Visibility::PubSuper
            }
        }
        syn::Visibility::Inherited => Visibility::Private,
    }
}

pub fn span_loc(file: &str, spanned: &impl Spanned) -> SourceLoc {
    let sp = spanned.span();
    SourceLoc {
        file: file.to_string(),
        start_line: sp.start().line,
        end_line: sp.end().line,
    }
}

pub fn compact_tokens(tokens: &impl ToTokens) -> String {
    let raw = tokens.to_token_stream().to_string();
    normalize_spaces(&raw)
}

pub fn compact_token_trees(trees: &[proc_macro2::TokenTree]) -> String {
    let ts: proc_macro2::TokenStream = trees.iter().cloned().collect();
    normalize_spaces(&ts.to_string())
}

pub fn split_top_level_commas(ts: proc_macro2::TokenStream) -> Vec<Vec<proc_macro2::TokenTree>> {
    let mut parts = Vec::new();
    let mut cur = Vec::new();
    for tt in ts {
        if let proc_macro2::TokenTree::Punct(ref p) = tt
            && p.as_char() == ','
        {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(tt);
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

pub fn is_option_type(ty_str: &str) -> bool {
    ty_str.starts_with("Option<") || ty_str.contains("::Option<")
}

pub fn result_err_type(ret: &str) -> Option<&str> {
    let start = ret.find("Result<")?;
    let inner = &ret[start + "Result<".len()..];
    let inner = inner.strip_suffix('>')?;
    let mut depth = 0usize;
    for (i, ch) in inner.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return Some(inner[i + 1..].trim()),
            _ => {}
        }
    }
    None
}

pub fn is_fault_return_type(ret: &str) -> bool {
    let Some(err) = result_err_type(ret) else {
        return false;
    };
    let last = err.rsplit("::").next().unwrap_or(err).trim();
    let base = last.split('<').next().unwrap_or(last).trim();
    base == "Fatal" || base.ends_with("Fault")
}

pub fn normalize_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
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
    out.trim()
        .replace(" :: ", "::")
        .replace(" < ", "<")
        .replace("< ", "<")
        .replace(" >", ">")
        .replace(">=", " >=")
        .replace("  >=", " >=")
        .replace("<=", " <=")
        .replace("  <=", " <=")
        .replace("->", " -> ")
        .replace("  -> ", " -> ")
        .replace(" ->  ", " -> ")
        .replace("=>", " => ")
        .replace("  => ", " => ")
        .replace(" =>  ", " => ")
        .replace(" ,", ",")
        .replace(" :", ":")
        .replace(" . ", ".")
        .replace(" (", "(")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(" ?", "?")
        .replace("! ", "!")
        .replace("(& ", "(&")
        .replace(", & ", ", &")
        .replace(" & ", "&")
        .replace(",&", ", &")
        .replace("||", " || ")
        .replace("  || ", " || ")
        .replace(" ||  ", " || ")
        .replace("if * ", "if *")
        .replace("(* ", "(*")
        .replace("= * ", "= *")
}

pub fn strip_simple_deref(expr: &str) -> String {
    let trimmed = expr.trim();
    if let Some(rest) = trimmed.strip_prefix('*') {
        let rest = rest.trim();
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return rest.to_string();
        }
    }
    trimmed.to_string()
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut res: String = s.chars().take(max.saturating_sub(3)).collect();
        res.push_str("...");
        res
    }
}

pub fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        if a.path().is_ident("test") {
            return true;
        }
        if a.path().is_ident("cfg") {
            let t = compact_tokens(&a.meta);
            return !t.contains("not(test)") && t.contains("test");
        }
        false
    })
}

pub fn has_derive(attrs: &[syn::Attribute], name: &str) -> bool {
    for attr in attrs {
        if !attr.path().is_ident("derive") {
            continue;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.segments.last().is_some_and(|s| s.ident == name) {
                found = true;
            }
            Ok(())
        });
        if found {
            return true;
        }
    }
    false
}

pub fn type_last_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        syn::Type::Reference(r) => type_last_ident(&r.elem),
        syn::Type::Paren(p) => type_last_ident(&p.elem),
        syn::Type::Group(g) => type_last_ident(&g.elem),
        _ => None,
    }
}

pub fn generic_type_args(ty: &syn::Type) -> Vec<&syn::Type> {
    let syn::Type::Path(p) = ty else {
        return Vec::new();
    };
    let Some(seg) = p.path.segments.last() else {
        return Vec::new();
    };
    let syn::PathArguments::AngleBracketed(ab) = &seg.arguments else {
        return Vec::new();
    };
    ab.args
        .iter()
        .filter_map(|a| match a {
            syn::GenericArgument::Type(t) => Some(t),
            _ => None,
        })
        .collect()
}

pub fn extract_str_lit(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => Some(s.value()),
        syn::Expr::Paren(p) => extract_str_lit(&p.expr),
        syn::Expr::Group(g) => extract_str_lit(&g.expr),
        _ => None,
    }
}

pub fn extract_const_or_str(expr: &syn::Expr) -> Option<String> {
    if let Some(s) = extract_str_lit(expr) {
        return Some(s);
    }
    match expr {
        syn::Expr::Path(p) => {
            if p.path.segments.len() >= 2
                && p.path
                    .segments
                    .first()
                    .and_then(|s| s.ident.to_string().chars().next())
                    .is_some_and(|c| c.is_ascii_uppercase())
            {
                return Some(compact_tokens(&p.path));
            }
            Some(format!(
                "$const:{}",
                p.path
                    .segments
                    .last()
                    .map(|s| s.ident.to_string())
                    .unwrap_or_default()
            ))
        }
        syn::Expr::Paren(p) => extract_const_or_str(&p.expr),
        syn::Expr::Group(g) => extract_const_or_str(&g.expr),
        _ => None,
    }
}

pub fn fn_params(sig: &syn::Signature) -> Vec<ParamModel> {
    sig.inputs
        .iter()
        .filter_map(|arg| match arg {
            syn::FnArg::Typed(pt) => Some(ParamModel {
                name: compact_tokens(&pt.pat),
                ty: compact_tokens(&pt.ty),
            }),
            syn::FnArg::Receiver(_) => None,
        })
        .collect()
}

pub fn fn_return_type(sig: &syn::Signature) -> String {
    match &sig.output {
        syn::ReturnType::Default => "()".to_string(),
        syn::ReturnType::Type(_, ty) => compact_tokens(ty),
    }
}

pub fn receiver_kind(sig: &syn::Signature) -> Option<ReceiverKind> {
    for arg in &sig.inputs {
        if let syn::FnArg::Receiver(r) = arg {
            return Some(if r.reference.is_some() {
                if r.mutability.is_some() {
                    ReceiverKind::RefMut
                } else {
                    ReceiverKind::Ref
                }
            } else {
                ReceiverKind::Value
            });
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiverKind {
    Ref,
    RefMut,
    Value,
}

pub fn is_err_return_expr(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Return(r) => r.expr.as_deref().and_then(unwrap_err_call),
        syn::Expr::Block(b) => b.block.stmts.last().and_then(|s| match s {
            syn::Stmt::Expr(e, _) => is_err_return_expr(e).or_else(|| unwrap_err_call(e)),
            _ => None,
        }),
        _ => None,
    }
}

pub fn unwrap_err_call(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Call(c) => {
            let func = compact_tokens(&c.func);
            if func == "Err" || func.ends_with("::Err") {
                let inner = c.args.first()?;
                return Some(extract_rejection_leaf_name(inner));
            }
            None
        }
        syn::Expr::Paren(p) => unwrap_err_call(&p.expr),
        syn::Expr::Group(g) => unwrap_err_call(&g.expr),
        _ => None,
    }
}

pub fn extract_rejection_leaf_name(expr: &syn::Expr) -> String {
    match expr {
        syn::Expr::MethodCall(mc)
            if matches!(
                mc.method.to_string().as_str(),
                "into" | "lift" | "into_fault"
            ) =>
        {
            extract_rejection_leaf_name(&mc.receiver)
        }
        syn::Expr::Call(c) => {
            let f = compact_tokens(&c.func);
            if f.ends_with("::from") || f == "Into::into" {
                if let Some(arg) = c.args.first() {
                    return extract_rejection_leaf_name(arg);
                }
            }
            f.rsplit("::").next().unwrap_or(&f).to_string()
        }
        syn::Expr::Struct(s) => compact_tokens(&s.path)
            .rsplit("::")
            .next()
            .unwrap_or("Unknown")
            .to_string(),
        syn::Expr::Path(p) => {
            let full = compact_tokens(p);
            if p.path.segments.len() >= 2 {
                let n = p.path.segments.len();
                format!(
                    "{}::{}",
                    p.path.segments[n - 2].ident,
                    p.path.segments[n - 1].ident
                )
            } else {
                full
            }
        }
        syn::Expr::Paren(p) => extract_rejection_leaf_name(&p.expr),
        syn::Expr::Group(g) => extract_rejection_leaf_name(&g.expr),
        syn::Expr::Block(b) => {
            if let Some(syn::Stmt::Expr(e, _)) = b.block.stmts.last() {
                extract_rejection_leaf_name(e)
            } else {
                compact_tokens(expr)
            }
        }
        _ => compact_tokens(expr),
    }
}
