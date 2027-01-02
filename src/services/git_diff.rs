//! Unified-diff parsing and side-by-side row pairing for the Git Inspector modal.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path};

use crate::models::{DiffLineKind, FileDiff, GitDiffSource, SideBySideRow};
use crate::services::git_graph::run_git_readonly;

/// Default maximum number of diff rows kept per file before truncation.
pub const MAX_DIFF_LINES: usize = 1000;

/// Default maximum byte size of diff text kept per file before truncation.
pub const MAX_DIFF_BYTES: usize = 256 * 1024;

/// Maximum number of untracked files included in Working Tree diffs.
pub const MAX_UNTRACKED_FILES: usize = 50;

/// Parses `git diff --unified=3` output into structured [`FileDiff`] entries
/// using [`MAX_DIFF_LINES`] and [`MAX_DIFF_BYTES`] as per-file truncation limits.
pub fn parse_unified_diff(output: &str) -> Vec<FileDiff> {
    parse_unified_diff_with_limits(output, MAX_DIFF_LINES, MAX_DIFF_BYTES)
}

/// Parses `git diff --unified=3` output with explicit per-file truncation limits.
pub fn parse_unified_diff_with_limits(
    output: &str,
    max_lines: usize,
    max_bytes: usize,
) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut current: Option<FileBuilder> = None;

    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(builder) = current.take() {
                files.push(builder.finish());
            }
            let (old_path, new_path) = parse_diff_git_paths(rest);
            current = Some(FileBuilder::new(old_path, new_path, max_lines, max_bytes));
            continue;
        }

        let Some(builder) = current.as_mut() else {
            continue;
        };
        builder.push_line(line);
    }

    if let Some(builder) = current {
        files.push(builder.finish());
    }

    files
}

/// Runs a read-only Git diff for `source` in `dir` and returns parsed [`FileDiff`] entries.
///
/// Supported modes:
/// - [`GitDiffSource::BranchVsBase`]: diffs `merge-base(HEAD, base)..HEAD`
/// - [`GitDiffSource::Commit`]: diffs a single commit via `git show`
/// - [`GitDiffSource::WorkingTree`]: diffs tracked staged and unstaged changes against `HEAD`,
///   plus untracked non-ignored files (up to [`MAX_UNTRACKED_FILES`])
pub fn inspect_git_diff(dir: &Path, source: &GitDiffSource) -> Result<Vec<FileDiff>, String> {
    let is_working_tree = matches!(source, GitDiffSource::WorkingTree);
    let raw = match source {
        GitDiffSource::BranchVsBase { base } => {
            validate_rev(base, "base branch")?;
            let merge_base = run_git_readonly(dir, &["merge-base", "HEAD", base])?
                .trim()
                .to_string();
            let range = format!("{merge_base}..HEAD");
            run_git_readonly(
                dir,
                &["diff", "--unified=3", "--no-color", "-M", &range, "--"],
            )?
        }
        GitDiffSource::Commit { hash } => {
            validate_rev(hash, "commit hash")?;
            run_git_readonly(
                dir,
                &[
                    "show",
                    "--format=",
                    "-m",
                    "--first-parent",
                    "--unified=3",
                    "--no-color",
                    "-M",
                    hash,
                    "--",
                ],
            )?
        }
        GitDiffSource::WorkingTree => {
            if run_git_readonly(dir, &["rev-parse", "--verify", "HEAD"]).is_ok() {
                run_git_readonly(
                    dir,
                    &["diff", "--unified=3", "--no-color", "-M", "HEAD", "--"],
                )?
            } else {
                let mut combined = run_git_readonly(
                    dir,
                    &["diff", "--unified=3", "--no-color", "--cached", "--"],
                )?;
                let unstaged = run_git_readonly(dir, &["diff", "--unified=3", "--no-color", "--"])?;
                combined.push_str(&unstaged);
                combined
            }
        }
    };

    let mut files = parse_unified_diff(&raw);
    if is_working_tree {
        append_untracked_diffs(dir, &mut files);
    }
    Ok(files)
}

