use archetype_ir::{
    MigrationSchema, SourceLoc, SourceMap, SqlColumnModel, SqlEnumModel, SqlIndexModel,
    SqlObjectModel, SqlTableModel,
};
use archetype_loader::LoadedRepo;

struct SqlStmt {
    text: String,
    start_line: usize,
    end_line: usize,
}

/// Deterministically parses all loaded SQL migration files (`*/migrations/*.sql`) into
/// a structured `MigrationSchema` (tables, columns, constraints, indexes, enums, objects)
/// with exact line-level sourcemaps.
pub fn extract_migrations(repo: &LoadedRepo, sourcemap: &mut SourceMap) -> MigrationSchema {
    let mut schema = MigrationSchema::default();

    for sql_file in repo.files.iter().filter(|f| f.rel_path.ends_with(".sql")) {
        let stmts = split_sql_statements(&sql_file.source);
        for stmt in stmts {
            let loc = SourceLoc {
                file: sql_file.rel_path.clone(),
                start_line: stmt.start_line,
                end_line: stmt.end_line,
            };
            apply_statement(
                &mut schema,
                sourcemap,
                &sql_file.crate_name,
                &sql_file.rel_path,
                &stmt.text,
                &loc,
            );
        }
    }

    for tbl in schema.tables.values_mut() {
        tbl.indexes.sort();
        tbl.indexes.dedup();
    }

    schema
}

fn apply_statement(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    rel_path: &str,
    raw_stmt: &str,
    loc: &SourceLoc,
) {
    let norm = normalize_ws(raw_stmt);
    if norm.is_empty() {
        return;
    }
    let upper = norm.to_ascii_uppercase();

    // Handle `DO $$ BEGIN CREATE TYPE ... AS ENUM (...); EXCEPTION ... END $$`
    if upper.starts_with("DO ") {
        if let Some(pos) = upper.find("CREATE TYPE ") {
            let inner = &norm[pos..];
            if let Some(semi) = inner.find(';') {
                apply_statement(
                    schema,
                    sourcemap,
                    crate_name,
                    rel_path,
                    &inner[..semi],
                    loc,
                );
            }
        }
        return;
    }

    if upper.starts_with("CREATE TABLE ") || upper.starts_with("CREATE UNLOGGED TABLE ") {
        parse_create_table(schema, sourcemap, crate_name, rel_path, &norm, &upper, loc);
    } else if upper.starts_with("ALTER TABLE ") {
        parse_alter_table(schema, sourcemap, crate_name, rel_path, &norm, &upper, loc);
    } else if upper.starts_with("DROP TABLE ") {
        if let Some(name) = extract_name_after_keywords(&norm, &["DROP", "TABLE", "IF", "EXISTS"]) {
            schema.tables.remove(&name);
        }
    } else if upper.starts_with("CREATE INDEX ") || upper.starts_with("CREATE UNIQUE INDEX ") {
        parse_create_index(schema, sourcemap, crate_name, rel_path, &norm, &upper, loc);
    } else if upper.starts_with("DROP INDEX ") {
        if let Some(idx_name) =
            extract_name_after_keywords(&norm, &["DROP", "INDEX", "CONCURRENTLY", "IF", "EXISTS"])
        {
            for tbl in schema.tables.values_mut() {
                tbl.indexes.retain(|i| i.name != idx_name);
            }
        }
    } else if upper.starts_with("CREATE TYPE ") && upper.contains(" AS ENUM") {
        parse_create_enum(schema, sourcemap, crate_name, rel_path, &norm, &upper, loc);
    } else if upper.starts_with("ALTER TYPE ") && upper.contains(" ADD VALUE") {
        parse_alter_enum(schema, sourcemap, &norm, &upper, loc);
    } else if upper.starts_with("CREATE SEQUENCE ") {
        if let Some(name) =
            extract_name_after_keywords(&norm, &["CREATE", "SEQUENCE", "IF", "NOT", "EXISTS"])
        {
            let key = format!("sequence:{name}");
            sourcemap.record(format!("sql_obj:sequence::{name}"), loc.clone());
            schema.objects.insert(
                key,
                SqlObjectModel {
                    kind: "sequence".to_string(),
                    name,
                    crate_name: crate_name.to_string(),
                    file: rel_path.to_string(),
                    definition: norm,
                },
            );
        }
    } else if upper.starts_with("CREATE TRIGGER ") || upper.starts_with("CREATE OR REPLACE TRIGGER ")
    {
        if let Some(name) =
            extract_name_after_keywords(&norm, &["CREATE", "OR", "REPLACE", "TRIGGER"])
        {
            let key = format!("trigger:{name}");
            sourcemap.record(format!("sql_obj:trigger::{name}"), loc.clone());
            schema.objects.insert(
                key,
                SqlObjectModel {
                    kind: "trigger".to_string(),
                    name,
                    crate_name: crate_name.to_string(),
                    file: rel_path.to_string(),
                    definition: norm,
                },
            );
        }
    } else if upper.starts_with("CREATE FUNCTION ")
        || upper.starts_with("CREATE OR REPLACE FUNCTION ")
    {
        if let Some(name) =
            extract_name_after_keywords(&norm, &["CREATE", "OR", "REPLACE", "FUNCTION"])
        {
            let clean_name = name.split('(').next().unwrap_or(&name).to_string();
            let sig = norm
                .find(" AS ")
                .map(|i| norm[..i].trim().to_string())
                .unwrap_or_else(|| norm.clone());
            let key = format!("function:{clean_name}");
            sourcemap.record(format!("sql_obj:function::{clean_name}"), loc.clone());
            schema.objects.insert(
                key,
                SqlObjectModel {
                    kind: "function".to_string(),
                    name: clean_name,
                    crate_name: crate_name.to_string(),
                    file: rel_path.to_string(),
                    definition: sig,
                },
            );
        }
    } else if upper.starts_with("CREATE VIEW ")
        || upper.starts_with("CREATE OR REPLACE VIEW ")
        || upper.starts_with("CREATE MATERIALIZED VIEW ")
    {
        if let Some(name) = extract_name_after_keywords(
            &norm,
            &["CREATE", "OR", "REPLACE", "MATERIALIZED", "VIEW", "IF", "NOT", "EXISTS"],
        ) {
            let key = format!("view:{name}");
            sourcemap.record(format!("sql_obj:view::{name}"), loc.clone());
            schema.objects.insert(
                key,
                SqlObjectModel {
                    kind: "view".to_string(),
                    name,
                    crate_name: crate_name.to_string(),
                    file: rel_path.to_string(),
                    definition: norm,
                },
            );
        }
    }
}

