use archetype_ir::{EscapeHatch, SourceLoc};

use crate::{FileFacts, Hook, ParsedFile};

pub struct VisibilityAndHatchesHook;

impl Hook for VisibilityAndHatchesHook {
    fn id(&self) -> &'static str {
        "visibility"
    }

    fn extract_file(&self, file: &ParsedFile<'_>, out: &mut FileFacts) {
        let is_repo_file = file.rel_path.ends_with("repo.rs") || file.rel_path.contains("/repo/");

        for (idx, line) in file.source.lines().enumerate() {
            let ln = idx + 1;
            let trimmed = line.trim();

            if let Some(pos) = trimmed.find("lint:allow(") {
                let rest = &trimmed[pos..];
                let rule = rest
                    .find(')')
                    .map(|e| &rest[..=e])
                    .unwrap_or(rest)
                    .to_string();
                let id = format!(
                    "hatch:{}::lint_allow::{}::{ln}",
                    file.crate_name, file.rel_path
                );
                out.source_locs.push((
                    id,
                    SourceLoc {
                        file: file.rel_path.clone(),
                        start_line: ln,
                        end_line: ln,
                    },
                ));
                out.escape_hatches.push(EscapeHatch {
                    kind: "lint_allow".to_string(),
                    detail: rule,
                    symbol: file.rel_path.clone(),
                });
            }

            if trimmed.contains("pg_advisory_") {
                let id = format!(
                    "hatch:{}::advisory_lock::{}::{ln}",
                    file.crate_name, file.rel_path
                );
                out.source_locs.push((
                    id,
                    SourceLoc {
                        file: file.rel_path.clone(),
                        start_line: ln,
                        end_line: ln,
                    },
                ));
                out.escape_hatches.push(EscapeHatch {
                    kind: "advisory_lock".to_string(),
                    detail: trimmed.chars().take(80).collect(),
                    symbol: file.rel_path.clone(),
                });
            }

            if trimmed.contains("moka::") && !file.rel_path.contains("use-case") {
                let id = format!("hatch:{}::cache::{}::{ln}", file.crate_name, file.rel_path);
                out.source_locs.push((
                    id,
                    SourceLoc {
                        file: file.rel_path.clone(),
                        start_line: ln,
                        end_line: ln,
                    },
                ));
                out.escape_hatches.push(EscapeHatch {
                    kind: "in_memory_cache".to_string(),
                    detail: trimmed.chars().take(80).collect(),
                    symbol: file.rel_path.clone(),
                });
            }

            if !is_repo_file
                && (trimmed.contains("sqlx::query!(") || trimmed.contains("sqlx::query_as!("))
                && (trimmed.contains("INSERT INTO")
                    || trimmed.contains("UPDATE ")
                    || trimmed.contains("DELETE FROM"))
            {
                let id = format!(
                    "hatch:{}::direct_sql::{}::{ln}",
                    file.crate_name, file.rel_path
                );
                out.source_locs.push((
                    id,
                    SourceLoc {
                        file: file.rel_path.clone(),
                        start_line: ln,
                        end_line: ln,
                    },
                ));
                out.escape_hatches.push(EscapeHatch {
                    kind: "direct_sql_write".to_string(),
                    detail: trimmed.chars().take(80).collect(),
                    symbol: file.rel_path.clone(),
                });
            }
        }
    }
}
