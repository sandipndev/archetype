use archetype_ir::{DomainConfigModel, ValueInvariantModel, Visibility};

use crate::ast_util::{compact_tokens, is_cfg_test, span_loc, truncate};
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
                "define_domain_config"
                | "define_exposed_domain_config"
                | "define_internal_domain_config" => {
                    let raw = compact_tokens(&m.mac.tokens);
                    let vis = if mac_name.contains("internal") {
                        "internal"
                    } else {
                        "exposed"
                    };
                    if let Some(cfg) = parse_domain_config(&raw, vis) {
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

fn parse_domain_config(raw: &str, visibility: &str) -> Option<DomainConfigModel> {
    let key = raw.split('"').nth(1).map(|s| s.to_string())?;
    let ty = raw
        .split([',', ';', '{'])
        .find(|p| p.contains("ty:") || p.contains("type:"))
        .map(|p| p.trim().to_string())
        .unwrap_or_else(|| truncate(raw, 60));
    Some(DomainConfigModel {
        key,
        ty,
        visibility: visibility.to_string(),
        default_expr: None,
    })
}