fn append_untracked_diffs(dir: &Path, files: &mut Vec<FileDiff>) {
    let Ok(out) = run_git_readonly(dir, &["ls-files", "--others", "--exclude-standard", "-z"])
    else {
        return;
    };

    let mut added_count = 0usize;
    for raw_path in out.split('\0') {
        if added_count >= MAX_UNTRACKED_FILES {
            break;
        }
        let rel = raw_path.trim_matches(['\r', '\n']);
        if rel.is_empty() || files.iter().any(|f| f.path == rel) {
            continue;
        }
        let rel_path = Path::new(rel);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            continue;
        }
        let full_path = dir.join(rel_path);
        // Never follow untracked symlinks (could point outside the repository).
        let Ok(meta) = fs::symlink_metadata(&full_path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Ok(file) = File::open(&full_path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file
            .take((MAX_DIFF_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .is_err()
        {
            continue;
        }
        let size_truncated = bytes.len() > MAX_DIFF_BYTES;
        if size_truncated {
            bytes.truncate(MAX_DIFF_BYTES);
        }
        let mut diff = build_untracked_file_diff(rel, &bytes, MAX_DIFF_LINES, MAX_DIFF_BYTES);
        if size_truncated {
            diff.truncated = true;
        }
        files.push(diff);
        added_count += 1;
    }
}

/// Builds a synthetic [`FileDiff`] with status `"untracked"` from raw file bytes.
///
/// Flags files containing a NUL byte in the first 8 KiB as binary and applies
/// `max_lines` / `max_bytes` truncation limits consistently with tracked diffs.
pub fn build_untracked_file_diff(
    path: &str,
    bytes: &[u8],
    max_lines: usize,
    max_bytes: usize,
) -> FileDiff {
    let sample_len = bytes.len().min(8192);
    if bytes[..sample_len].contains(&0) {
        return FileDiff {
            path: path.to_string(),
            old_path: None,
            status: "untracked".to_string(),
            is_binary: true,
            truncated: false,
            additions: 0,
            deletions: 0,
            rows: Vec::new(),
        };
    }

    let text = String::from_utf8_lossy(bytes);
    let mut rows = Vec::new();
    let mut additions = 0usize;
    let mut bytes_used = 0usize;
    let mut truncated = false;

    for (idx, line) in text.lines().enumerate() {
        additions += 1;
        if truncated {
            continue;
        }
        let line_bytes = line.len() + 1;
        if rows.len() >= max_lines || bytes_used.saturating_add(line_bytes) > max_bytes {
            truncated = true;
            continue;
        }
        bytes_used += line_bytes;
        rows.push(SideBySideRow {
            kind: DiffLineKind::Added,
            left_line_no: None,
            left_text: String::new(),
            right_line_no: Some(idx + 1),
            right_text: line.to_string(),
        });
    }

    FileDiff {
        path: path.to_string(),
        old_path: None,
        status: "untracked".to_string(),
        is_binary: false,
        truncated,
        additions,
        deletions: 0,
        rows,
    }
}

struct FileBuilder {
    path: String,
    old_path: Option<String>,
    status: String,
    is_binary: bool,
    truncated: bool,
    additions: usize,
    deletions: usize,
    rows: Vec<SideBySideRow>,
    bytes_used: usize,
    max_lines: usize,
    max_bytes: usize,
    in_hunk: bool,
    left_line: usize,
    right_line: usize,
    pending_removed: Vec<(usize, String)>,
    pending_added: Vec<(usize, String)>,
}

impl FileBuilder {
    fn new(old_path: String, new_path: String, max_lines: usize, max_bytes: usize) -> Self {
        Self {
            path: new_path,
            old_path: if old_path.is_empty() {
                None
            } else {
                Some(old_path)
            },
            status: "modified".to_string(),
            is_binary: false,
            truncated: false,
            additions: 0,
            deletions: 0,
            rows: Vec::new(),
            bytes_used: 0,
            max_lines,
            max_bytes,
            in_hunk: false,
            left_line: 0,
            right_line: 0,
            pending_removed: Vec::new(),
            pending_added: Vec::new(),
        }
    }

    fn push_line(&mut self, line: &str) {
        if !self.in_hunk {
            if line.starts_with("new file mode") {
                self.status = "added".to_string();
                self.old_path = None;
                return;
            }
            if line.starts_with("deleted file mode") {
                self.status = "deleted".to_string();
                self.old_path = None;
                return;
            }
            if let Some(from) = line.strip_prefix("rename from ") {
                self.status = "renamed".to_string();
                self.old_path = Some(from.trim().to_string());
                return;
            }
            if let Some(to) = line.strip_prefix("rename to ") {
                self.status = "renamed".to_string();
                self.path = to.trim().to_string();
                return;
            }
            if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                self.is_binary = true;
                return;
            }
            if let Some(old) = line.strip_prefix("--- ") {
                if old.trim() == "/dev/null" {
                    self.status = "added".to_string();
                    self.old_path = None;
                }
                return;
            }
            if let Some(new) = line.strip_prefix("+++ ") {
                if new.trim() == "/dev/null" {
                    self.status = "deleted".to_string();
                } else if let Some(stripped) = new.trim().strip_prefix("b/") {
                    self.path = stripped.to_string();
                }
                return;
            }
        }

        if line.starts_with("@@ ") {
            self.flush_pending();
            self.in_hunk = true;
            if let Some((l, r)) = parse_hunk_header(line) {
                self.left_line = l;
                self.right_line = r;
            }
            self.push_row(SideBySideRow {
                kind: DiffLineKind::HunkHeader,
                left_line_no: None,
                left_text: String::new(),
                right_line_no: None,
                right_text: line.to_string(),
            });
            return;
        }

        if !self.in_hunk {
            return;
        }

        if let Some(text) = line.strip_prefix('-') {
            self.deletions += 1;
            let no = self.left_line;
            self.left_line += 1;
            if !self.truncated {
                self.pending_removed.push((no, text.to_string()));
            }
        } else if let Some(text) = line.strip_prefix('+') {
            self.additions += 1;
            let no = self.right_line;
            self.right_line += 1;
            if !self.truncated {
                self.pending_added.push((no, text.to_string()));
            }
        } else if let Some(text) = line.strip_prefix(' ') {
            self.flush_pending();
            let l_no = self.left_line;
            let r_no = self.right_line;
            self.left_line += 1;
            self.right_line += 1;
            self.push_row(SideBySideRow {
                kind: DiffLineKind::Equal,
                left_line_no: Some(l_no),
                left_text: text.to_string(),
                right_line_no: Some(r_no),
                right_text: text.to_string(),
            });
        }
        // Lines like "\ No newline at end of file" are intentionally skipped.
    }

    fn flush_pending(&mut self) {
        let removed = std::mem::take(&mut self.pending_removed);
        let added = std::mem::take(&mut self.pending_added);
        let pair_count = removed.len().max(added.len());

        for i in 0..pair_count {
            let row = match (removed.get(i), added.get(i)) {
                (Some((l_no, l_text)), Some((r_no, r_text))) => SideBySideRow {
                    kind: DiffLineKind::Changed,
                    left_line_no: Some(*l_no),
                    left_text: l_text.clone(),
                    right_line_no: Some(*r_no),
                    right_text: r_text.clone(),
                },
                (Some((l_no, l_text)), None) => SideBySideRow {
                    kind: DiffLineKind::Deleted,
                    left_line_no: Some(*l_no),
                    left_text: l_text.clone(),
                    right_line_no: None,
                    right_text: String::new(),
                },
                (None, Some((r_no, r_text))) => SideBySideRow {
                    kind: DiffLineKind::Added,
                    left_line_no: None,
                    left_text: String::new(),
                    right_line_no: Some(*r_no),
                    right_text: r_text.clone(),
                },
                (None, None) => unreachable!(),
            };
            self.push_row(row);
        }
    }

    fn push_row(&mut self, row: SideBySideRow) {
        if self.truncated {
            return;
        }
        let row_bytes = row.left_text.len() + row.right_text.len();
        if self.rows.len() >= self.max_lines
            || self.bytes_used.saturating_add(row_bytes) > self.max_bytes
        {
            self.truncated = true;
            return;
        }
        self.bytes_used += row_bytes;
        self.rows.push(row);
    }

    fn finish(mut self) -> FileDiff {
        self.flush_pending();
        let old_path = if self.status == "renamed" {
            self.old_path
        } else {
            None
        };
        FileDiff {
            path: self.path,
            old_path,
            status: self.status,
            is_binary: self.is_binary,
            truncated: self.truncated,
            additions: self.additions,
            deletions: self.deletions,
            rows: self.rows,
        }
    }
}

fn validate_rev(rev: &str, label: &str) -> Result<(), String> {
    if rev.trim().is_empty() || rev.starts_with('-') {
        return Err(format!("Invalid {label}: {rev}"));
    }
    Ok(())
}

fn parse_diff_git_paths(rest: &str) -> (String, String) {
    if let Some(stripped) = rest.strip_prefix("a/")
        && let Some((old, new)) = stripped.split_once(" b/")
    {
        return (old.to_string(), new.to_string());
    }
    let mut parts = rest.split_whitespace();
    let old = parts
        .next()
        .unwrap_or("")
        .strip_prefix("a/")
        .unwrap_or("")
        .to_string();
    let new = parts
        .next()
        .unwrap_or("")
        .strip_prefix("b/")
        .unwrap_or("")
        .to_string();
    (old, new)
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (range_part, _) = rest.split_once(" @@")?;
    let (old_part, new_part) = range_part.split_once(" +")?;
    let left = old_part.split(',').next()?.parse::<usize>().ok()?;
    let right = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DiffLineKind;
    use std::fs;
    use std::process::Command;

    #[test]
    fn parses_modified_file_and_pairs_changed_added_deleted_rows() {
        let diff = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,4 +1,5 @@
 fn hello() {
-    let x = 1;
+    let x = 2;
+    let y = 3;
     println!(\"{x}\");
 }
";
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 1);
        let f = &files[0];
        assert_eq!(f.path, "src/lib.rs");
        assert_eq!(f.old_path, None);
        assert_eq!(f.status, "modified");
        assert!(!f.is_binary);
        assert!(!f.truncated);
        assert_eq!(f.additions, 2);
        assert_eq!(f.deletions, 1);

        assert_eq!(f.rows[0].kind, DiffLineKind::HunkHeader);
        assert_eq!(f.rows[0].right_text, "@@ -1,4 +1,5 @@");

        assert_eq!(f.rows[1].kind, DiffLineKind::Equal);
        assert_eq!(f.rows[1].left_line_no, Some(1));
        assert_eq!(f.rows[1].right_line_no, Some(1));

        assert_eq!(f.rows[2].kind, DiffLineKind::Changed);
        assert_eq!(f.rows[2].left_line_no, Some(2));
        assert_eq!(f.rows[2].left_text, "    let x = 1;");
        assert_eq!(f.rows[2].right_line_no, Some(2));
        assert_eq!(f.rows[2].right_text, "    let x = 2;");

        assert_eq!(f.rows[3].kind, DiffLineKind::Added);
        assert_eq!(f.rows[3].left_line_no, None);
        assert_eq!(f.rows[3].left_text, "");
        assert_eq!(f.rows[3].right_line_no, Some(3));
        assert_eq!(f.rows[3].right_text, "    let y = 3;");

        assert_eq!(f.rows[4].kind, DiffLineKind::Equal);
        assert_eq!(f.rows[4].left_line_no, Some(3));
        assert_eq!(f.rows[4].right_line_no, Some(4));
    }

    #[test]
    fn parses_added_deleted_renamed_and_binary_files() {
        let diff = "\
diff --git a/new.txt b/new.txt
new file mode 100644
index 0000000..1111111
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+line one
+line two
diff --git a/old.txt b/old.txt
deleted file mode 100644
index 1111111..0000000
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-gone
diff --git a/from.rs b/to.rs
similarity index 100%
rename from from.rs
rename to to.rs
diff --git a/logo.png b/logo.png
new file mode 100644
index 0000000..3333333
Binary files /dev/null and b/logo.png differ
";
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 4);

        assert_eq!(files[0].status, "added");
        assert_eq!(files[0].path, "new.txt");
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[0].deletions, 0);

        assert_eq!(files[1].status, "deleted");
        assert_eq!(files[1].path, "old.txt");
        assert_eq!(files[1].additions, 0);
        assert_eq!(files[1].deletions, 1);
        assert_eq!(files[1].rows[1].kind, DiffLineKind::Deleted);
        assert_eq!(files[1].rows[1].left_line_no, Some(1));
        assert_eq!(files[1].rows[1].right_line_no, None);

        assert_eq!(files[2].status, "renamed");
        assert_eq!(files[2].old_path.as_deref(), Some("from.rs"));
        assert_eq!(files[2].path, "to.rs");

        assert_eq!(files[3].path, "logo.png");
        assert!(files[3].is_binary);
        assert_eq!(files[3].status, "added");
    }

    #[test]
    fn truncates_large_diffs_by_line_or_byte_limit() {
        let mut diff = String::from(
            "diff --git a/big.txt b/big.txt\n--- /dev/null\n+++ b/big.txt\n@@ -0,0 +1,20 @@\n",
        );
        for i in 1..=20 {
            diff.push_str(&format!("+line {i} with some extra text\n"));
        }

        let by_lines = parse_unified_diff_with_limits(&diff, 5, 100_000);
        assert_eq!(by_lines.len(), 1);
        assert!(by_lines[0].truncated);
        assert!(by_lines[0].rows.len() <= 5);

        let by_bytes = parse_unified_diff_with_limits(&diff, 1000, 40);
        assert_eq!(by_bytes.len(), 1);
        assert!(by_bytes[0].truncated);
    }

    #[test]
    fn returns_empty_vec_for_empty_diff() {
        assert!(parse_unified_diff("").is_empty());
        assert!(parse_unified_diff("   \n\t\n").is_empty());
    }

    #[test]
    fn parses_binary_file_path_containing_spaces() {
        let diff = "\
diff --git a/assets/my logo.png b/assets/my logo.png
new file mode 100644
index 0000000..3333333
Binary files /dev/null and b/assets/my logo.png differ
";
        let files = parse_unified_diff(diff);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "assets/my logo.png");
        assert!(files[0].is_binary);
        assert_eq!(files[0].status, "added");
    }

    #[test]
    fn rejects_option_like_base_and_commit_refs() {
        let dir = std::env::temp_dir();
        let base_err = inspect_git_diff(
            &dir,
            &GitDiffSource::BranchVsBase {
                base: "--all".to_string(),
            },
        )
        .unwrap_err();
        assert!(base_err.contains("Invalid"), "unexpected error: {base_err}");

        let hash_err = inspect_git_diff(
            &dir,
            &GitDiffSource::Commit {
                hash: "--stat".to_string(),
            },
        )
        .unwrap_err();
        assert!(hash_err.contains("Invalid"), "unexpected error: {hash_err}");
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .env("LC_ALL", "C")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git command should run");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn integration_diffs_branch_commit_and_working_tree() {
        let dir = std::env::temp_dir().join(format!("trimdeck-git-diff-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        run_git(&dir, &["init", "-b", "main"]);
        fs::write(dir.join("app.txt"), "one\ntwo\n").unwrap();
        run_git(&dir, &["add", "app.txt"]);

        // Unborn repo working-tree diff (no HEAD yet) shows staged additions.
        let unborn_wt = inspect_git_diff(&dir, &GitDiffSource::WorkingTree)
            .expect("unborn working tree diff succeeds");
        assert_eq!(unborn_wt.len(), 1);
        assert_eq!(unborn_wt[0].path, "app.txt");
        assert_eq!(unborn_wt[0].status, "added");

        run_git(&dir, &["commit", "-m", "base"]);

        run_git(&dir, &["checkout", "-b", "feat/diff"]);
        fs::write(dir.join("app.txt"), "one\nTWO\n").unwrap();
        fs::write(dir.join("extra.txt"), "new file\n").unwrap();
        run_git(&dir, &["add", "app.txt", "extra.txt"]);
        run_git(&dir, &["commit", "-m", "feature commit"]);
        let feat_hash = run_git(&dir, &["rev-parse", "HEAD"]);

        // Branch vs base shows both modified app.txt and added extra.txt.
        let branch_diffs = inspect_git_diff(
            &dir,
            &GitDiffSource::BranchVsBase {
                base: "main".to_string(),
            },
        )
        .expect("branch diff succeeds");
        assert_eq!(branch_diffs.len(), 2);
        assert!(
            branch_diffs
                .iter()
                .any(|f| f.path == "app.txt" && f.status == "modified")
        );
        assert!(
            branch_diffs
                .iter()
                .any(|f| f.path == "extra.txt" && f.status == "added")
        );

        // Single commit diff matches the feature commit.
        let commit_diffs = inspect_git_diff(&dir, &GitDiffSource::Commit { hash: feat_hash })
            .expect("commit diff succeeds");
        assert_eq!(commit_diffs.len(), 2);

        // Working tree diff shows staged, unstaged, and untracked files.
        fs::write(dir.join("app.txt"), "one\nTWO\nthree\n").unwrap();
        run_git(&dir, &["add", "app.txt"]);
        fs::write(dir.join("extra.txt"), "new file\nunstaged\n").unwrap();
        fs::create_dir_all(dir.join(".agent-plans")).unwrap();
        fs::write(dir.join(".agent-plans/plan.md"), "# Plan\nline 2\n").unwrap();
        fs::write(dir.join("blob.bin"), [0u8, 1, 2, 3, 255]).unwrap();
        let wt_diffs = inspect_git_diff(&dir, &GitDiffSource::WorkingTree)
            .expect("working tree diff succeeds");
        assert_eq!(wt_diffs.len(), 4);
        assert!(wt_diffs.iter().any(|f| f.path == "app.txt"));
        assert!(wt_diffs.iter().any(|f| f.path == "extra.txt"));
        let untracked_md = wt_diffs
            .iter()
            .find(|f| f.path == ".agent-plans/plan.md")
            .expect("untracked markdown file should be included");
        assert_eq!(untracked_md.status, "untracked");
        assert!(!untracked_md.is_binary);
        assert_eq!(untracked_md.additions, 2);
        assert_eq!(untracked_md.deletions, 0);
        let untracked_bin = wt_diffs
            .iter()
            .find(|f| f.path == "blob.bin")
            .expect("untracked binary file should be included");
        assert_eq!(untracked_bin.status, "untracked");
        assert!(untracked_bin.is_binary);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_untracked_file_diff_truncates_large_files_and_flags_binary() {
        let mut big = String::new();
        for i in 0..1200 {
            big.push_str(&format!("line {i}\n"));
        }
        let diff =
            build_untracked_file_diff("notes.txt", big.as_bytes(), MAX_DIFF_LINES, MAX_DIFF_BYTES);
        assert_eq!(diff.path, "notes.txt");
        assert_eq!(diff.status, "untracked");
        assert!(!diff.is_binary);
        assert!(diff.truncated);
        assert_eq!(diff.additions, 1200);
        assert_eq!(diff.deletions, 0);
        assert_eq!(diff.rows.len(), MAX_DIFF_LINES);

        let bin = build_untracked_file_diff(
            "img.png",
            b"\x89PNG\r\n\x1a\n\0\0",
            MAX_DIFF_LINES,
            MAX_DIFF_BYTES,
        );
        assert!(bin.is_binary);
        assert!(bin.rows.is_empty());
    }

    #[test]
    fn integration_skips_untracked_symlinks_and_caps_oversized_files() {
        let root = std::env::temp_dir().join(format!("trimdeck-git-wt-sec-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let outside = root.join("secret.txt");
        fs::write(&outside, "outside-secret\n").unwrap();

        run_git(&repo, &["init", "-b", "main"]);
        fs::write(repo.join("tracked.txt"), "ok\n").unwrap();
        run_git(&repo, &["add", "tracked.txt"]);
        run_git(&repo, &["commit", "-m", "initial"]);

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, repo.join("leak-link.txt")).unwrap();

        // Write a file larger than MAX_DIFF_BYTES so we verify bounded reading sets truncated.
        let oversized = "abcdefghij\n".repeat((MAX_DIFF_BYTES / 10) + 50);
        fs::write(repo.join("huge.txt"), oversized).unwrap();

        let diffs = inspect_git_diff(&repo, &GitDiffSource::WorkingTree)
            .expect("working tree diff succeeds");

        assert!(
            !diffs.iter().any(|f| f.path == "leak-link.txt"),
            "untracked symlink must not be read into diff view"
        );
        let huge = diffs
            .iter()
            .find(|f| f.path == "huge.txt")
            .expect("oversized untracked file should still appear");
        assert!(huge.truncated);

        let _ = fs::remove_dir_all(&root);
    }
}
