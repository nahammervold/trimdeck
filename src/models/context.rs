//! Live workspace context models (Git repository status).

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
