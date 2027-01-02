//! Focused Git commit-graph inspection and lane layout calculation.

use std::path::Path;
use std::process::Command;

use crate::models::{GitCommit, GitGraphNode, GitGraphSnapshot};

/// Maximum number of commits loaded for the focused graph view.
pub const MAX_GRAPH_COMMITS: usize = 100;

/// Maximum number of additional local branches included alongside `HEAD` and `base`.
const MAX_EXTRA_LOCAL_BRANCHES: usize = 12;

/// Detects the default base branch from available refs and optional `origin/HEAD` target.
///
/// Precedence order:
/// 1. `origin_head` (stripped of `refs/remotes/` if present) when present in `available_refs`
/// 2. `"main"`
/// 3. `"master"`
/// 4. First available ref in `available_refs`
/// 5. `None`
pub fn detect_base_branch(origin_head: Option<&str>, available_refs: &[String]) -> Option<String> {
    if let Some(raw) = origin_head {
        let normalized = raw
            .trim()
            .strip_prefix("refs/remotes/")
            .unwrap_or(raw.trim());
        if !normalized.is_empty() && available_refs.iter().any(|r| r == normalized) {
            return Some(normalized.to_string());
        }
    }

    for candidate in ["main", "master"] {
        if available_refs.iter().any(|r| r == candidate) {
            return Some(candidate.to_string());
        }
    }

    available_refs.first().cloned()
}

/// Parses `\x1f`/`\x1e`-delimited `git log` output into structured [`GitCommit`] records.
pub fn parse_git_log_output(output: &str) -> Vec<GitCommit> {
    let mut commits = Vec::new();
    for record in output.split('\x1e') {
        let record = record.trim_matches(|c| c == '\n' || c == '\r');
        if record.is_empty() {
            continue;
        }
        let mut fields = record.split('\x1f');
        let Some(hash) = fields.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let short_hash = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| hash.chars().take(7).collect());
        let parents = fields
            .next()
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let author = fields.next().unwrap_or("").trim().to_string();
        let relative_date = fields.next().unwrap_or("").trim().to_string();
        let subject = fields.next().unwrap_or("").trim().to_string();
        let refs = parse_decorations(fields.next().unwrap_or(""));

        commits.push(GitCommit {
            hash: hash.to_string(),
            short_hash,
            parents,
            author,
            relative_date,
            subject,
            refs,
        });
    }
    commits
}

fn parse_decorations(raw: &str) -> Vec<String> {
    let mut refs = Vec::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((left, right)) = item.split_once(" -> ") {
            let left = left.trim();
            let right = right.trim();
            if !left.is_empty() {
                refs.push(left.to_string());
            }
            if !right.is_empty() {
                refs.push(right.to_string());
            }
        } else {
            refs.push(item.to_string());
        }
    }
    refs
}

/// Parses `git rev-list --left-right --count` output (`"<left>\t<right>"`).
pub fn parse_ahead_behind(output: &str) -> Option<(usize, usize)> {
    let mut parts = output.split_whitespace();
    let left = parts.next()?.parse::<usize>().ok()?;
    let right = parts.next()?.parse::<usize>().ok()?;
    Some((left, right))
}

/// Assigns horizontal lane indices to commits ordered newest-to-oldest.
pub fn layout_graph_lanes(commits: Vec<GitCommit>, merge_base: Option<&str>) -> Vec<GitGraphNode> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut nodes = Vec::with_capacity(commits.len());

    for commit in commits {
        let lane = match lanes
            .iter()
            .position(|slot| slot.as_deref() == Some(commit.hash.as_str()))
        {
            Some(idx) => idx,
            None => allocate_lane(&mut lanes, Some(commit.hash.clone())),
        };

        // Snapshot active lanes occupied at this row (including the current commit's lane).
        let active_lanes: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                if slot.is_some() || idx == lane {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect();

        // Clear duplicate expectations pointing to this commit (e.g., two branches merging here).
        for (idx, slot) in lanes.iter_mut().enumerate() {
            if idx != lane && slot.as_deref() == Some(commit.hash.as_str()) {
                *slot = None;
            }
        }

        // Route parents onto lanes.
        let mut parent_lanes = Vec::with_capacity(commit.parents.len());
        if commit.parents.is_empty() {
            lanes[lane] = None;
        } else {
            let first_parent = &commit.parents[0];
            if let Some(existing) = lanes
                .iter()
                .position(|slot| slot.as_deref() == Some(first_parent.as_str()))
            {
                lanes[lane] = None;
                parent_lanes.push(existing);
            } else {
                lanes[lane] = Some(first_parent.clone());
                parent_lanes.push(lane);
            }

            for parent in commit.parents.iter().skip(1) {
                let p_lane = match lanes
                    .iter()
                    .position(|slot| slot.as_deref() == Some(parent.as_str()))
                {
                    Some(existing) => existing,
                    None => allocate_lane(&mut lanes, Some(parent.clone())),
                };
                parent_lanes.push(p_lane);
            }
        }

        while matches!(lanes.last(), Some(None)) {
            lanes.pop();
        }

        let is_merge_base = merge_base == Some(commit.hash.as_str());
        nodes.push(GitGraphNode {
            commit,
            lane,
            parent_lanes,
            active_lanes,
            is_merge_base,
        });
    }

    nodes
}