fn parse_create_table(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    rel_path: &str,
    norm: &str,
    upper: &str,
    loc: &SourceLoc,
) {
    let Some(name) = extract_name_after_keywords(
        norm,
        &["CREATE", "UNLOGGED", "TABLE", "IF", "NOT", "EXISTS"],
    ) else {
        return;
    };
    let clean_name = strip_ident_quotes(name.split('(').next().unwrap_or(&name));
    if clean_name.is_empty() {
        return;
    }

    // Handle partition tables (`CREATE TABLE foo_p0 PARTITION OF foo FOR VALUES ...`)
    if let Some(part_pos) = upper.find(" PARTITION OF ") {
        let partition_spec = norm[part_pos + 1..].trim().to_string();
        sourcemap.record(format!("table::{clean_name}"), loc.clone());
        schema.tables.insert(
            clean_name.clone(),
            SqlTableModel {
                name: clean_name,
                crate_name: crate_name.to_string(),
                file: rel_path.to_string(),
                columns: Vec::new(),
                constraints: Vec::new(),
                indexes: Vec::new(),
                partition_by: Some(partition_spec),
            },
        );
        return;
    }

    let Some(open_idx) = norm.find('(') else {
        return;
    };
    let Some(close_idx) = find_matching_paren(norm, open_idx) else {
        return;
    };
    let body = &norm[open_idx + 1..close_idx];
    let tail = norm[close_idx + 1..].trim();
    let tail_upper = tail.to_ascii_uppercase();
    let partition_by = tail_upper
        .find("PARTITION BY ")
        .map(|i| tail[i + "PARTITION BY ".len()..].trim().to_string());

    let mut columns = Vec::new();
    let mut constraints = Vec::new();
    for item in split_top_level_commas_sql(body) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let iu = item.to_ascii_uppercase();
        let is_table_constraint = iu.starts_with("PRIMARY KEY ")
            || iu.starts_with("PRIMARY KEY(")
            || iu.starts_with("UNIQUE ")
            || iu.starts_with("UNIQUE(")
            || iu.starts_with("CHECK ")
            || iu.starts_with("CHECK(")
            || iu.starts_with("FOREIGN KEY ")
            || iu.starts_with("FOREIGN KEY(")
            || iu.starts_with("CONSTRAINT ")
            || iu.starts_with("EXCLUDE ")
            || iu.starts_with("EXCLUDE(");
        if is_table_constraint {
            constraints.push(item.to_string());
        } else {
            let mut parts = item.splitn(2, char::is_whitespace);
            if let (Some(col), Some(def)) = (parts.next(), parts.next()) {
                columns.push(SqlColumnModel {
                    name: strip_ident_quotes(col),
                    definition: def.trim().to_string(),
                });
            }
        }
    }

    sourcemap.record(format!("table::{clean_name}"), loc.clone());
    let entry = schema
        .tables
        .entry(clean_name.clone())
        .or_insert_with(|| SqlTableModel {
            name: clean_name,
            crate_name: crate_name.to_string(),
            file: rel_path.to_string(),
            columns: Vec::new(),
            constraints: Vec::new(),
            indexes: Vec::new(),
            partition_by: None,
        });
    entry.columns = columns;
    entry.constraints = constraints;
    entry.partition_by = partition_by;
    entry.file = rel_path.to_string();
}

