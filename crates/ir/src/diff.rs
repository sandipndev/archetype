use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainDiff {
    pub repo_name: String,
    pub base_ref: String,
    pub head_ref: String,
    pub crate_deps: Vec<CrateDepChange>,
    pub reroutes: Vec<CallPathReroute>,
    pub use_cases: Vec<UseCaseImpact>,
    pub internal_changes: Vec<InternalLogicChange>,
    pub call_path_graph: CallPathDiffGraph,
    pub invariants: Vec<DiffItem>,
    pub ledger: Vec<DiffItem>,
    pub events_and_effects: Vec<DiffItem>,
    pub boundaries_and_authz: Vec<DiffItem>,
    pub escape_hatches: Vec<DiffItem>,
    pub plans: Vec<DiffItem>,
    pub blast_radius: Vec<BlastRadiusItem>,
    pub verify_in_rust: Vec<String>,
    pub warnings: Vec<String>,
}

impl DomainDiff {
    pub fn is_empty(&self) -> bool {
        self.crate_deps.is_empty()
            && self.reroutes.is_empty()
            && self.use_cases.is_empty()
            && self.internal_changes.is_empty()
            && self.invariants.is_empty()
            && self.ledger.is_empty()
            && self.events_and_effects.is_empty()
            && self.boundaries_and_authz.is_empty()
            && self.escape_hatches.is_empty()
            && self.plans.is_empty()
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
pub struct CrateDepChange {
    pub kind: ChangeKind,
    pub from_crate: String,
    pub to_crate: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallPathReroute {
    pub node_id: String,
    pub crate_name: String,
    pub display: String,
    pub removed_edges: Vec<String>,
    pub added_edges: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UseCaseImpactKind {
    Added,
    Removed,
    Rerouted,
    Direct,
    Transitive,
}

impl UseCaseImpactKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "ADDED",
            Self::Removed => "REMOVED",
            Self::Rerouted => "REROUTED",
            Self::Direct => "MODIFIED",
            Self::Transitive => "TRANSITIVE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UseCaseImpact {
    pub impact: UseCaseImpactKind,
    pub entry_id: String,
    pub entry_kind: String,
    pub crate_name: String,
    pub display: String,
    pub summary_tags: Vec<String>,
    pub witness_paths: Vec<Vec<String>>,
    pub touched_configs: Vec<String>,
    pub touched_entities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InternalLogicChange {
    pub node_id: String,
    pub crate_name: String,
    pub display: String,
    pub reached_by: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallPathDiffGraph {
    pub nodes: Vec<DiffGraphNode>,
    pub edges: Vec<DiffGraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiffGraphNode {
    pub id: String,
    pub label: String,
    pub component: String,
    pub crate_name: String,
    pub kind: crate::CallNodeKind,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiffGraphEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub state: String,
    pub is_new_crate_dep: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DiffItem {
    pub kind: ChangeKind,
    pub node_id: String,
    pub crate_name: String,
    pub summary: String,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlastRadiusItem {
    pub touched_node: String,
    pub relation: String,
    pub impacted_node: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiffSourceMap {
    pub base_ref: String,
    pub head_ref: String,
    pub changed_files: BTreeSet<String>,
    pub entries: std::collections::BTreeMap<String, DiffSourceMapEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSourceMapEntry {
    pub output_line: Option<usize>,
    pub base: Option<crate::SourceLoc>,
    pub head: Option<crate::SourceLoc>,
}
