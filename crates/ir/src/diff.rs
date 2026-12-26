use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainDiff {
    pub repo_name: String,
    pub base_ref: String,
    pub head_ref: String,
    pub entities: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrypoints: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ledger: Vec<DiffItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub migrations: Vec<DiffItem>,
    pub warnings: Vec<String>,
}

impl DomainDiff {
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
            && self.values.is_empty()
            && self.services.is_empty()
            && self.effects.is_empty()
            && self.entrypoints.is_empty()
            && self.plans.is_empty()
            && self.ledger.is_empty()
            && self.migrations.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

impl ChangeKind {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Added => "+",
            Self::Removed => "-",
            Self::Modified => "~",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiffItem {
    pub kind: ChangeKind,
    pub node_id: String,
    pub crate_name: String,
    pub summary: String,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiffSourceMap {
    pub base_ref: String,
    pub head_ref: String,
    pub changed_files: BTreeSet<String>,
    pub entries: BTreeMap<String, DiffSourceMapEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSourceMapEntry {
    pub output_line: Option<usize>,
    pub base: Option<crate::SourceLoc>,
    pub head: Option<crate::SourceLoc>,
}