fn parse_alter_table(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    rel_path: &str,
    norm: &str,
    _upper: &str,
    loc: &SourceLoc,
) {
    let tokens = split_words_with_offsets(norm);
    let mut i = 0;
    while i < tokens.len()
        && matches!(
            tokens[i].0.to_ascii_uppercase().as_str(),
            "ALTER" | "TABLE" | "IF" | "EXISTS" | "ONLY"
        )
    {
        i += 1;
    }
    let Some((raw_name, _)) = tokens.get(i) else {
        return;
    };
    let tname = strip_ident_quotes(raw_name);
    let Some((_, rest_start)) = tokens.get(i + 1) else {
        return;
    };
    let rest = norm[*rest_start..].trim();

    let tbl = schema
        .tables
        .entry(tname.clone())
        .or_insert_with(|| SqlTableModel {
            name: tname.clone(),
            crate_name: crate_name.to_string(),
            file: rel_path.to_string(),
            columns: Vec::new(),
            constraints: Vec::new(),
            indexes: Vec::new(),
            partition_by: None,
        });
    sourcemap
        .entries
        .entry(format!("table::{tname}"))
        .or_insert(archetype_ir::SourceMapEntry {
            output_line: None,
            file: loc.file.clone(),
            start_line: loc.start_line,
            end_line: loc.end_line,
        });

    for action in split_top_level_commas_sql(rest) {
        let act = action.trim();
        let au = act.to_ascii_uppercase();
        if au.starts_with("ADD COLUMN ") || (au.starts_with("ADD ") && !au.starts_with("ADD CONSTRAINT ") && !au.starts_with("ADD PRIMARY ") && !au.starts_with("ADD UNIQUE") && !au.starts_with("ADD CHECK") && !au.starts_with("ADD FOREIGN ")) {
            let after = strip_leading_keywords(act, &["ADD", "COLUMN", "IF", "NOT", "EXISTS"]);
            let mut parts = after.splitn(2, char::is_whitespace);
            if let (Some(col), Some(def)) = (parts.next(), parts.next()) {
                let cname = strip_ident_quotes(col);
                if let Some(existing) = tbl.columns.iter_mut().find(|c| c.name == cname) {
                    existing.definition = def.trim().to_string();
                } else {
                    tbl.columns.push(SqlColumnModel {
                        name: cname,
                        definition: def.trim().to_string(),
                    });
                }
            }
        } else if au.starts_with("DROP COLUMN ") || (au.starts_with("DROP ") && !au.starts_with("DROP CONSTRAINT ")) {
            let after = strip_leading_keywords(act, &["DROP", "COLUMN", "IF", "EXISTS"]);
            if let Some(col) = after.split_whitespace().next() {
                let cname = strip_ident_quotes(col);
                tbl.columns.retain(|c| c.name != cname);
            }
        } else if au.starts_with("ADD CONSTRAINT ")
            || au.starts_with("ADD UNIQUE")
            || au.starts_with("ADD CHECK")
            || au.starts_with("ADD FOREIGN ")
            || au.starts_with("ADD PRIMARY ")
        {
            let after = strip_leading_keywords(act, &["ADD"]);
            if !tbl.constraints.contains(&after) {
                tbl.constraints.push(after);
            }
        } else if au.starts_with("DROP CONSTRAINT ") {
            let after = strip_leading_keywords(act, &["DROP", "CONSTRAINT", "IF", "EXISTS"]);
            if let Some(cname) = after.split_whitespace().next() {
                let cname = strip_ident_quotes(cname);
                tbl.constraints.retain(|c| !c.contains(&cname));
            }
        } else if au.starts_with("RENAME COLUMN ") {
            let after = strip_leading_keywords(act, &["RENAME", "COLUMN"]);
            let words: Vec<&str> = after.split_whitespace().collect();
            if words.len() >= 3 && words[1].eq_ignore_ascii_case("TO") {
                let old = strip_ident_quotes(words[0]);
                let new = strip_ident_quotes(words[2]);
                if let Some(c) = tbl.columns.iter_mut().find(|c| c.name == old) {
                    c.name = new;
                }
            }
        } else if au.starts_with("ALTER COLUMN ") || au.starts_with("ALTER ") {
            let after = strip_leading_keywords(act, &["ALTER", "COLUMN"]);
            let mut parts = after.splitn(2, char::is_whitespace);
            if let (Some(col), Some(mod_str)) = (parts.next(), parts.next()) {
                let cname = strip_ident_quotes(col);
                if let Some(c) = tbl.columns.iter_mut().find(|c| c.name == cname) {
                    let mu = mod_str.to_ascii_uppercase();
                    if mu.starts_with("SET NOT NULL") && !c.definition.to_ascii_uppercase().contains("NOT NULL") {
                        c.definition.push_str(" NOT NULL");
                    } else if mu.starts_with("DROP NOT NULL") {
                        c.definition = c.definition.replace(" NOT NULL", "").replace(" not null", "");
                    } else if mu.starts_with("TYPE ") {
                        let new_ty = mod_str[5..].trim();
                        c.definition = new_ty.to_string();
                    }
                }
            }
        }
    }
}

