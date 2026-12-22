use std::collections::BTreeSet;

use archetype_ir::{FaultModel, LiftEdge, RejectionCodeEntry, RejectionModel};

use crate::ast_util::{compact_tokens, has_derive, is_cfg_test, span_loc, type_last_ident, vis_of};
use crate::{FileFacts, Hook, ParsedFile};

pub struct ErrlanesHook;

impl Hook for ErrlanesHook {
    fn id(&self) -> &'static str {
        "errlanes"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        for item in &file.ast.items {
            match item {
                syn::Item::Struct(s) if !is_cfg_test(&s.attrs) => {
                    if has_derive(&s.attrs, "Rejection") {
                        let rej = extract_rejection_struct(s);
                        out.source_locs.push((
                            format!("rejection:{}::{}", file.crate_name, rej.name),
                            span_loc(&file.rel_path, s),
                        ));
                        out.rejections.push(rej);
                    }
                    if has_derive(&s.attrs, "Classify") {
                        let fault = extract_classify_item(&s.ident.to_string(), &s.vis, &s.attrs);
                        out.source_locs.push((
                            format!("fault:{}::{}", file.crate_name, fault.name),
                            span_loc(&file.rel_path, s),
                        ));
                        out.faults.push(fault);
                    }
                }
                syn::Item::Enum(e) if !is_cfg_test(&e.attrs) => {
                    let is_compose = e.attrs.iter().any(|a| {
                        a.path()
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "compose")
                    });
                    if has_derive(&e.attrs, "Rejection") || is_compose {
                        let rej = extract_rejection_enum(e);
                        out.source_locs.push((
                            format!("rejection:{}::{}", file.crate_name, rej.name),
                            span_loc(&file.rel_path, e),
                        ));
                        out.rejections.push(rej);
                    }
                    if has_derive(&e.attrs, "Classify") {
                        let fault = extract_classify_item(&e.ident.to_string(), &e.vis, &e.attrs);
                        out.source_locs.push((
                            format!("fault:{}::{}", file.crate_name, fault.name),
                            span_loc(&file.rel_path, e),
                        ));
                        out.faults.push(fault);
                    }
                }
                _ => {}
            }
        }
    }
}

fn extract_rejection_struct(s: &syn::ItemStruct) -> RejectionModel {
    let mut code = None;
    let mut description = None;
    for attr in &s.attrs {
        if attr.path().is_ident("rejection") {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("code")
                    && let Ok(v) = meta.value()
                    && let Ok(lit) = v.parse::<syn::LitStr>()
                {
                    code = Some(lit.value());
                } else if meta.path.is_ident("description")
                    && let Ok(v) = meta.value()
                    && let Ok(lit) = v.parse::<syn::LitStr>()
                {
                    description = Some(lit.value());
                }
                Ok(())
            });
        }
    }

    let codes = code
        .into_iter()
        .map(|c| RejectionCodeEntry {
            variant: None,
            code: c,
            description: description.clone(),
        })
        .collect();

    RejectionModel {
        name: s.ident.to_string(),
        vis: vis_of(&s.vis),
        is_leaf: true,
        codes,
        composes: BTreeSet::new(),
        delegates: BTreeSet::new(),
        lifts: Vec::new(),
    }
}

fn extract_rejection_enum(e: &syn::ItemEnum) -> RejectionModel {
    let mut codes = Vec::new();
    let mut composes = BTreeSet::new();
    let mut delegates = BTreeSet::new();
    let mut lifts = Vec::new();

    for attr in &e.attrs {
        let last = attr
            .path()
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if last == "compose" {
            let raw = compact_tokens(&attr.meta);
            if let Some(inner) = raw
                .find('(')
                .and_then(|s| raw.rfind(')').map(|e| &raw[s + 1..e]))
            {
                for part in inner.split(',') {
                    let p = part.trim();
                    if !p.is_empty() && !p.contains('=') {
                        composes.insert(p.rsplit("::").next().unwrap_or(p).to_string());
                    }
                }
            }
        } else if last == "lift" {
            let raw = compact_tokens(&attr.meta);
            if let Some(inner) = raw
                .find('(')
                .and_then(|s| raw.rfind(')').map(|e| &raw[s + 1..e]))
            {
                let first = inner.split(',').next().unwrap_or("").trim();
                if !first.contains("::") && !first.is_empty() {
                    let unhandled_fatal = inner.contains("unhandled = fatal");
                    if !lifts.iter().any(|l: &LiftEdge| l.source == first) {
                        lifts.push(LiftEdge {
                            source: first.to_string(),
                            unhandled_fatal,
                        });
                    }
                }
            }
        }
    }

    for v in &e.variants {
        let mut is_delegate = false;
        let mut v_code = None;
        let mut v_desc = None;
        for attr in &v.attrs {
            if attr.path().is_ident("rejection") {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("delegate") {
                        is_delegate = true;
                    } else if meta.path.is_ident("code")
                        && let Ok(val) = meta.value()
                        && let Ok(lit) = val.parse::<syn::LitStr>()
                    {
                        v_code = Some(lit.value());
                    } else if meta.path.is_ident("description")
                        && let Ok(val) = meta.value()
                        && let Ok(lit) = val.parse::<syn::LitStr>()
                    {
                        v_desc = Some(lit.value());
                    }
                    Ok(())
                });
            }
        }
        if is_delegate {
            if let syn::Fields::Unnamed(u) = &v.fields
                && let Some(first) = u.unnamed.first()
                && let Some(ty_name) = type_last_ident(&first.ty)
            {
                delegates.insert(ty_name);
            }
        } else if let Some(c) = v_code {
            codes.push(RejectionCodeEntry {
                variant: Some(v.ident.to_string()),
                code: c,
                description: v_desc,
            });
        }
    }

    let is_leaf = composes.is_empty() && delegates.is_empty() && !codes.is_empty();

    RejectionModel {
        name: e.ident.to_string(),
        vis: vis_of(&e.vis),
        is_leaf,
        codes,
        composes,
        delegates,
        lifts,
    }
}

fn extract_classify_item(
    name: &str,
    vis: &syn::Visibility,
    attrs: &[syn::Attribute],
) -> FaultModel {
    let mut classification = "Fault".to_string();
    for attr in attrs {
        if attr.path().is_ident("classify") {
            classification = compact_tokens(&attr.meta);
        }
    }
    FaultModel {
        name: name.to_string(),
        vis: vis_of(vis),
        classification,
    }
}