fn allocate_lane(lanes: &mut Vec<Option<String>>, value: Option<String>) -> usize {
    if let Some(idx) = lanes.iter().position(Option::is_none) {
        lanes[idx] = value;
        idx
    } else {
        lanes.push(value);
        lanes.len() - 1
    }
}

/// Runs a read-only `git` command in `dir` with `LC_ALL=C` and `--no-optional-locks`.
pub(crate) fn run_git_readonly(dir: &Path, args: &[&str]) -> Result<String, String> {
    if !dir.is_dir() {
        return Err(format!("Directory does not exist: {}", dir.display()));
    }
    let output = Command::new("git")
        .env("LC_ALL", "C")
        .args(["--no-optional-locks", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to run git: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("git exited with status {}", output.status)
        } else {
            stderr
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Inspects the Git repository at `dir` and returns a focused graph snapshot.
///
/// Runs all `git` subprocesses with `LC_ALL=C`, `--no-optional-locks`, and `-C <dir>`.
/// Returns `Ok` with an empty `nodes` list for unborn repositories, or `Err` if `dir`
/// is not a Git repository or a required `git` command fails.
pub fn inspect_git_graph(
    dir: &Path,
    preferred_base: Option<&str>,
) -> Result<GitGraphSnapshot, String> {
    // Verify we are inside a Git work tree first.
    run_git_readonly(dir, &["rev-parse", "--git-dir"])?;

    let (current_branch, is_detached) = read_head_label(dir);
    let available_branches = list_available_branches(dir);

    // Check whether HEAD resolves to a commit (unborn repos have no commits yet).
    let head_exists = run_git_readonly(dir, &["rev-parse", "--verify", "HEAD"]).is_ok();
    if !head_exists {
        return Ok(GitGraphSnapshot {
            current_branch,
            is_detached,
            base_branch: preferred_base.map(str::to_string),
            available_branches,
            vs_base: None,
            vs_origin: None,
            merge_base: None,
            nodes: Vec::new(),
        });
    }

    let origin_head = run_git_readonly(
        dir,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .ok()
    .map(|s| s.trim().to_string());

    let base_branch = preferred_base
        .map(str::trim)
        .filter(|b| !b.is_empty() && available_branches.iter().any(|r| r == b))
        .map(str::to_string)
        .or_else(|| detect_base_branch(origin_head.as_deref(), &available_branches));

    let merge_base = base_branch.as_deref().and_then(|base| {
        run_git_readonly(dir, &["merge-base", "HEAD", base])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });

    let vs_base = base_branch.as_deref().and_then(|base| {
        let range = format!("HEAD...{base}");
        run_git_readonly(dir, &["rev-list", "--left-right", "--count", &range])
            .ok()
            .and_then(|out| parse_ahead_behind(&out))
    });

    let origin_current = if !is_detached {
        let candidate = format!("origin/{current_branch}");
        available_branches
            .iter()
            .any(|b| b == &candidate)
            .then_some(candidate)
    } else {
        None
    };

    let vs_origin = origin_current.as_deref().and_then(|remote_ref| {
        let range = format!("HEAD...{remote_ref}");
        run_git_readonly(dir, &["rev-list", "--left-right", "--count", &range])
            .ok()
            .and_then(|out| parse_ahead_behind(&out))
    });

    // Build focused revision list: HEAD, base, origin/<base>, origin/<current>,
    // plus local feature branches so they appear alongside main in the graph.
    let mut revs: Vec<String> = vec!["HEAD".to_string()];
    if let Some(base) = base_branch.as_deref() {
        revs.push(base.to_string());
        if !base.starts_with("origin/") {
            let origin_base = format!("origin/{base}");
            if available_branches.iter().any(|b| b == &origin_base) {
                revs.push(origin_base);
            }
        }
    }
    if let Some(origin_cur) = origin_current
        && !revs.contains(&origin_cur)
    {
        revs.push(origin_cur);
    }
    let mut extra_local = 0usize;
    for branch in &available_branches {
        if extra_local >= MAX_EXTRA_LOCAL_BRANCHES {
            break;
        }
        if !branch.starts_with("origin/")
            && (is_detached || branch != &current_branch)
            && !revs.iter().any(|r| r == branch)
        {
            revs.push(branch.clone());
            extra_local += 1;
        }
    }

    let max_count = format!("--max-count={MAX_GRAPH_COMMITS}");
    let mut log_args = vec![
        "log",
        "--topo-order",
        "--decorate=short",
        "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ar%x1f%s%x1f%D%x1e",
        &max_count,
    ];
    for rev in &revs {
        log_args.push(rev.as_str());
    }
    log_args.push("--");

    let log_out = run_git_readonly(dir, &log_args)?;
    let commits = parse_git_log_output(&log_out);
    let nodes = layout_graph_lanes(commits, merge_base.as_deref());

    Ok(GitGraphSnapshot {
        current_branch,
        is_detached,
        base_branch,
        available_branches,
        vs_base,
        vs_origin,
        merge_base,
        nodes,
    })
}

fn read_head_label(dir: &Path) -> (String, bool) {
    if let Ok(sym) = run_git_readonly(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
        let name = sym.trim();
        if !name.is_empty() {
            return (name.to_string(), false);
        }
    }

    if let Ok(hash) = run_git_readonly(dir, &["rev-parse", "--short=7", "HEAD"]) {
        let short = hash.trim();
        if !short.is_empty() {
            return (format!("@{short}"), true);
        }
    }

    ("HEAD".to_string(), true)
}

fn list_available_branches(dir: &Path) -> Vec<String> {
    let Ok(out) = run_git_readonly(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes/origin",
        ],
    ) else {
        return Vec::new();
    };

    let mut branches = Vec::new();
    for line in out.lines() {
        let name = line.trim();
        if name.is_empty() || name == "origin" || name == "origin/HEAD" {
            continue;
        }
        if !branches.iter().any(|b| b == name) {
            branches.push(name.to_string());
        }
    }
    branches
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn refs(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn commit(hash: &str, parents: &[&str], refs: &[&str], subject: &str) -> GitCommit {
        GitCommit {
            hash: hash.to_string(),
            short_hash: hash.chars().take(7).collect(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: "Dev".to_string(),
            relative_date: "1 hour ago".to_string(),
            subject: subject.to_string(),
            refs: refs.iter().map(|r| r.to_string()).collect(),
        }
    }

    #[test]
    fn detects_base_branch_in_priority_order() {
        let with_all = refs(&["develop", "main", "master", "origin/develop"]);
        assert_eq!(
            detect_base_branch(Some("origin/develop"), &with_all),
            Some("origin/develop".to_string())
        );
        // Strips refs/remotes/ prefix if passed directly from symbolic-ref.
        assert_eq!(
            detect_base_branch(Some("refs/remotes/origin/develop"), &with_all),
            Some("origin/develop".to_string())
        );
        // Falls back to main when origin/HEAD is missing or not in available_refs.
        assert_eq!(
            detect_base_branch(None, &refs(&["develop", "master", "main"])),
            Some("main".to_string())
        );
        assert_eq!(
            detect_base_branch(Some("origin/missing"), &refs(&["develop", "main"])),
            Some("main".to_string())
        );
        // Falls back to master when main is absent.
        assert_eq!(
            detect_base_branch(None, &refs(&["develop", "master"])),
            Some("master".to_string())
        );
        // Falls back to first available ref when neither main nor master exists.
        assert_eq!(
            detect_base_branch(None, &refs(&["trunk", "release"])),
            Some("trunk".to_string())
        );
        assert_eq!(detect_base_branch(None, &[]), None);
    }

    #[test]
    fn parses_delimited_git_log_output_with_refs_and_parents() {
        let raw = concat!(
            "aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111\x1f",
            "aaaa111\x1f",
            "bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222 cccc3333cccc3333cccc3333cccc3333cccc3333\x1f",
            "Alice\x1f",
            "2 hours ago\x1f",
            "Merge branch 'main' into feat/ui\x1f",
            "HEAD -> feat/ui, origin/feat/ui, tag: v0.1.0\x1e",
            "bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222\x1f",
            "bbbb222\x1f",
            "\x1f",
            "Bob\x1f",
            "3 days ago\x1f",
            "Initial commit\x1f",
            "\x1e"
        );

        let parsed = parse_git_log_output(raw);
        assert_eq!(parsed.len(), 2);

        assert_eq!(parsed[0].hash, "aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111");
        assert_eq!(parsed[0].short_hash, "aaaa111");
        assert_eq!(
            parsed[0].parents,
            vec![
                "bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222",
                "cccc3333cccc3333cccc3333cccc3333cccc3333"
            ]
        );
        assert_eq!(parsed[0].author, "Alice");
        assert_eq!(parsed[0].relative_date, "2 hours ago");
        assert_eq!(parsed[0].subject, "Merge branch 'main' into feat/ui");
        assert_eq!(
            parsed[0].refs,
            vec!["HEAD", "feat/ui", "origin/feat/ui", "tag: v0.1.0"]
        );

        assert_eq!(parsed[1].parents, Vec::<String>::new());
        assert_eq!(parsed[1].refs, Vec::<String>::new());
    }

    #[test]
    fn parses_ahead_behind_counts() {
        assert_eq!(parse_ahead_behind("3\t1\n"), Some((3, 1)));
        assert_eq!(parse_ahead_behind("0 0"), Some((0, 0)));
        assert_eq!(parse_ahead_behind("invalid"), None);
    }

    #[test]
    fn layouts_linear_branch_on_single_lane() {
        let commits = vec![
            commit("c3", &["c2"], &["HEAD", "main"], "third"),
            commit("c2", &["c1"], &[], "second"),
            commit("c1", &[], &[], "first"),
        ];
        let nodes = layout_graph_lanes(commits, Some("c1"));
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().all(|n| n.lane == 0));
        assert!(!nodes[0].is_merge_base);
        assert!(nodes[2].is_merge_base);
    }

    #[test]
    fn layouts_diverged_feature_and_origin_refs_on_separate_lanes() {
        // f2 -> f1 -> base
        // m2 -> base
        let commits = vec![
            commit("f2", &["f1"], &["HEAD", "feat"], "feat 2"),
            commit("m2", &["base"], &["main", "origin/main"], "main 2"),
            commit("f1", &["base"], &["origin/feat"], "feat 1"),
            commit("base", &[], &[], "common base"),
        ];
        let nodes = layout_graph_lanes(commits, Some("base"));
        assert_eq!(nodes[0].lane, 0); // f2
        assert_eq!(nodes[1].lane, 1); // m2 on separate lane
        assert_eq!(nodes[2].lane, 0); // f1 stays on lane 0
        // base converges to the lane expected by m2 and f1
        assert_eq!(nodes[3].lane, nodes[1].parent_lanes[0]);
        assert_eq!(nodes[3].lane, nodes[2].parent_lanes[0]);
        assert!(nodes[3].is_merge_base);
    }

    #[test]
    fn layouts_merge_commit_joining_lanes() {
        // merge (parents: f1, m1)
        // m1 (parent: base)
        // f1 (parent: base)
        // base
        let commits = vec![
            commit("merge", &["f1", "m1"], &["HEAD", "feat"], "merge main"),
            commit("m1", &["base"], &["main"], "main tip"),
            commit("f1", &["base"], &[], "feat tip"),
            commit("base", &[], &[], "base"),
        ];
        let nodes = layout_graph_lanes(commits, Some("base"));
        assert_eq!(nodes[0].lane, 0);
        assert_eq!(nodes[0].parent_lanes, vec![0, 1]);
        assert_eq!(nodes[1].lane, 1); // m1
        assert_eq!(nodes[2].lane, 0); // f1
        assert_eq!(nodes[3].lane, nodes[1].parent_lanes[0]);
        assert_eq!(nodes[3].lane, nodes[2].parent_lanes[0]);
        assert!(nodes[3].is_merge_base);
    }

    fn run_git(dir: &Path, args: &[&str]) {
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
    }

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("trimdeck-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn integration_inspects_diverged_repo_with_fake_origin() {
        let root = make_temp_dir("git-graph");
        let bare = root.join("origin.git");
        let work = root.join("work");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&work).unwrap();

        run_git(&bare, &["init", "--bare", "-b", "main"]);
        run_git(&work, &["init", "-b", "main"]);
        run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);

        fs::write(work.join("file.txt"), "base\n").unwrap();
        run_git(&work, &["add", "file.txt"]);
        run_git(&work, &["commit", "-m", "base commit"]);
        run_git(&work, &["push", "-u", "origin", "main"]);

        // Advance main locally (so main is ahead of origin/main).
        run_git(&work, &["checkout", "-b", "feat/graph"]);
        fs::write(work.join("feat.txt"), "feat 1\n").unwrap();
        run_git(&work, &["add", "feat.txt"]);
        run_git(&work, &["commit", "-m", "feat commit 1"]);
        run_git(&work, &["push", "-u", "origin", "feat/graph"]);

        fs::write(work.join("feat.txt"), "feat 2\n").unwrap();
        run_git(&work, &["add", "feat.txt"]);
        run_git(&work, &["commit", "-m", "feat commit 2"]);

        // Also advance main after branching.
        run_git(&work, &["checkout", "main"]);
        fs::write(work.join("main.txt"), "main 2\n").unwrap();
        run_git(&work, &["add", "main.txt"]);
        run_git(&work, &["commit", "-m", "main commit 2"]);
        run_git(&work, &["checkout", "feat/graph"]);

        let snap = inspect_git_graph(&work, None).expect("inspect_git_graph should succeed");
        assert_eq!(snap.current_branch, "feat/graph");
        assert!(!snap.is_detached);
        assert_eq!(snap.base_branch.as_deref(), Some("main"));
        assert_eq!(snap.vs_base, Some((2, 1)));
        assert_eq!(snap.vs_origin, Some((1, 0)));
        assert!(snap.merge_base.is_some());
        assert!(snap.nodes.iter().any(|n| n.is_merge_base));
        assert!(snap.nodes.len() >= 4);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn integration_handles_detached_head_and_unborn_repo() {
        let root = make_temp_dir("git-graph-edge");
        let unborn = root.join("unborn");
        fs::create_dir_all(&unborn).unwrap();
        run_git(&unborn, &["init", "-b", "main"]);

        let unborn_snap = inspect_git_graph(&unborn, None).expect("unborn repo succeeds");
        assert_eq!(unborn_snap.current_branch, "main");
        assert!(unborn_snap.nodes.is_empty());

        fs::write(unborn.join("a.txt"), "hello\n").unwrap();
        run_git(&unborn, &["add", "a.txt"]);
        run_git(&unborn, &["commit", "-m", "initial"]);
        run_git(&unborn, &["checkout", "--detach", "HEAD"]);

        let detached_snap = inspect_git_graph(&unborn, None).expect("detached repo succeeds");
        assert!(detached_snap.is_detached);
        assert!(detached_snap.current_branch.starts_with('@'));
        assert_eq!(detached_snap.nodes.len(), 1);

        let non_git = root.join("not-a-repo");
        fs::create_dir_all(&non_git).unwrap();
        assert!(inspect_git_graph(&non_git, None).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn integration_includes_local_feature_branches_alongside_main() {
        let root = make_temp_dir("git-graph-feature-side");
        run_git(&root, &["init", "-b", "main"]);
        fs::write(root.join("base.txt"), "base\n").unwrap();
        run_git(&root, &["add", "base.txt"]);
        run_git(&root, &["commit", "-m", "base commit"]);

        run_git(&root, &["checkout", "-b", "feat/side"]);
        fs::write(root.join("side.txt"), "side work\n").unwrap();
        run_git(&root, &["add", "side.txt"]);
        run_git(&root, &["commit", "-m", "side feature commit"]);

        run_git(&root, &["checkout", "main"]);
        fs::write(root.join("main.txt"), "main work\n").unwrap();
        run_git(&root, &["add", "main.txt"]);
        run_git(&root, &["commit", "-m", "main commit"]);

        let snap = inspect_git_graph(&root, None).expect("inspect_git_graph should succeed");
        assert_eq!(snap.current_branch, "main");
        assert!(
            snap.nodes
                .iter()
                .any(|n| n.commit.refs.iter().any(|r| r == "feat/side")),
            "expected local feature branch feat/side to appear alongside main"
        );
        assert!(
            snap.nodes.iter().any(|n| n.lane > 0),
            "expected feature branch and main to occupy separate lanes"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