fn parse_create_index(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    rel_path: &str,
    norm: &str,
    upper: &str,
    loc: &SourceLoc,
) {
    let unique = upper.starts_with("CREATE UNIQUE INDEX ");
    let Some(idx_name) = extract_name_after_keywords(
        norm,
        &["CREATE", "UNIQUE", "INDEX", "CONCURRENTLY", "IF", "NOT", "EXISTS"],
    ) else {
        return;
    };
    let idx_name = strip_ident_quotes(&idx_name);
    let Some(on_pos) = upper.find(" ON ") else {
        return;
    };
    let after_on = norm[on_pos + 4..].trim();
    let after_on_clean = strip_leading_keywords(after_on, &["ONLY"]);
    let table_raw = after_on_clean
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("");
    let table_name = strip_ident_quotes(table_raw);
    if table_name.is_empty() {
        return;
    }

    let Some(open_cols) = after_on_clean.find('(') else {
        return;
    };
    let Some(close_cols) = find_matching_paren(&after_on_clean, open_cols) else {
        return;
    };
    let columns = after_on_clean[open_cols + 1..close_cols].trim().to_string();
    let rest = after_on_clean[close_cols + 1..].trim();
    let rest_upper = rest.to_ascii_uppercase();

    let (include, where_part) = if let Some(inc_pos) = rest_upper.find("INCLUDE") {
        let after_inc = &rest[inc_pos + "INCLUDE".len()..];
        if let Some(io) = after_inc.find('(')
            && let Some(ic) = find_matching_paren(after_inc, io)
        {
            let inc_cols = after_inc[io + 1..ic].trim().to_string();
            let after_inc_close = after_inc[ic + 1..].trim();
            (Some(inc_cols), after_inc_close.to_string())
        } else {
            (None, rest.to_string())
        }
    } else {
        (None, rest.to_string())
    };

    let wp_upper = where_part.to_ascii_uppercase();
    let where_clause = wp_upper
        .find("WHERE ")
        .map(|w| where_part[w + 6..].trim().to_string());

    sourcemap.record(format!("index:{table_name}::{idx_name}"), loc.clone());
    let tbl = schema
        .tables
        .entry(table_name.clone())
        .or_insert_with(|| SqlTableModel {
            name: table_name,
            crate_name: crate_name.to_string(),
            file: rel_path.to_string(),
            columns: Vec::new(),
            constraints: Vec::new(),
            indexes: Vec::new(),
            partition_by: None,
        });
    tbl.indexes.retain(|i| i.name != idx_name);
    tbl.indexes.push(SqlIndexModel {
        name: idx_name,
        unique,
        columns,
        include,
        where_clause,
    });
}

