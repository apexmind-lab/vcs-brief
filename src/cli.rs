use clap::{Args, Parser, Subcommand};

use crate::error::AppError;

pub const DEFAULT_MAX_BYTES: usize = 3600;
pub const DEFAULT_COMMITS: usize = 5;
pub const DEFAULT_MAX_COMMENTS: usize = 20;
pub const DEFAULT_TAIL_LINES: usize = 40;

const TOOL_MANUAL: &str = "\
Tool Manual:
  vcs-brief is a strictly read-only CLI for 1-shot git working-tree orientation
  and budgeted GitHub PR/Review/CI inspection.

  Subcommands:
    git      Inspect local git repo/worktree status, diff-stat, branch_diff, and commits
    pr       Inspect GitHub PR metadata, unresolved review threads, and failing CI logs
    doctor   Verify git, gh, and gh auth status without modifying state

  Budgets & Formats:
    Default output is compact structured plain text capped at --max-bytes (3600 bytes)
    using section-priority trimming and literal `[truncated: +<N> more]` markers.
    Passing --json disables mid-document byte slicing and applies semantic item/line caps
    while guaranteeing valid JSON with `truncated` and `omitted` fields.

  Graceful Degradation (pr):
    - External non-Actions failing checks report `log_status: \"external-no-log\"` + details_url.
    - Expired/inaccessible Actions logs report `log_status: \"unavailable\"` + warnings[], exit 0.

  Exit Codes:
    0  Success (including graceful per-check log degradation and WARN in doctor)
    1  Runtime, environment, git, gh, API, or required doctor check failure
    2  Invalid CLI arguments or unparseable PR reference / URL
    3  Target PR not found (missing PR number or current branch has no PR)";

#[derive(Debug, Parser)]
#[command(
    name = "vcs-brief",
    version,
    about = "Deterministic read-only git orientation and GitHub PR/Review/CI brief CLI",
    after_long_help = TOOL_MANUAL
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Inspect local working-tree orientation (branch, state, conflicts, diff-stat, commits)
    #[command(
        after_long_help = "Exit Codes:\n  0  Success\n  1  Not a git repository or git command failure\n  2  Invalid CLI arguments"
    )]
    Git(GitArgs),

    /// Aggregate GitHub PR metadata, unresolved review threads, and failing CI log tails
    #[command(
        after_long_help = "Exit Codes:\n  0  Success (including graceful per-check log degradation)\n  1  gh authentication, network, or API failure\n  2  Invalid CLI arguments or unparseable PR ref/URL\n  3  Target PR not found"
    )]
    Pr(PrArgs),

    /// Check git, gh, and gh auth status
    #[command(
        after_long_help = "Exit Codes:\n  0  All required checks pass (unauthenticated gh auth status is WARN)\n  1  Required dependency missing (git or gh)"
    )]
    Doctor(DoctorArgs),
}

#[derive(Debug, Clone, Args)]
pub struct GitArgs {
    /// Run git inspection in the specified repository or worktree directory
    #[arg(short = 'C', long = "repo")]
    pub repo: Option<String>,

    /// Maximum number of recent commits to include
    #[arg(long, default_value_t = DEFAULT_COMMITS)]
    pub commits: usize,

    /// Base ref for branch diff-stat (defaults to origin/HEAD on non-default branches)
    #[arg(long)]
    pub base: Option<String>,

    /// Maximum plain-text output size in bytes
    #[arg(long = "max-bytes", default_value_t = DEFAULT_MAX_BYTES)]
    pub max_bytes: usize,

    /// Emit deterministic JSON instead of compact plain text
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct PrArgs {
    /// PR number (e.g. 42) or GitHub/GHE PR/review/discussion URL; defaults to current branch PR
    pub reference: Option<String>,

    /// Target repository as OWNER/REPO when using a PR number or current-branch fallback
    #[arg(long = "repo")]
    pub repo: Option<String>,

    /// Include resolved review threads and general PR issue comments
    #[arg(long = "all-comments")]
    pub all_comments: bool,

    /// Maximum review threads to include
    #[arg(long = "max-comments", default_value_t = DEFAULT_MAX_COMMENTS)]
    pub max_comments: usize,

    /// Maximum trailing lines per failing GitHub Actions job log
    #[arg(long = "tail-lines", default_value_t = DEFAULT_TAIL_LINES)]
    pub tail_lines: usize,

    /// Maximum plain-text output size in bytes
    #[arg(long = "max-bytes", default_value_t = DEFAULT_MAX_BYTES)]
    pub max_bytes: usize,

    /// Emit deterministic JSON instead of compact plain text
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Args)]
pub struct DoctorArgs {
    /// Emit structured JSON check results
    #[arg(long)]
    pub json: bool,
}

impl GitArgs {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.max_bytes == 0 {
            return Err(AppError::Usage(
                "--max-bytes must be greater than 0".to_string(),
            ));
        }
        Ok(())
    }
}

impl PrArgs {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.max_bytes == 0 {
            return Err(AppError::Usage(
                "--max-bytes must be greater than 0".to_string(),
            ));
        }
        if let Some(repo) = &self.repo {
            let mut parts = repo.split('/');
            let owner = parts.next().unwrap_or("");
            let name = parts.next().unwrap_or("");
            if owner.is_empty() || name.is_empty() || parts.next().is_some() {
                return Err(AppError::Usage(format!(
                    "--repo must be OWNER/REPO, got: {repo}"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr_args_with_repo(repo: Option<&str>, max_bytes: usize) -> PrArgs {
        PrArgs {
            reference: Some("42".to_string()),
            repo: repo.map(str::to_string),
            all_comments: false,
            max_comments: DEFAULT_MAX_COMMENTS,
            tail_lines: DEFAULT_TAIL_LINES,
            max_bytes,
            json: false,
        }
    }

    #[test]
    fn pr_args_validate_rejects_zero_bytes_and_malformed_repo_slashes() {
        assert!(matches!(
            pr_args_with_repo(None, 0).validate(),
            Err(AppError::Usage(_))
        ));
        for bad in ["", "invalid", "/repo", "owner/", "a/b/c"] {
            assert!(
                matches!(
                    pr_args_with_repo(Some(bad), DEFAULT_MAX_BYTES).validate(),
                    Err(AppError::Usage(_))
                ),
                "expected Usage error for --repo {bad:?}"
            );
        }
        assert!(pr_args_with_repo(Some("acme/widget"), DEFAULT_MAX_BYTES)
            .validate()
            .is_ok());
    }
}
