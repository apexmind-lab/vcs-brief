use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::cli::GitArgs;
use crate::error::AppError;

pub const MAX_GIT_FILES: usize = 30;
pub const MAX_BRANCH_DIFF_ENTRIES: usize = 20;

#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

pub trait GitRunner {
    fn run(&self, repo: Option<&Path>, args: &[&str]) -> Result<CmdOutput, AppError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SubprocessGitRunner;

impl GitRunner for SubprocessGitRunner {
    fn run(&self, repo: Option<&Path>, args: &[&str]) -> Result<CmdOutput, AppError> {
        let mut cmd = Command::new("git");
        cmd.arg("-c").arg("core.quotepath=off");
        cmd.args(args);
        cmd.env("LC_ALL", "C");
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
        if let Some(dir) = repo {
            cmd.current_dir(dir);
        }
        let out = cmd.output().map_err(|err| {
            AppError::Runtime(format!("failed to execute git {}: {err}", args.join(" ")))
        })?;
        Ok(CmdOutput {
            status: out.status.code().unwrap_or(1),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GitCounts {
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicted: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GitFileEntry {
    pub path: String,
    pub xy: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct DiffStatSummary {
    pub files: usize,
    pub insertions: usize,
    pub deletions: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GitDiffStat {
    pub staged: DiffStatSummary,
    pub unstaged: DiffStatSummary,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BranchDiff {
    pub base: String,
    pub files: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub entries: Vec<String>,
    pub truncated: bool,
    pub omitted: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CommitSummary {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub committed_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GitOmitted {
    pub files: usize,
    pub commits: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GitBrief {
    pub worktree_root: String,
    pub is_linked_worktree: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub head: Option<String>,
    pub upstream: Option<String>,
    #[serde(skip)]
    pub upstream_gone: bool,
    pub ahead: usize,
    pub behind: usize,
    pub state: String,
    pub counts: GitCounts,
    pub conflicted: Vec<String>,
    pub files: Vec<GitFileEntry>,
    pub diff_stat: GitDiffStat,
    pub branch_diff: Option<BranchDiff>,
    pub commits: Vec<CommitSummary>,
    pub truncated: bool,
    pub omitted: GitOmitted,
}

pub fn collect_git_brief(args: &GitArgs, runner: &dyn GitRunner) -> Result<GitBrief, AppError> {
    args.validate()?;
    let repo_path = args.repo.as_deref().map(Path::new);

    let rev = runner.run(
        repo_path,
        &[
            "rev-parse",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
    )?;
    if rev.status != 0 {
        let msg = if rev.stderr.is_empty() {
            "not a git repository".to_string()
        } else {
            rev.stderr
        };
        return Err(AppError::Runtime(msg));
    }
    let rev_text = String::from_utf8_lossy(&rev.stdout);
    let mut rev_lines = rev_text.lines();
    let toplevel_raw = rev_lines
        .next()
        .ok_or_else(|| AppError::Runtime("missing git toplevel".to_string()))?;
    let git_dir_raw = rev_lines
        .next()
        .ok_or_else(|| AppError::Runtime("missing git-dir".to_string()))?;
    let common_dir_raw = rev_lines
        .next()
        .ok_or_else(|| AppError::Runtime("missing git-common-dir".to_string()))?;

    let base_cwd = match repo_path {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()
            .map_err(|err| AppError::Runtime(format!("cannot read current directory: {err}")))?,
    };
    let toplevel = normalize_path(&resolve_against(&base_cwd, toplevel_raw));
    let git_dir = resolve_against(&base_cwd, git_dir_raw);
    let common_dir = resolve_against(&base_cwd, common_dir_raw);
    let is_linked_worktree = canonical_or_raw(&git_dir) != canonical_or_raw(&common_dir);

    let state = detect_operation_state(&git_dir);

    let status_out = runner.run(repo_path, &["status", "--porcelain=v2", "--branch", "-z"])?;
    if status_out.status != 0 {
        return Err(AppError::Runtime(format!(
            "git status failed: {}",
            status_out.stderr
        )));
    }
    let parsed_status = parse_porcelain_v2(&status_out.stdout)?;

    let staged_stat = collect_numstat(runner, repo_path, &["diff", "--cached", "--numstat", "-z"])?;
    let unstaged_stat = collect_numstat(runner, repo_path, &["diff", "--numstat", "-z"])?;

    let (commits, omitted_commits) = if parsed_status.head.is_some() && args.commits > 0 {
        let n_arg = args.commits.to_string();
        let log_out = runner.run(
            repo_path,
            &[
                "log",
                "--no-show-signature",
                "-n",
                &n_arg,
                "--format=%H%x1f%s%x1f%an%x1f%aI%x1e",
            ],
        )?;
        if log_out.status != 0 {
            return Err(AppError::Runtime(format!(
                "git log failed: {}",
                log_out.stderr
            )));
        }
        let parsed_commits = parse_git_log(&log_out.stdout);
        let total_commits = count_head_commits(runner, repo_path)?;
        let omitted = total_commits.saturating_sub(parsed_commits.len());
        (parsed_commits, omitted)
    } else if parsed_status.head.is_some() {
        let total_commits = count_head_commits(runner, repo_path)?;
        (Vec::new(), total_commits)
    } else {
        (Vec::new(), 0)
    };

    let branch_diff = resolve_branch_diff(
        runner,
        repo_path,
        args.base.as_deref(),
        parsed_status.branch.as_deref(),
        parsed_status.detached,
        parsed_status.head.is_some(),
    )?;

    let truncated = parsed_status.omitted_files > 0
        || omitted_commits > 0
        || branch_diff.as_ref().is_some_and(|b| b.truncated);

    Ok(GitBrief {
        worktree_root: toplevel,
        is_linked_worktree,
        branch: parsed_status.branch,
        detached: parsed_status.detached,
        head: parsed_status.head,
        upstream: parsed_status.upstream,
        upstream_gone: parsed_status.upstream_gone,
        ahead: parsed_status.ahead,
        behind: parsed_status.behind,
        state,
        counts: parsed_status.counts,
        conflicted: parsed_status.conflicted,
        files: parsed_status.files,
        diff_stat: GitDiffStat {
            staged: staged_stat,
            unstaged: unstaged_stat,
        },
        branch_diff,
        commits,
        truncated,
        omitted: GitOmitted {
            files: parsed_status.omitted_files,
            commits: omitted_commits,
        },
    })
}

fn collect_numstat(
    runner: &dyn GitRunner,
    repo_path: Option<&Path>,
    args: &[&str],
) -> Result<DiffStatSummary, AppError> {
    let out = runner.run(repo_path, args)?;
    if out.status != 0 {
        return Err(AppError::Runtime(format!(
            "git {} failed: {}",
            args.join(" "),
            out.stderr
        )));
    }
    Ok(parse_numstat_z(&out.stdout, false).0)
}

fn count_head_commits(runner: &dyn GitRunner, repo_path: Option<&Path>) -> Result<usize, AppError> {
    let count_out = runner.run(repo_path, &["rev-list", "--count", "HEAD"])?;
    if count_out.status != 0 {
        return Err(AppError::Runtime(format!(
            "git rev-list --count HEAD failed: {}",
            count_out.stderr
        )));
    }
    let count_str = String::from_utf8_lossy(&count_out.stdout);
    count_str.trim().parse::<usize>().map_err(|err| {
        AppError::Runtime(format!(
            "invalid git rev-list --count HEAD output {:?}: {err}",
            count_str.trim()
        ))
    })
}

fn resolve_against(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn normalize_path(path: &Path) -> String {
    let canon = canonical_or_raw(path);
    let raw = canon.to_string_lossy().to_string();
    let trimmed = raw.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(raw);
    trimmed.replace('\\', "/")
}

fn detect_operation_state(git_dir: &Path) -> String {
    if git_dir.join("MERGE_HEAD").exists() {
        "merge".to_string()
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        "rebase".to_string()
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick".to_string()
    } else if git_dir.join("REVERT_HEAD").exists() {
        "revert".to_string()
    } else if git_dir.join("BISECT_LOG").exists() {
        "bisect".to_string()
    } else {
        "clean".to_string()
    }
}

struct ParsedStatus {
    branch: Option<String>,
    detached: bool,
    head: Option<String>,
    upstream: Option<String>,
    upstream_gone: bool,
    ahead: usize,
    behind: usize,
    counts: GitCounts,
    conflicted: Vec<String>,
    files: Vec<GitFileEntry>,
    omitted_files: usize,
}

fn parse_porcelain_v2(raw: &[u8]) -> Result<ParsedStatus, AppError> {
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let mut branch = None;
    let mut detached = false;
    let mut head = None;
    let mut upstream = None;
    let mut has_ab = false;
    let mut ahead = 0;
    let mut behind = 0;
    let mut counts = GitCounts {
        staged: 0,
        unstaged: 0,
        untracked: 0,
        conflicted: 0,
    };
    let mut conflicted = Vec::new();
    let mut files = Vec::new();
    let mut total_files = 0usize;

    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if tok.is_empty() {
            i += 1;
            continue;
        }
        let line = String::from_utf8_lossy(tok);
        if let Some(rest) = line.strip_prefix("# branch.oid ") {
            if rest != "(initial)" {
                head = Some(rest.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("# branch.head ") {
            if rest == "(detached)" {
                detached = true;
                branch = None;
            } else {
                detached = false;
                branch = Some(rest.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            upstream = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            has_ab = true;
            for part in rest.split_whitespace() {
                if let Some(a) = part.strip_prefix('+') {
                    ahead = a.parse::<usize>().unwrap_or(0);
                } else if let Some(b) = part.strip_prefix('-') {
                    behind = b.parse::<usize>().unwrap_or(0);
                }
            }
        } else if line.starts_with("1 ") {
            let parts: Vec<&str> = line.splitn(9, ' ').collect();
            if parts.len() == 9 {
                let xy = parts[1];
                let path = parts[8];
                record_staged_unstaged(xy, &mut counts);
                total_files += 1;
                if files.len() < MAX_GIT_FILES {
                    files.push(GitFileEntry {
                        path: path.to_string(),
                        xy: xy.to_string(),
                    });
                }
            }
        } else if line.starts_with("2 ") {
            let parts: Vec<&str> = line.splitn(10, ' ').collect();
            if parts.len() == 10 {
                let xy = parts[1];
                let path = parts[9];
                record_staged_unstaged(xy, &mut counts);
                total_files += 1;
                if files.len() < MAX_GIT_FILES {
                    files.push(GitFileEntry {
                        path: path.to_string(),
                        xy: xy.to_string(),
                    });
                }
            }
            // Type 2 entries carry an extra NUL-terminated <origPath> token.
            i += 1;
        } else if line.starts_with("u ") {
            let parts: Vec<&str> = line.splitn(11, ' ').collect();
            if parts.len() == 11 {
                let xy = parts[1];
                let path = parts[10];
                counts.conflicted += 1;
                conflicted.push(path.to_string());
                total_files += 1;
                if files.len() < MAX_GIT_FILES {
                    files.push(GitFileEntry {
                        path: path.to_string(),
                        xy: xy.to_string(),
                    });
                }
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            counts.untracked += 1;
            total_files += 1;
            if files.len() < MAX_GIT_FILES {
                files.push(GitFileEntry {
                    path: path.to_string(),
                    xy: "??".to_string(),
                });
            }
        }
        i += 1;
    }

    let upstream_gone = head.is_some() && upstream.is_some() && !has_ab;

    Ok(ParsedStatus {
        branch,
        detached,
        head,
        upstream,
        upstream_gone,
        ahead,
        behind,
        counts,
        conflicted,
        files,
        omitted_files: total_files.saturating_sub(MAX_GIT_FILES),
    })
}

fn record_staged_unstaged(xy: &str, counts: &mut GitCounts) {
    let bytes = xy.as_bytes();
    if bytes.first().copied().unwrap_or(b'.') != b'.' {
        counts.staged += 1;
    }
    if bytes.get(1).copied().unwrap_or(b'.') != b'.' {
        counts.unstaged += 1;
    }
}

fn parse_numstat_z(raw: &[u8], collect_entries: bool) -> (DiffStatSummary, Vec<String>) {
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let mut summary = DiffStatSummary::default();
    let mut entries = Vec::new();
    let mut i = 0;

    while i < tokens.len() {
        let tok = tokens[i];
        if tok.is_empty() {
            i += 1;
            continue;
        }
        let line = String::from_utf8_lossy(tok);
        let mut parts = line.splitn(3, '\t');
        let ins_s = parts.next().unwrap_or("0");
        let del_s = parts.next().unwrap_or("0");
        let path_part = parts.next().unwrap_or("");
        let ins = ins_s.parse::<usize>().unwrap_or(0);
        let del = del_s.parse::<usize>().unwrap_or(0);

        let display_path = if path_part.is_empty() && i + 2 < tokens.len() {
            let old_p = String::from_utf8_lossy(tokens[i + 1]).to_string();
            let new_p = String::from_utf8_lossy(tokens[i + 2]).to_string();
            i += 2;
            format!("{old_p} -> {new_p}")
        } else {
            path_part.to_string()
        };

        summary.files += 1;
        summary.insertions += ins;
        summary.deletions += del;
        if collect_entries {
            entries.push(format!("{display_path} (+{ins} -{del})"));
        }
        i += 1;
    }

    (summary, entries)
}

fn parse_git_log(raw: &[u8]) -> Vec<CommitSummary> {
    let text = String::from_utf8_lossy(raw);
    let mut commits = Vec::new();
    for rec in text.split('\x1e') {
        let trimmed = rec.trim_matches(|c| c == '\n' || c == '\r');
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.splitn(4, '\x1f');
        let sha = fields.next().unwrap_or("").to_string();
        let subject = fields.next().unwrap_or("").to_string();
        let author = fields.next().unwrap_or("").to_string();
        let committed_at = fields.next().unwrap_or("").to_string();
        if !sha.is_empty() {
            commits.push(CommitSummary {
                sha,
                subject,
                author,
                committed_at,
            });
        }
    }
    commits
}

fn resolve_branch_diff(
    runner: &dyn GitRunner,
    repo_path: Option<&Path>,
    explicit_base: Option<&str>,
    branch: Option<&str>,
    detached: bool,
    has_head: bool,
) -> Result<Option<BranchDiff>, AppError> {
    if !has_head {
        return Ok(None);
    }

    let base_ref = if let Some(b) = explicit_base {
        b.to_string()
    } else {
        if detached {
            return Ok(None);
        }
        let sym = runner.run(
            repo_path,
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ],
        )?;
        if sym.status == 1 {
            return Ok(None);
        }
        if sym.status != 0 {
            let msg = if sym.stderr.is_empty() {
                format!("git symbolic-ref exited {}", sym.status)
            } else {
                sym.stderr
            };
            return Err(AppError::Runtime(format!("git symbolic-ref failed: {msg}")));
        }
        let remote_head = String::from_utf8_lossy(&sym.stdout).trim().to_string();
        if remote_head.is_empty() {
            return Ok(None);
        }
        let default_short = remote_head
            .split_once('/')
            .map(|(_, short)| short)
            .unwrap_or(&remote_head);
        if branch == Some(default_short) {
            return Ok(None);
        }
        let target_spec = format!("{remote_head}^{{commit}}");
        let verify = runner.run(
            repo_path,
            &["rev-parse", "--verify", "--quiet", &target_spec],
        )?;
        if verify.status == 1 {
            return Ok(None);
        }
        if verify.status != 0 {
            let msg = if verify.stderr.is_empty() {
                format!(
                    "git rev-parse --verify {target_spec} exited {}",
                    verify.status
                )
            } else {
                verify.stderr
            };
            return Err(AppError::Runtime(format!(
                "git rev-parse --verify {target_spec} failed: {msg}"
            )));
        }
        let mb = runner.run(repo_path, &["merge-base", &remote_head, "HEAD"])?;
        if mb.status == 1 {
            return Ok(None);
        }
        if mb.status != 0 {
            let msg = if mb.stderr.is_empty() {
                format!("git merge-base {remote_head} HEAD exited {}", mb.status)
            } else {
                mb.stderr
            };
            return Err(AppError::Runtime(format!(
                "git merge-base {remote_head} HEAD failed: {msg}"
            )));
        }
        remote_head
    };

    let range = format!("{base_ref}...HEAD");
    let diff_out = runner.run(repo_path, &["diff", "--numstat", "-z", &range])?;
    if diff_out.status != 0 {
        return Err(AppError::Runtime(format!(
            "git diff {range} failed: {}",
            diff_out.stderr
        )));
    }

    let (summary, all_entries) = parse_numstat_z(&diff_out.stdout, true);
    let total = all_entries.len();
    let omitted = total.saturating_sub(MAX_BRANCH_DIFF_ENTRIES);
    let truncated = omitted > 0;
    let entries = all_entries
        .into_iter()
        .take(MAX_BRANCH_DIFF_ENTRIES)
        .collect();

    Ok(Some(BranchDiff {
        base: base_ref,
        files: summary.files,
        insertions: summary.insertions,
        deletions: summary.deletions,
        entries,
        truncated,
        omitted,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_numstat_z_parses_renames_and_binary_entries() {
        let raw = b"3\t1\tsrc/lib.rs\0\
            1\t2\t\0old/name.rs\0new/name.rs\0\
            -\t-\tassets/logo.png\0";
        let (summary, entries) = parse_numstat_z(raw, true);
        assert_eq!(summary.files, 3);
        assert_eq!(summary.insertions, 4);
        assert_eq!(summary.deletions, 3);
        assert_eq!(
            entries,
            vec![
                "src/lib.rs (+3 -1)",
                "old/name.rs -> new/name.rs (+1 -2)",
                "assets/logo.png (+0 -0)",
            ]
        );
    }

    #[test]
    fn parse_porcelain_v2_skips_orig_path_and_counts_xy_entries() {
        let raw = b"# branch.oid deadbeef\0\
            # branch.head feat/renames\0\
            2 R. N... 100644 100644 100644 aaa bbb R100 new.txt\0old.txt\0\
            1 .M N... 100644 100644 100644 ccc ccc mod.txt\0\
            1 MM N... 100644 100644 100644 ddd ddd both.txt\0\
            ? extra.txt\0";
        let parsed = parse_porcelain_v2(raw).unwrap();
        assert_eq!(parsed.counts.staged, 2);
        assert_eq!(parsed.counts.unstaged, 2);
        assert_eq!(parsed.counts.untracked, 1);
        assert_eq!(parsed.files.len(), 4);
        assert_eq!(
            parsed.files[0],
            GitFileEntry {
                path: "new.txt".to_string(),
                xy: "R.".to_string()
            }
        );
        assert!(!parsed.files.iter().any(|f| f.path == "old.txt"));
    }

    #[test]
    fn detect_operation_state_covers_all_sentinel_files() {
        let dir = tempfile::TempDir::new().unwrap();
        assert_eq!(detect_operation_state(dir.path()), "clean");

        std::fs::write(dir.path().join("BISECT_LOG"), "git bisect start\n").unwrap();
        assert_eq!(detect_operation_state(dir.path()), "bisect");

        std::fs::write(dir.path().join("REVERT_HEAD"), "deadbeef\n").unwrap();
        assert_eq!(detect_operation_state(dir.path()), "revert");

        std::fs::write(dir.path().join("CHERRY_PICK_HEAD"), "deadbeef\n").unwrap();
        assert_eq!(detect_operation_state(dir.path()), "cherry-pick");

        std::fs::create_dir_all(dir.path().join("rebase-merge")).unwrap();
        assert_eq!(detect_operation_state(dir.path()), "rebase");

        std::fs::write(dir.path().join("MERGE_HEAD"), "deadbeef\n").unwrap();
        assert_eq!(detect_operation_state(dir.path()), "merge");
    }
}