fn parse_create_enum(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    crate_name: &str,
    rel_path: &str,
    norm: &str,
    upper: &str,
    loc: &SourceLoc,
) {
    let Some(name) = extract_name_after_keywords(norm, &["CREATE", "TYPE"]) else {
        return;
    };
    let name = strip_ident_quotes(&name);
    let Some(enum_pos) = upper.find(" AS ENUM") else {
        return;
    };
    let after = &norm[enum_pos + " AS ENUM".len()..];
    let Some(open) = after.find('(') else {
        return;
    };
    let Some(close) = find_matching_paren(after, open) else {
        return;
    };
    let variants: Vec<String> = split_top_level_commas_sql(&after[open + 1..close])
        .into_iter()
        .map(|s| s.trim().trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if variants.is_empty() {
        return;
    }
    sourcemap.record(format!("sql_enum::{name}"), loc.clone());
    schema.enums.insert(
        name.clone(),
        SqlEnumModel {
            name,
            crate_name: crate_name.to_string(),
            file: rel_path.to_string(),
            variants,
        },
    );
}

fn parse_alter_enum(
    schema: &mut MigrationSchema,
    sourcemap: &mut SourceMap,
    norm: &str,
    upper: &str,
    loc: &SourceLoc,
) {
    let Some(name) = extract_name_after_keywords(norm, &["ALTER", "TYPE"]) else {
        return;
    };
    let name = strip_ident_quotes(&name);
    let Some(pos) = upper.find(" ADD VALUE") else {
        return;
    };
    let after = &norm[pos + " ADD VALUE".len()..];
    if let Some(q1) = after.find('\'')
        && let Some(q2) = after[q1 + 1..].find('\'')
    {
        let val = after[q1 + 1..q1 + 1 + q2].to_string();
        if let Some(en) = schema.enums.get_mut(&name)
            && !en.variants.contains(&val)
        {
            en.variants.push(val);
            sourcemap
                .entries
                .entry(format!("sql_enum::{name}"))
                .or_insert(archetype_ir::SourceMapEntry {
                    output_line: None,
                    file: loc.file.clone(),
                    start_line: loc.start_line,
                    end_line: loc.end_line,
                });
        }
    }
}

fn split_sql_statements(src: &str) -> Vec<SqlStmt> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;

    let mut stmts = Vec::new();
    let mut cur = String::new();
    let mut start_line: Option<usize> = None;
    let mut last_non_ws_line = 1usize;

    while i < n {
        // Line comment `-- ...`
        if i + 1 < n && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment `/* ... */`
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        // Single-quoted string literal `'...'`
        if bytes[i] == b'\'' {
            if start_line.is_none() {
                start_line = Some(line);
            }
            cur.push('\'');
            i += 1;
            while i < n {
                let ch = src[i..].chars().next().unwrap();
                cur.push(ch);
                if ch == '\n' {
                    line += 1;
                }
                i += ch.len_utf8();
                if ch == '\'' {
                    if i < n && bytes[i] == b'\'' {
                        cur.push('\'');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            last_non_ws_line = line;
            continue;
        }
        // Dollar-quoted body `$$...$$` or `$tag$...$tag$`
        if bytes[i] == b'$'
            && let Some(tag_len) = match_dollar_tag(&src[i..])
        {
            let tag = &src[i..i + tag_len];
            if start_line.is_none() {
                start_line = Some(line);
            }
            cur.push_str(tag);
            i += tag_len;
            while i < n {
                if src[i..].starts_with(tag) {
                    cur.push_str(tag);
                    i += tag_len;
                    break;
                }
                let ch = src[i..].chars().next().unwrap();
                cur.push(ch);
                if ch == '\n' {
                    line += 1;
                }
                i += ch.len_utf8();
            }
            last_non_ws_line = line;
            continue;
        }

        let ch = src[i..].chars().next().unwrap();
        i += ch.len_utf8();
        if ch == ';' {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                stmts.push(SqlStmt {
                    text: trimmed.to_string(),
                    start_line: start_line.unwrap_or(line),
                    end_line: last_non_ws_line.max(start_line.unwrap_or(line)),
                });
            }
            cur.clear();
            start_line = None;
            continue;
        }
        if ch == '\n' {
            line += 1;
            cur.push('\n');
        } else {
            if !ch.is_whitespace() {
                if start_line.is_none() {
                    start_line = Some(line);
                }
                last_non_ws_line = line;
            }
            cur.push(ch);
        }
    }

    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        stmts.push(SqlStmt {
            text: trimmed.to_string(),
            start_line: start_line.unwrap_or(line),
            end_line: last_non_ws_line.max(start_line.unwrap_or(line)),
        });
    }

    stmts
}

fn match_dollar_tag(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'$') {
        return None;
    }
    let mut j = 1;
    while j < bytes.len() {
        if bytes[j] == b'$' {
            return Some(j + 1);
        }
        if !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            return None;
        }
        j += 1;
    }
    None
}

