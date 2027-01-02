//! Live workspace context models (Git repository status, graph, and diffs).

/// Snapshot of a Git repository's current branch and working-tree cleanliness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: String,
    pub dirty: bool,
}

impl GitStatus {
    /// Formats the branch for compact UI display (e.g. `main*` or `feat/nav`).
    pub fn display_label(&self) -> String {
        if self.dirty {
            format!("{}*", self.branch)
        } else {
            self.branch.clone()
        }
    }

    /// Returns the clean identifier to copy to the clipboard.
    ///
    /// Returns the exact branch name on normal branches, the bare short commit
    /// hash (without the leading `@`) on detached `HEAD`, or `"HEAD"` on an
    /// unborn detached state.
    pub fn copy_value(&self) -> String {
        match self.branch.strip_prefix('@') {
            Some(hash) if !hash.is_empty() => hash.to_string(),
            Some(_) => "HEAD".to_string(),
            None => self.branch.clone(),
        }
    }
}

/// Metadata for a single Git commit parsed from `git log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommit {
    /// Full 40-character commit object ID.
    pub hash: String,
    /// Abbreviated commit object ID (typically 7 characters).
    pub short_hash: String,
    /// Parent commit hashes in order (empty for root commits, 2+ for merges).
    pub parents: Vec<String>,
    /// Commit author name.
    pub author: String,
    /// Human-readable relative commit date (e.g. `"2 hours ago"`).
    pub relative_date: String,
    /// First line of the commit message.
    pub subject: String,
    /// Normalized ref decoration badges attached to this commit (e.g. `"HEAD"`, `"main"`, `"origin/main"`).
    pub refs: Vec<String>,
}

/// A commit paired with its computed lane layout for rendering a DAG graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitGraphNode {
    /// Underlying commit metadata.
    pub commit: GitCommit,
    /// Zero-based horizontal lane index assigned to this commit.
    pub lane: usize,
    /// Lane index of each parent commit when visible in the graph.
    pub parent_lanes: Vec<usize>,
    /// Active lane indices passing through this row before/after the commit.
    pub active_lanes: Vec<usize>,
    /// Whether this commit is the merge-base between `HEAD` and the selected base branch.
    pub is_merge_base: bool,
}

/// Complete snapshot of a repository's focused Git graph for the inspector modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitGraphSnapshot {
    /// Current branch name, detached short hash (e.g. `"@9f8e7d6"`), or `"HEAD"`.
    pub current_branch: String,
    /// Whether `HEAD` is detached.
    pub is_detached: bool,
    /// Selected or auto-detected base branch (e.g. `"main"` or `"origin/main"`).
    pub base_branch: Option<String>,
    /// Available local and `origin/*` branch names for the base-branch switcher.
    pub available_branches: Vec<String>,
    /// Commits ahead/behind between `HEAD` and `base_branch` as `(ahead, behind)`.
    pub vs_base: Option<(usize, usize)>,
    /// Commits ahead/behind between `HEAD` and `origin/<current>` as `(ahead, behind)`.
    pub vs_origin: Option<(usize, usize)>,
    /// Merge-base commit hash between `HEAD` and `base_branch`, if one exists.
    pub merge_base: Option<String>,
    /// Ordered graph nodes from newest to oldest.
    pub nodes: Vec<GitGraphNode>,
}

/// Selects which Git diff to compute for the side-by-side viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDiffSource {
    /// Diff from the merge-base of `base` and `HEAD` to `HEAD`.
    BranchVsBase { base: String },
    /// Diff of staged and unstaged changes in the working tree relative to `HEAD`.
    WorkingTree,
    /// Diff introduced by a single commit hash.
    Commit { hash: String },
}

/// Visual classification of a side-by-side diff row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    /// Unified diff hunk header (e.g. `@@ -1,4 +1,5 @@`).
    HunkHeader,
    /// Unchanged context line present on both sides.
    Equal,
    /// Modified pair of deleted (left) and added (right) lines.
    Changed,
    /// Line present only on the right (new) side.
    Added,
    /// Line present only on the left (old) side.
    Deleted,
}

/// One aligned row in a side-by-side diff view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySideRow {
    /// Semantic kind controlling row highlighting.
    pub kind: DiffLineKind,
    /// 1-based line number on the old/left side, if present.
    pub left_line_no: Option<usize>,
    /// Line content on the old/left side (empty for padding or hunk headers).
    pub left_text: String,
    /// 1-based line number on the new/right side, if present.
    pub right_line_no: Option<usize>,
    /// Line content on the new/right side (or hunk header text for `HunkHeader`).
    pub right_text: String,
}

/// Parsed diff for a single changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    /// Current (or destination, for renames) repository-relative path.
    pub path: String,
    /// Previous repository-relative path when the file was renamed.
    pub old_path: Option<String>,
    /// Change status: `"added"`, `"modified"`, `"deleted"`, or `"renamed"`.
    pub status: String,
    /// Whether Git reported this file as binary.
    pub is_binary: bool,
    /// Whether the parsed rows were truncated due to line or byte limits.
    pub truncated: bool,
    /// Total number of added lines across the file (including beyond truncation).
    pub additions: usize,
    /// Total number of deleted lines across the file (including beyond truncation).
    pub deletions: usize,
    /// Aligned rows ready for side-by-side rendering.
    pub rows: Vec<SideBySideRow>,
}
