use archetype_ir::{DomainConfigModel, FieldModel, ValueInvariantModel, Visibility};

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, truncate, vis_of};
use crate::{FileFacts, Hook, ParsedFile};

pub struct ValueInvariantsHook;

impl Hook for ValueInvariantsHook {
    fn id(&self) -> &'static str {
        "value-invariants"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        for item in &file.ast.items {
            let syn::Item::Macro(m) = item else {
                continue;
            };
            if is_cfg_test(&m.attrs) {
                continue;
            }
            let mac_name = m
                .mac
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default();

            match mac_name.as_str() {
                "text_newtype_impls" => {
                    let raw = compact_tokens(&m.mac.tokens);
                    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
                    if let Some(name) = parts.first()
                        && !name.is_empty()
                    {
                        let rule = parts[1..].join(", ");
                        out.source_locs.push((
                            format!("value_invariant:{}::{name}", file.crate_name),
                            span_loc(&file.rel_path, m),
                        ));
                        out.value_invariants.push(ValueInvariantModel {
                            name: (*name).to_string(),
                            vis: Visibility::Pub,
                            kind: "text_policy".to_string(),
                            rule: truncate(&rule, 80),
                        });
                    }
                }
                "define_internal_config"
                | "define_exposed_config"
                | "define_domain_config"
                | "define_exposed_domain_config"
                | "define_internal_domain_config" => {
                    let vis = if mac_name.contains("internal") {
                        "internal"
                    } else {
                        "exposed"
                    };
                    if let Some(cfg) = parse_domain_config(&m.mac.tokens, vis) {
                        out.source_locs.push((
                            format!("config:{}::{}", file.crate_name, cfg.key),
                            span_loc(&file.rel_path, m),
                        ));
                        out.configs.push(cfg);
                    }
                }
                _ => {}
            }
        }
    }
}

fn parse_domain_config(
    tokens: &proc_macro2::TokenStream,
    visibility: &str,
) -> Option<DomainConfigModel> {
    let raw = compact_tokens(tokens);
    let key = extract_key_literal(&raw)?;

    // Try to parse the leading struct definition inside define_internal_config! { #[...] pub struct Foo { ... } spec { ... } }
    let mut struct_name: Option<String> = None;
    let mut fields: Vec<FieldModel> = Vec::new();

    if let Some((s_name, s_fields)) = parse_leading_struct(tokens) {
        struct_name = Some(s_name);
        fields = s_fields;
    }

    let ty = if let Some(sn) = &struct_name {
        if fields.is_empty() {
            sn.clone()
        } else {
            let fstr: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {}", f.name, f.ty))
                .collect();
            format!("{sn} {{ {} }}", fstr.join(", "))
        }
    } else {
        raw.split([',', ';', '{'])
            .find(|p| p.contains("ty:") || p.contains("type:"))
            .map(|p| p.trim().to_string())
            .unwrap_or_else(|| truncate(&raw, 60))
    };

    Some(DomainConfigModel {
        key,
        struct_name,
        ty,
        visibility: visibility.to_string(),
        fields,
        default_expr: None,
    })
}

fn extract_key_literal(raw: &str) -> Option<String> {
    if let Some(pos) = raw.find("key:") {
        let after = &raw[pos + 4..];
        if let Some(lit) = after.split('"').nth(1) {
            return Some(lit.to_string());
        }
    }
    raw.split('"').nth(1).map(|s| s.to_string())
}

fn parse_leading_struct(tokens: &proc_macro2::TokenStream) -> Option<(String, Vec<FieldModel>)> {
    let tts: Vec<proc_macro2::TokenTree> = tokens.clone().into_iter().collect();
    // Find `spec` ident separating the struct definition from the spec block
    let end = tts
        .iter()
        .position(|t| matches!(t, proc_macro2::TokenTree::Ident(id) if id == "spec"))
        .unwrap_or(tts.len());
    let prefix: proc_macro2::TokenStream = tts[..end].iter().cloned().collect();
    let item_struct = syn::parse2::<syn::ItemStruct>(prefix).ok()?;
    let mut fields = Vec::new();
    match &item_struct.fields {
        syn::Fields::Named(named) => {
            for f in &named.named {
                let Some(ident) = &f.ident else {
                    continue;
                };
                fields.push(FieldModel {
                    name: ident.to_string(),
                    ty: compact_tokens(&f.ty),
                    vis: vis_of(&f.vis),
                    is_default: false,
                });
            }
        }
        syn::Fields::Unnamed(unnamed) => {
            for (idx, f) in unnamed.unnamed.iter().enumerate() {
                fields.push(FieldModel {
                    name: format!("_{idx}"),
                    ty: compact_tokens(&f.ty),
                    vis: vis_of(&f.vis),
                    is_default: false,
                });
            }
        }
        syn::Fields::Unit => {}
    }
    Some((item_struct.ident.to_string(), fields))
}