fn normalize_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_quote = false;
    let mut prev_ws = true;
    for ch in s.chars() {
        if ch == '\'' {
            in_quote = !in_quote;
            out.push(ch);
            prev_ws = false;
        } else if !in_quote && ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_string()
}

fn strip_ident_quotes(s: &str) -> String {
    s.trim()
        .trim_end_matches(',')
        .trim_end_matches(';')
        .trim_matches('"')
        .to_string()
}

fn extract_name_after_keywords(s: &str, keywords: &[&str]) -> Option<String> {
    for word in s.split_whitespace() {
        let up = word.to_ascii_uppercase();
        if keywords.contains(&up.as_str()) {
            continue;
        }
        return Some(strip_ident_quotes(word));
    }
    None
}

fn strip_leading_keywords(s: &str, keywords: &[&str]) -> String {
    let words = split_words_with_offsets(s);
    for (w, off) in words {
        let up = w.to_ascii_uppercase();
        if !keywords.contains(&up.as_str()) {
            return s[off..].trim().to_string();
        }
    }
    String::new()
}

fn split_words_with_offsets(s: &str) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() {
            if let Some(st) = start.take() {
                out.push((&s[st..i], st));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(st) = start {
        out.push((&s[st..], st));
    }
    out
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_quote = false;
    for (i, ch) in s[open_idx..].char_indices() {
        if ch == '\'' {
            in_quote = !in_quote;
        } else if !in_quote {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(open_idx + i);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn split_top_level_commas_sql(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_quote = false;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        if ch == '\'' {
            in_quote = !in_quote;
        } else if !in_quote {
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    parts.push(s[start..i].to_string());
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < s.len() {
        parts.push(s[start..].to_string());
    }
    parts
}
