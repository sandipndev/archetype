export interface SourceLoc {
  file: string;
  start_line: number;
  end_line: number;
}

export interface SpecDiffBlock {
  id: string;
  category: string;
  crate_name: string;
  title: string;
  change: "added" | "removed" | "modified" | "unchanged" | string;
  before: string;
  after: string;
  base_loc: SourceLoc | null;
  head_loc: SourceLoc | null;
}

export interface UiPayload {
  mode: "atlas" | "diff";
  repo_name: string;
  base_ref: string | null;
  head_ref: string;
  repo_root: string | null;
  github_url: string | null;
  head_sha: string | null;
  raw_text: string;
  blocks: SpecDiffBlock[];
}
