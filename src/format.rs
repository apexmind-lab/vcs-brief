use crate::ansi::sanitize_terminal_text;
use crate::doctor::{CheckStatus, DoctorReport};
use crate::gh::{LogStatus, PrBrief};
use crate::git::GitBrief;

pub fn format_doctor_text(report: &DoctorReport) -> String {
    let mut out = format!("version={}\n", report.version);
    for c in &report.checks {
        let tag = match c.status {
            CheckStatus::Pass => "PASS",
            CheckStatus::Fail => "FAIL",
            CheckStatus::Warn => "WARN",
        };
        out.push_str(&format!("{tag}: {} ({})\n", c.name, c.detail));
    }
    out
}

pub fn format_git_text(brief: &GitBrief, max_bytes: usize) -> String {
    let mut buf = ByteBudget::new(max_bytes);

    let conflicted_count = brief.conflicted.len();
    let has_files = !brief.files.is_empty() || brief.omitted.files > 0;
    let files_count = if has_files {
        (brief.files.len() + brief.omitted.files).max(1)
    } else {
        0
    };
    let bd_count = brief
        .branch_diff
        .as_ref()
        .map_or(0, |bd| (bd.entries.len() + bd.omitted).max(1));
    let has_commits = !brief.commits.is_empty() || brief.omitted.commits > 0;
    let commits_count = if has_commits {
        (brief.commits.len() + brief.omitted.commits).max(1)
    } else {
        0
    };

    // 1. Header & state (highest priority)
    let branch_disp = if brief.detached {
        "DETACHED".to_string()
    } else {
        sanitize_terminal_text(brief.branch.as_deref().unwrap_or("(unknown)"))
    };
    let head_short = brief
        .head
        .as_deref()
        .map(|s| &s[..s.len().min(12)])
        .unwrap_or("unborn");
    let wt_tag = if brief.is_linked_worktree {
        " [linked-worktree]"
    } else {
        ""
    };

    let mut header_lines = vec![
        format!(
            "root: {}{wt_tag}",
            sanitize_terminal_text(&brief.worktree_root)
        ),
        format!("branch: {branch_disp} ({head_short}) state={}", brief.state),
    ];
    if let Some(up) = &brief.upstream {
        let up_clean = sanitize_terminal_text(up);
        if brief.upstream_gone {
            header_lines.push(format!("upstream: {up_clean} (gone)"));
        } else if brief.head.is_none() && brief.ahead == 0 && brief.behind == 0 {
            header_lines.push(format!("upstream: {up_clean}"));
        } else {
            header_lines.push(format!(
                "upstream: {up_clean} (+{} -{})",
                brief.ahead, brief.behind
            ));
        }
    }
    header_lines.push(format!(
        "counts: staged={} unstaged={} untracked={} conflicted={}",
        brief.counts.staged, brief.counts.unstaged, brief.counts.untracked, brief.counts.conflicted
    ));

    let all_sections_count = conflicted_count + files_count + bd_count + commits_count;
    for (idx, line) in header_lines.iter().enumerate() {
        let rem_headers = header_lines.len() - idx - 1;
        let reserve = later_footer_reserve(rem_headers + all_sections_count);
        if !buf.try_push_line(line, reserve) {
            buf.add_unmarked_omitted(header_lines.len() - idx + all_sections_count);
            return buf.finish();
        }
    }

    // 2. Conflicts
    if !brief.conflicted.is_empty() {
        let items: Vec<String> = brief
            .conflicted
            .iter()
            .map(|p| format!("  {}", sanitize_terminal_text(p)))
            .collect();
        let later = files_count + bd_count + commits_count;
        if !buf.push_section(&["conflicted:"], &items, 0, later_footer_reserve(later)) {
            buf.add_unmarked_omitted(later);
            return buf.finish();
        }
    }

    // 3. Dirty files & diff-stat
    if has_files {
        let diff_stat_hdr = format!(
            "diff-stat: staged(+{} -{}, {} files) unstaged(+{} -{}, {} files)",
            brief.diff_stat.staged.insertions,
            brief.diff_stat.staged.deletions,
            brief.diff_stat.staged.files,
            brief.diff_stat.unstaged.insertions,
            brief.diff_stat.unstaged.deletions,
            brief.diff_stat.unstaged.files
        );
        let items: Vec<String> = brief
            .files
            .iter()
            .map(|f| format!("  {} {}", f.xy, sanitize_terminal_text(&f.path)))
            .collect();
        let later = bd_count + commits_count;
        if !buf.push_section(
            &[&diff_stat_hdr, "files:"],
            &items,
            brief.omitted.files,
            later_footer_reserve(later),
        ) {
            buf.add_unmarked_omitted(later);
            return buf.finish();
        }
    }

    // 4. Automatic branch_diff
    if let Some(bd) = &brief.branch_diff {
        let bd_hdr = format!(
            "branch-diff vs {}: {} files (+{} -{})",
            sanitize_terminal_text(&bd.base),
            bd.files,
            bd.insertions,
            bd.deletions
        );
        let items: Vec<String> = bd
            .entries
            .iter()
            .map(|e| format!("  {}", sanitize_terminal_text(e)))
            .collect();
        if !buf.push_section(
            &[&bd_hdr],
            &items,
            bd.omitted,
            later_footer_reserve(commits_count),
        ) {
            buf.add_unmarked_omitted(commits_count);
            return buf.finish();
        }
    }

    // 5. Recent commits (lowest priority)
    if has_commits {
        let items: Vec<String> = brief
            .commits
            .iter()
            .map(|c| {
                let short = &c.sha[..c.sha.len().min(7)];
                format!(
                    "  {short} {} ({})",
                    sanitize_terminal_text(&c.subject),
                    sanitize_terminal_text(&c.author)
                )
            })
            .collect();
        buf.push_section(&["commits:"], &items, brief.omitted.commits, 0);
    }

    buf.finish()
}

pub fn format_pr_text(brief: &PrBrief, max_bytes: usize) -> String {
    let mut buf = ByteBudget::new(max_bytes);

    let reviews_count = brief.reviews.len();
    let has_threads_hdr = !brief.threads.is_empty()
        || brief.omitted.resolved_threads > 0
        || brief.omitted.threads > 0;
    let has_omitted_only = !has_threads_hdr && brief.omitted.issue_comments > 0;
    let threads_count = if has_threads_hdr {
        (brief.threads.len() + brief.omitted.threads).max(1)
    } else if has_omitted_only {
        1
    } else {
        0
    };
    let issue_comments_count = if !brief.issue_comments.is_empty() {
        brief.issue_comments.len() + brief.omitted.issue_comments
    } else {
        0
    };
    let failed_checks_count = brief.failed_checks.len();

    // 1. PR metadata & checks summary
    let draft_tag = if brief.is_draft { " [DRAFT]" } else { "" };
    let decision = brief.review_decision.as_deref().unwrap_or("NONE");
    let mut header_lines = vec![
        format!(
            "pr: {}#{} [{}]{draft_tag} {}",
            brief.repo, brief.number, brief.state, brief.title
        ),
        format!("url: {}", brief.url),
        format!(
            "refs: {} -> {} mergeable={} review_decision={decision}",
            brief.head, brief.base, brief.mergeable
        ),
    ];
    if let Some(anchor) = &brief.focus_anchor {
        header_lines.push(format!("focus: #{anchor}"));
    }
    header_lines.push(format!(
        "checks: passed={} failed={} pending={}",
        brief.checks_summary.passed, brief.checks_summary.failed, brief.checks_summary.pending
    ));
    for w in &brief.warnings {
        header_lines.push(format!("warning: {w}"));
    }

    let all_sections_count =
        reviews_count + threads_count + issue_comments_count + failed_checks_count;
    for (idx, line) in header_lines.iter().enumerate() {
        let rem_headers = header_lines.len() - idx - 1;
        let reserve = later_footer_reserve(rem_headers + all_sections_count);
        if !buf.try_push_line(line, reserve) {
            buf.add_unmarked_omitted(header_lines.len() - idx + all_sections_count);
            return buf.finish();
        }
    }

    // 2. Focused / unresolved reviews & threads
    if !brief.reviews.is_empty() {
        let items: Vec<String> = brief
            .reviews
            .iter()
            .map(|r| {
                format!(
                    "  @{} [{}]: {}",
                    r.author,
                    r.state,
                    collapse_inline(&r.body, 220)
                )
            })
            .collect();
        let later = threads_count + issue_comments_count + failed_checks_count;
        if !buf.push_section(&["reviews:"], &items, 0, later_footer_reserve(later)) {
            buf.add_unmarked_omitted(later);
            return buf.finish();
        }
    }

    let after_threads = issue_comments_count + failed_checks_count;
    if has_threads_hdr {
        let hdr = format!(
            "threads (showing {}, omitted_resolved={}, omitted_issue_comments={}):",
            brief.threads.len(),
            brief.omitted.resolved_threads,
            brief.omitted.issue_comments
        );
        let items: Vec<String> = brief
            .threads
            .iter()
            .map(|t| {
                let loc = match t.line {
                    Some(l) => format!("{}:{l}", t.path),
                    None => t.path.clone(),
                };
                let first = t
                    .comments
                    .first()
                    .map(|c| format!("@{}: {}", c.author, collapse_inline(&c.body, 220)))
                    .unwrap_or_default();
                let extra = if t.comments.len() > 1 {
                    format!(" (+{} replies)", t.comments.len() - 1)
                } else {
                    String::new()
                };
                format!("  {loc} — {first}{extra}")
            })
            .collect();
        if !buf.push_section(
            &[&hdr],
            &items,
            brief.omitted.threads,
            later_footer_reserve(after_threads),
        ) {
            buf.add_unmarked_omitted(after_threads);
            return buf.finish();
        }
    } else if has_omitted_only {
        let line = format!(
            "omitted: resolved_threads={} issue_comments={}",
            brief.omitted.resolved_threads, brief.omitted.issue_comments
        );
        if !buf.try_push_line(&line, later_footer_reserve(after_threads)) {
            buf.add_unmarked_omitted(1 + after_threads);
            return buf.finish();
        }
    }

    if !brief.issue_comments.is_empty() {
        let items: Vec<String> = brief
            .issue_comments
            .iter()
            .map(|c| format!("  @{}: {}", c.author, collapse_inline(&c.body, 220)))
            .collect();
        if !buf.push_section(
            &["issue-comments:"],
            &items,
            brief.omitted.issue_comments,
            later_footer_reserve(failed_checks_count),
        ) {
            buf.add_unmarked_omitted(failed_checks_count);
            return buf.finish();
        }
    }

    // 3. Failing CI checks & ANSI-stripped tails fairly split across remaining budget
    if !brief.failed_checks.is_empty() {
        enum TailPlan {
            None,
            Inline {
                marker: Option<String>,
                tail: String,
            },
            OmitWithFooter,
        }

        let n = brief.failed_checks.len();
        let header = "failed-checks:";
        let remaining_after_hdr = buf.remaining().saturating_sub(header.len() + 1);
        let per_job_budget = (remaining_after_hdr / n).max(120);

        for (idx, chk) in brief.failed_checks.iter().enumerate() {
            let later_checks = n - idx - 1;
            let header_bytes = if idx == 0 { header.len() + 1 } else { 0 };
            let summary = format_failed_check_line(chk);
            let base_reserve = later_footer_reserve(buf.unmarked_omitted + later_checks);
            let needed_for_summary = header_bytes + summary.len() + 1;
            if buf.remaining() < needed_for_summary + base_reserve {
                buf.add_unmarked_omitted(n - idx);
                break;
            }

            let after_summary_rem = buf.remaining() - needed_for_summary;
            let avail = after_summary_rem - base_reserve;
            let tail_plan = if let Some(tail) = &chk.log_tail {
                let slice_budget = per_job_budget.min(avail);
                let (rendered_tail, dropped_lines, tail_truncated) =
                    fit_tail_lines(tail, slice_budget, chk.log_truncated);
                if tail_truncated {
                    let count = dropped_lines.max(1);
                    let marker = format!("    [truncated: +{count} more]");
                    let marker_bytes = marker.len() + 1;
                    if marker_bytes + rendered_tail.len() <= avail {
                        TailPlan::Inline {
                            marker: Some(marker),
                            tail: rendered_tail,
                        }
                    } else {
                        let tail_omit_reserve =
                            later_footer_reserve(buf.unmarked_omitted + 1 + later_checks);
                        if after_summary_rem < tail_omit_reserve {
                            buf.add_unmarked_omitted(n - idx);
                            break;
                        }
                        TailPlan::OmitWithFooter
                    }
                } else {
                    TailPlan::Inline {
                        marker: None,
                        tail: rendered_tail,
                    }
                }
            } else {
                TailPlan::None
            };

            if idx == 0 {
                let _ = buf.push_line(header);
            }
            let _ = buf.push_line(&summary);
            match tail_plan {
                TailPlan::None => {}
                TailPlan::Inline { marker, tail } => {
                    if let Some(m) = marker {
                        let _ = buf.push_line(&m);
                    }
                    if !tail.is_empty() {
                        let _ = buf.push_raw(&tail);
                    }
                }
                TailPlan::OmitWithFooter => {
                    buf.add_unmarked_omitted(1);
                }
            }
        }
    }

    buf.finish()
}

fn format_failed_check_line(chk: &crate::gh::FailedCheck) -> String {
    let status_str = match chk.log_status {
        LogStatus::Ok => "ok",
        LogStatus::ExternalNoLog => "external-no-log",
        LogStatus::Unavailable => "unavailable",
    };
    let url_part = chk
        .details_url
        .as_deref()
        .map(|u| format!(" {u}"))
        .unwrap_or_default();
    format!("  - {} [{}] ({status_str}){url_part}", chk.name, chk.state)
}

fn later_footer_reserve(omitted_count: usize) -> usize {
    if omitted_count == 0 {
        0
    } else {
        format!("[truncated: +{omitted_count} more]\n").len()
    }
}

fn collapse_inline(s: &str, max_chars: usize) -> String {
    let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max_chars {
        one_line
    } else {
        let head: String = one_line.chars().take(max_chars).collect();
        format!("{head}...")
    }
}

fn fit_tail_lines(tail: &str, budget: usize, already_truncated: bool) -> (String, usize, bool) {
    let lines: Vec<&str> = tail.lines().collect();
    if lines.is_empty() {
        return (String::new(), 0, already_truncated);
    }

    let total_bytes: usize = lines.iter().map(|l| 4 + l.len() + 1).sum();
    if !already_truncated && total_bytes <= budget {
        let all: String = lines.iter().map(|l| format!("    {l}\n")).collect();
        return (all, 0, false);
    }

    let max_marker_bytes = format!("    [truncated: +{} more]\n", lines.len().max(1)).len();
    if budget < max_marker_bytes {
        return (String::new(), lines.len(), true);
    }

    let usable = budget - max_marker_bytes;
    let mut kept_rev = Vec::new();
    let mut used = 0usize;
    let mut clipped_line = false;
    for line in lines.iter().rev() {
        let formatted_len = 4 + line.len() + 1;
        if used + formatted_len <= usable {
            used += formatted_len;
            kept_rev.push(format!("    {line}\n"));
        } else {
            if kept_rev.is_empty() && usable > 5 {
                let tail_part = clip_utf8_tail(line, usable - 5);
                if !tail_part.is_empty() {
                    kept_rev.push(format!("    {tail_part}\n"));
                    clipped_line = true;
                }
            }
            break;
        }
    }
    kept_rev.reverse();
    let dropped = lines.len().saturating_sub(kept_rev.len());
    let truncated = dropped > 0 || clipped_line || already_truncated;
    (kept_rev.concat(), dropped, truncated)
}

fn clip_utf8_tail(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut start = s.len() - max_bytes;
    while !s.is_char_boundary(start) && start < s.len() {
        start += 1;
    }
    s[start..].to_string()
}

fn clip_utf8_head(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    &s[..end]
}

struct ByteBudget {
    max_bytes: usize,
    out: String,
    overflowed: bool,
    unmarked_omitted: usize,
}

impl ByteBudget {
    fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            out: String::with_capacity(max_bytes.min(4096)),
            overflowed: false,
            unmarked_omitted: 0,
        }
    }

    fn remaining(&self) -> usize {
        self.max_bytes.saturating_sub(self.out.len())
    }

    fn add_unmarked_omitted(&mut self, count: usize) {
        if count > 0 {
            self.overflowed = true;
            self.unmarked_omitted += count;
        }
    }

    fn try_push_line(&mut self, s: &str, reserve_bytes: usize) -> bool {
        let needed = s.len() + 1;
        if self.out.len() + needed + reserve_bytes <= self.max_bytes {
            self.out.push_str(s);
            self.out.push('\n');
            true
        } else {
            self.overflowed = true;
            false
        }
    }

    fn push_line(&mut self, s: &str) -> bool {
        self.try_push_line(s, 0)
    }

    fn push_raw(&mut self, s: &str) -> bool {
        if self.out.len() + s.len() <= self.max_bytes {
            self.out.push_str(s);
            true
        } else {
            let rem = self.remaining();
            if rem > 0 {
                self.out.push_str(clip_utf8_head(s, rem));
            }
            self.overflowed = true;
            false
        }
    }

    fn push_section(
        &mut self,
        headers: &[&str],
        items: &[String],
        base_omitted: usize,
        later_reserve: usize,
    ) -> bool {
        let headers_bytes: usize = headers.iter().map(|h| h.len() + 1).sum();
        let items_bytes: usize = items.iter().map(|i| i.len() + 1).sum();
        let base_marker = if base_omitted > 0 {
            Some(format!("  [truncated: +{base_omitted} more]"))
        } else {
            None
        };
        let base_marker_bytes = base_marker.as_ref().map_or(0, |m| m.len() + 1);

        if self.out.len() + headers_bytes + items_bytes + base_marker_bytes + later_reserve
            <= self.max_bytes
        {
            for h in headers {
                self.out.push_str(h);
                self.out.push('\n');
            }
            for item in items {
                self.out.push_str(item);
                self.out.push('\n');
            }
            if let Some(m) = base_marker {
                self.out.push_str(&m);
                self.out.push('\n');
            }
            return true;
        }

        let total_items = items.len() + base_omitted;
        let worst_marker = format!("  [truncated: +{total_items} more]");
        if self.out.len() + headers_bytes + worst_marker.len() + 1 + later_reserve > self.max_bytes
        {
            self.overflowed = true;
            self.unmarked_omitted += total_items.max(1);
            return false;
        }

        for h in headers {
            self.out.push_str(h);
            self.out.push('\n');
        }
        let mut kept = 0usize;
        for (idx, item) in items.iter().enumerate() {
            let omitted_after = (items.len() - (idx + 1)) + base_omitted;
            let next_marker_bytes = if omitted_after > 0 {
                format!("  [truncated: +{omitted_after} more]\n").len()
            } else {
                0
            };
            if self.out.len() + item.len() + 1 + next_marker_bytes + later_reserve <= self.max_bytes
            {
                self.out.push_str(item);
                self.out.push('\n');
                kept += 1;
            } else {
                break;
            }
        }
        let total_omitted = (items.len() - kept) + base_omitted;
        if total_omitted > 0 {
            self.out
                .push_str(&format!("  [truncated: +{total_omitted} more]\n"));
        }
        self.overflowed = true;
        false
    }

    fn force_footer(&mut self, footer: &str) {
        let needed = footer.len() + 1;
        if needed >= self.max_bytes {
            self.out.clear();
            self.out.push_str(clip_utf8_head(footer, self.max_bytes));
            return;
        }
        while self.out.len() + needed > self.max_bytes {
            if let Some(pos) = self.out.trim_end_matches('\n').rfind('\n') {
                self.out.truncate(pos + 1);
            } else {
                self.out.clear();
                break;
            }
        }
        self.out.push_str(footer);
        self.out.push('\n');
    }

    fn finish(mut self) -> String {
        if self.unmarked_omitted > 0 {
            let footer = format!("[truncated: +{} more]", self.unmarked_omitted);
            if self.out.len() + footer.len() < self.max_bytes {
                self.out.push_str(&footer);
                self.out.push('\n');
            } else {
                self.force_footer(&footer);
            }
        } else if self.overflowed && !self.out.contains("[truncated: +") {
            self.force_footer("[truncated: +1 more]");
        }
        if self.out.len() > self.max_bytes {
            return clip_utf8_head(&self.out, self.max_bytes).to_string();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gh::{
        FailedCheck, PrChecksSummary, PrIssueComment, PrOmitted, PrReview, PrReviewThread,
        PrThreadComment,
    };
    use crate::git::{
        BranchDiff, CommitSummary, DiffStatSummary, GitCounts, GitDiffStat, GitFileEntry,
        GitOmitted,
    };

    fn sample_git_brief() -> GitBrief {
        GitBrief {
            worktree_root: "/repo".to_string(),
            is_linked_worktree: false,
            branch: Some("feat/test".to_string()),
            detached: false,
            head: Some("abcdef1234567890".to_string()),
            upstream: None,
            upstream_gone: false,
            ahead: 0,
            behind: 0,
            state: "clean".to_string(),
            counts: GitCounts {
                staged: 0,
                unstaged: 0,
                untracked: 0,
                conflicted: 0,
            },
            conflicted: Vec::new(),
            files: Vec::new(),
            diff_stat: GitDiffStat {
                staged: DiffStatSummary::default(),
                unstaged: DiffStatSummary::default(),
            },
            branch_diff: None,
            commits: Vec::new(),
            truncated: false,
            omitted: GitOmitted {
                files: 0,
                commits: 0,
            },
        }
    }

    fn sample_pr_brief() -> PrBrief {
        PrBrief {
            host: "github.com".to_string(),
            repo: "acme/widget".to_string(),
            number: 42,
            url: "https://github.com/acme/widget/pull/42".to_string(),
            title: "Test PR".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            mergeable: "MERGEABLE".to_string(),
            base: "master".to_string(),
            head: "feat/test".to_string(),
            review_decision: None,
            focus_anchor: None,
            reviews: Vec::new(),
            threads: Vec::new(),
            issue_comments: Vec::new(),
            omitted: PrOmitted {
                resolved_threads: 0,
                issue_comments: 0,
                threads: 0,
            },
            checks_summary: PrChecksSummary::default(),
            failed_checks: Vec::new(),
            warnings: Vec::new(),
            truncated: false,
        }
    }

    #[test]
    fn format_git_text_reports_conflicted_truncation_and_zero_commits_marker() {
        let mut brief = sample_git_brief();
        brief.conflicted = (0..12).map(|i| format!("conflict_{i:02}.rs")).collect();
        brief.counts.conflicted = 12;
        brief.omitted.commits = 4;
        brief.truncated = true;

        // Tight budget that overflows conflicted list
        let out = format_git_text(&brief, 180);
        assert!(out.len() <= 180, "got {} bytes:\n{out}", out.len());
        assert!(out.contains("conflicted:\n"));
        assert!(out.contains("  [truncated: +"), "got:\n{out}");
        assert!(
            !out.contains("[truncated: +1 more]\n"),
            "should report real omitted counts, got:\n{out}"
        );

        // Generous budget with --commits 0 (commits empty, omitted.commits > 0)
        let mut commits_zero = sample_git_brief();
        commits_zero.omitted.commits = 5;
        commits_zero.truncated = true;
        let out_zero = format_git_text(&commits_zero, 3600);
        assert!(out_zero.contains("commits:\n  [truncated: +5 more]\n"));
    }

    #[test]
    fn format_git_text_marks_dropped_trailing_sections_even_after_earlier_truncation() {
        let mut brief = sample_git_brief();
        brief.files = (0..10)
            .map(|i| GitFileEntry {
                path: format!("src/module_{i:02}.rs"),
                xy: " M".to_string(),
            })
            .collect();
        brief.omitted.files = 40;
        brief.branch_diff = Some(BranchDiff {
            base: "origin/master".to_string(),
            files: 2,
            insertions: 10,
            deletions: 3,
            entries: vec!["a.rs (+5 -1)".to_string(), "b.rs (+5 -2)".to_string()],
            truncated: false,
            omitted: 0,
        });
        brief.commits = vec![CommitSummary {
            sha: "1234567890".to_string(),
            subject: "last commit".to_string(),
            author: "dev".to_string(),
            committed_at: "2026-01-01T00:00:00Z".to_string(),
        }];

        // Budget allows files section (with +40/+45 marker) + leaves room for trailing marker,
        // without silently dropping branch-diff & commits.
        let full = format_git_text(&brief, 3600);
        let before_bd = full.find("branch-diff").unwrap();
        let tight = before_bd + 12;
        let out = format_git_text(&brief, tight);
        assert!(out.len() <= tight);
        assert!(out.contains("files:\n"));
        assert!(
            out.contains("  [truncated: +"),
            "missing files marker:\n{out}"
        );
        assert!(
            !out.contains("branch-diff"),
            "partial branch-diff should not sneak in:\n{out}"
        );
        assert!(
            out.ends_with("[truncated: +3 more]\n"),
            "trailing omitted sections must have explicit footer, got:\n{out}"
        );
    }

    #[test]
    fn format_pr_text_failed_checks_overflow_preserves_prior_markers_and_headers() {
        let mut brief = sample_pr_brief();
        brief.threads = vec![
            PrReviewThread {
                id: "RT_1".to_string(),
                path: "src/a.rs".to_string(),
                line: Some(10),
                is_resolved: false,
                is_outdated: false,
                comments: vec![PrThreadComment {
                    author: "alice".to_string(),
                    body: "Thread one body".to_string(),
                }],
            },
            PrReviewThread {
                id: "RT_2".to_string(),
                path: "src/b.rs".to_string(),
                line: Some(20),
                is_resolved: false,
                is_outdated: false,
                comments: vec![PrThreadComment {
                    author: "bob".to_string(),
                    body: "Thread two body".to_string(),
                }],
            },
        ];
        brief.omitted.threads = 5;
        brief.reviews = vec![PrReview {
            id: "1".to_string(),
            author: "alice".to_string(),
            state: "CHANGES_REQUESTED".to_string(),
            body: "Review body".to_string(),
        }];
        brief.issue_comments = vec![PrIssueComment {
            author: "bot".to_string(),
            body: "Deployed".to_string(),
        }];
        brief.failed_checks = (0..4)
            .map(|i| FailedCheck {
                name: format!("ci-job-{i}-very-long-name"),
                state: "FAILURE".to_string(),
                details_url: Some(format!("https://example.com/run/{i}")),
                log_status: LogStatus::ExternalNoLog,
                log_tail: None,
                log_truncated: false,
            })
            .collect();

        // Budget too small for failed-checks header + 1 check + footer avoids orphan header
        let full = format_pr_text(&brief, 3600);
        let fc_pos = full.find("failed-checks:").unwrap();
        let no_orphan_budget = fc_pos + 110;
        let out_no_orphan = format_pr_text(&brief, no_orphan_budget);
        assert!(out_no_orphan.len() <= no_orphan_budget);
        assert!(out_no_orphan.contains("  [truncated: +5 more]\n"));
        assert!(!out_no_orphan.contains("failed-checks:\n"));
        assert!(out_no_orphan.ends_with("[truncated: +4 more]\n"));

        // Budget that fits failed-checks header + 1 check + footer preserves prior marker and header
        let tight = fc_pos + 125;
        let out = format_pr_text(&brief, tight);
        assert!(out.len() <= tight);
        assert!(
            out.contains("threads (showing 2, omitted_resolved=0, omitted_issue_comments=0):"),
            "threads header lost:\n{out}"
        );
        assert!(
            out.contains("  [truncated: +5 more]\n"),
            "threads truncation marker erased:\n{out}"
        );
        assert!(
            out.contains("failed-checks:\n"),
            "failed-checks header erased:\n{out}"
        );
        assert!(
            out.ends_with("[truncated: +3 more]\n"),
            "expected trailing check omission footer, got:\n{out}"
        );
    }

    #[test]
    fn fit_tail_lines_small_budgets_and_single_line_clipping() {
        // budget == 2 must not return "\n" while reporting 0 dropped
        let (rendered, dropped, truncated) = fit_tail_lines("hello world", 2, false);
        assert_eq!(rendered, "");
        assert_eq!(dropped, 1);
        assert!(truncated);

        // budget == 30 (usable == 5) has no room for content when truncation is needed, keeps 0 lines
        let (rendered_30, dropped_30, truncated_30) =
            fit_tail_lines("hello world, this line exceeds thirty bytes", 30, false);
        assert_eq!(rendered_30, "");
        assert_eq!(dropped_30, 1);
        assert!(truncated_30);

        // budget == 45 (< 52) fits full marker + clipped single line ending in '\n'
        let (rendered_45, dropped_45, truncated_45) = fit_tail_lines(
            "prefix_that_is_definitely_longer_than_forty_five_bytes_for_tail",
            45,
            false,
        );
        assert!(truncated_45);
        assert_eq!(dropped_45, 0);
        assert!(rendered_45.starts_with("    "));
        assert!(rendered_45.ends_with('\n'));
        assert!(
            "    [truncated: +1 more]\n".len() + rendered_45.len() <= 45,
            "marker + tail exceeded budget 45"
        );

        // Single oversized line in format_pr_text emits marker and never head-clips tail
        let mut brief = sample_pr_brief();
        brief.failed_checks = vec![FailedCheck {
            name: "build".to_string(),
            state: "FAILURE".to_string(),
            details_url: None,
            log_status: LogStatus::Ok,
            log_tail: Some("x".repeat(200)),
            log_truncated: false,
        }];
        let full_hdr = format_pr_text(&brief, 3600);
        let hdr_end = full_hdr.find("    ").unwrap();
        let tight = hdr_end + 45;
        let out = format_pr_text(&brief, tight);
        assert!(out.len() <= tight);
        assert!(out.contains("    [truncated: +1 more]\n"), "got:\n{out}");
        assert!(out.ends_with('\n'), "clipped tail dropped newline:\n{out}");
    }

    #[test]
    fn collapse_inline_and_utf8_clippers_and_budget_primitives() {
        // collapse_inline whitespace collapse & 220-char ellipsis
        assert_eq!(collapse_inline("a   b\n\tc", 220), "a b c");
        let long = "测".repeat(230);
        let collapsed = collapse_inline(&long, 220);
        assert!(collapsed.ends_with("..."));
        assert_eq!(collapsed.chars().count(), 223);

        // clip_utf8_head and clip_utf8_tail never split multi-byte scalars at any limit
        let utf8 = "a中🎉b文";
        for max in 0..=utf8.len() + 2 {
            let head = clip_utf8_head(utf8, max);
            assert!(head.len() <= max);
            assert!(utf8.starts_with(head));

            let tail = clip_utf8_tail(utf8, max);
            assert!(tail.len() <= max);
            assert!(utf8.ends_with(&tail));
        }

        // ByteBudget push_line, push_raw, force_footer when needed >= max_bytes, finish fallback
        let mut b = ByteBudget::new(10);
        assert!(b.push_line("12345")); // 6 bytes
        assert!(!b.push_raw("abcdef")); // clips to 4 bytes, sets overflowed=true
        let res = b.finish();
        assert!(res.len() <= 10);
        assert!(res.contains("[truncated"));

        let mut tiny = ByteBudget::new(6);
        tiny.force_footer("[truncated: +1 more]");
        let tiny_out = tiny.finish();
        assert_eq!(tiny_out, "[trunc");

        // ByteBudget::finish invokes force_footer when unmarked_omitted > 0 and footer overflows remaining
        let mut unmarked_tight = ByteBudget::new(25);
        assert!(unmarked_tight.push_line("1234567890")); // 11 bytes
        unmarked_tight.add_unmarked_omitted(2); // footer = "[truncated: +2 more]" (20 bytes -> 11+20 >= 25)
        let forced_out = unmarked_tight.finish();
        assert_eq!(forced_out, "[truncated: +2 more]\n");
    }

    #[test]
    fn format_git_text_all_states_and_section_overflows() {
        // DETACHED, unborn, upstream, conflicted, diff-stat, branch-diff, commits, and UTF-8 clipping
        let mut unborn = sample_git_brief();
        unborn.head = None;
        let unborn_out = format_git_text(&unborn, 3600);
        assert!(unborn_out.contains("branch: feat/test (unborn) state=clean"));

        let mut det = sample_git_brief();
        det.detached = true;
        det.branch = None;
        det.is_linked_worktree = true;
        det.upstream = Some("origin/master".to_string());
        det.ahead = 2;
        det.behind = 1;
        det.conflicted = vec!["中文冲突.rs".to_string()];
        det.counts.conflicted = 1;
        det.files = vec![GitFileEntry {
            path: "src/文件.rs".to_string(),
            xy: " M".to_string(),
        }];
        det.diff_stat.unstaged = DiffStatSummary {
            files: 1,
            insertions: 4,
            deletions: 2,
        };
        det.branch_diff = Some(BranchDiff {
            base: "origin/master".to_string(),
            files: 2,
            insertions: 5,
            deletions: 1,
            entries: vec!["src/文件.rs (+5 -1)".to_string()],
            truncated: true,
            omitted: 1,
        });
        det.commits = vec![CommitSummary {
            sha: "abcdef123456".to_string(),
            subject: "测试提交🎉".to_string(),
            author: "dev".to_string(),
            committed_at: "2026-01-01T00:00:00Z".to_string(),
        }];
        det.omitted.commits = 2;

        let full = format_git_text(&det, 3600);
        assert!(full.contains("[linked-worktree]"));
        assert!(full.contains("branch: DETACHED (abcdef123456) state=clean"));
        assert!(full.contains("upstream: origin/master (+2 -1)"));
        assert!(full.contains("conflicted:\n  中文冲突.rs"));
        assert!(full.contains("diff-stat: staged(+0 -0, 0 files) unstaged(+4 -2, 1 files)"));
        assert!(full.contains(
            "branch-diff vs origin/master: 2 files (+5 -1)\n  src/文件.rs (+5 -1)\n  [truncated: +1 more]\n"
        ));
        assert!(full.contains("commits:\n  abcdef1 测试提交🎉 (dev)\n  [truncated: +2 more]"));

        // Sweep tight max_bytes across every UTF-8 boundary and assert truncation footers
        for max in 1..=full.len() {
            let clipped = format_git_text(&det, max);
            assert!(clipped.len() <= max, "exceeded {max}");
            assert!(std::str::from_utf8(clipped.as_bytes()).is_ok());
            if max < full.len() {
                if max >= 23 {
                    assert!(
                        clipped.contains("[truncated: +"),
                        "missing truncation footer at max={max}:\n{clipped}"
                    );
                } else {
                    assert!(
                        clipped.starts_with('[')
                            && (clipped.contains("[truncated: +")
                                || "[truncated: +".starts_with(&clipped)),
                        "expected truncation prefix at max={max}, got {clipped:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn format_pr_text_draft_focus_threads_omitted_and_section_overflows() {
        let mut brief = sample_pr_brief();
        brief.is_draft = true;
        brief.focus_anchor = Some("discussion_r77".to_string());
        brief.reviews = (0..6)
            .map(|i| PrReview {
                id: i.to_string(),
                author: format!("rev{i}"),
                state: "COMMENTED".to_string(),
                body: format!("评审意见 {i} {}", "测".repeat(40)),
            })
            .collect();
        brief.threads = (0..5)
            .map(|i| PrReviewThread {
                id: format!("RT_{i}"),
                path: format!("src/p{i}.rs"),
                line: None,
                is_resolved: false,
                is_outdated: true,
                comments: vec![
                    PrThreadComment {
                        author: "alice".to_string(),
                        body: format!("线为空的评论 {i}"),
                    },
                    PrThreadComment {
                        author: "bob".to_string(),
                        body: "reply".to_string(),
                    },
                ],
            })
            .collect();
        brief.omitted.threads = 2;
        brief.issue_comments = (0..4)
            .map(|i| PrIssueComment {
                author: format!("ic{i}"),
                body: format!("问题评论 {i} {}", "字".repeat(30)),
            })
            .collect();
        brief.omitted.issue_comments = 1;
        brief.failed_checks = vec![
            FailedCheck {
                name: "chk1".to_string(),
                state: "FAILURE".to_string(),
                details_url: None,
                log_status: LogStatus::Ok,
                log_tail: Some("short line".to_string()),
                log_truncated: true, // dropped_lines == 0 && log_truncated == true
            },
            FailedCheck {
                name: "chk2".to_string(),
                state: "FAILURE".to_string(),
                details_url: None,
                log_status: LogStatus::Ok,
                log_tail: Some("second log line".to_string()),
                log_truncated: false,
            },
        ];

        let full = format_pr_text(&brief, 3600);
        assert!(full.contains("[DRAFT]"));
        assert!(full.contains("focus: #discussion_r77"));
        assert!(full.contains("src/p0.rs — @alice: 线为空的评论 0 (+1 replies)"));
        assert!(full.contains("issue-comments:"));
        assert!(full.contains("  [truncated: +1 more]"));
        assert!(full.contains("    [truncated: +1 more]\n    short line\n"));

        // Overflow inside reviews, threads, and issue_comments explicitly
        let rev_pos = full.find("reviews:").unwrap();
        let rev_overflow = format_pr_text(&brief, rev_pos + 180);
        assert!(rev_overflow.len() <= rev_pos + 180);
        assert!(rev_overflow.contains("reviews:\n"));
        assert!(rev_overflow.contains("[truncated: +"));

        let thr_pos = full.find("threads (").unwrap();
        let thr_overflow = format_pr_text(&brief, thr_pos + 180);
        assert!(thr_overflow.len() <= thr_pos + 180);
        assert!(thr_overflow.contains("threads ("));
        assert!(thr_overflow.contains("[truncated: +"));

        let ic_pos = full.find("issue-comments:").unwrap();
        let ic_overflow = format_pr_text(&brief, ic_pos + 140);
        assert!(ic_overflow.len() <= ic_pos + 140);
        assert!(ic_overflow.contains("issue-comments:\n"));
        assert!(ic_overflow.contains("[truncated: +"));

        // omitted: line when threads is empty & omitted.issue_comments > 0
        let mut omitted_only = sample_pr_brief();
        omitted_only.omitted.issue_comments = 3;
        let om_out = format_pr_text(&omitted_only, 3600);
        assert!(om_out.contains("omitted: resolved_threads=0 issue_comments=3"));

        // has_omitted_only overflow fallback (header fits, omitted: line does not)
        let hdr_only = format_pr_text(&sample_pr_brief(), 3600);
        let om_tight_budget = hdr_only.len() + 25;
        let om_tight = format_pr_text(&omitted_only, om_tight_budget);
        assert!(om_tight.len() <= om_tight_budget);
        assert!(!om_tight.contains("omitted: resolved_threads="));
        assert!(
            om_tight.ends_with("[truncated: +1 more]\n"),
            "got:\n{om_tight}"
        );

        // format_pr_text header_lines overflow fallback
        let pr_hdr_overflow = format_pr_text(&brief, 35);
        assert!(pr_hdr_overflow.len() <= 35);
        assert!(
            pr_hdr_overflow.contains("[truncated: +") && pr_hdr_overflow.ends_with(" more]\n"),
            "got:\n{pr_hdr_overflow}"
        );

        // format_pr_text failed_checks check-tail budget exhaustion add_unmarked_omitted(1)
        let mut single_chk = sample_pr_brief();
        single_chk.failed_checks = vec![FailedCheck {
            name: "job1".to_string(),
            state: "FAILURE".to_string(),
            details_url: None,
            log_status: LogStatus::Ok,
            log_tail: Some("failing line that needs truncation".to_string()),
            log_truncated: false,
        }];
        let chk_hdr_len = format_pr_text(&sample_pr_brief(), 3600).len();
        let chk_summary_len = format_failed_check_line(&single_chk.failed_checks[0]).len() + 1;
        let tail_exhaust_budget = chk_hdr_len + "failed-checks:\n".len() + chk_summary_len + 21;
        let tail_exhaust = format_pr_text(&single_chk, tail_exhaust_budget);
        assert!(tail_exhaust.len() <= tail_exhaust_budget);
        assert!(
            tail_exhaust.contains("  - job1 [FAILURE] (ok)\n"),
            "got:\n{tail_exhaust}"
        );
        assert!(
            tail_exhaust.ends_with("[truncated: +1 more]\n"),
            "got:\n{tail_exhaust}"
        );

        // format_git_text header_lines overflow & conflicted header-fit-failure overflows
        let mut git_hdr = sample_git_brief();
        git_hdr.conflicted = vec!["conflict.rs".to_string()];
        git_hdr.counts.conflicted = 1;
        git_hdr.commits = vec![CommitSummary {
            sha: "abcdef123456".to_string(),
            subject: "msg".to_string(),
            author: "dev".to_string(),
            committed_at: "2026-01-01T00:00:00Z".to_string(),
        }];
        let git_hdr_overflow = format_git_text(&git_hdr, 30);
        assert!(git_hdr_overflow.len() <= 30);
        assert!(
            git_hdr_overflow.contains("[truncated: +") && git_hdr_overflow.ends_with(" more]\n"),
            "got:\n{git_hdr_overflow}"
        );

        let git_only_hdr_len = format_git_text(&sample_git_brief(), 3600).len();
        // Enough for header + "[truncated: +1 more]\n" (21 bytes), too small for conflicted + worst marker + later_reserve
        let conf_budget = git_only_hdr_len + 25;
        let conf_overflow = format_git_text(&git_hdr, conf_budget);
        assert!(conf_overflow.len() <= conf_budget);
        assert!(!conf_overflow.contains("conflicted:"));
        assert!(
            conf_overflow.ends_with("[truncated: +2 more]\n"),
            "got:\n{conf_overflow}"
        );
    }

    #[test]
    fn format_pr_text_reserves_footer_when_failed_check_tail_omitted() {
        // n == 1: budget fits header + summary + 6 bytes (< 21-byte footer) -> avoids orphaned failed-checks: header
        let mut one = sample_pr_brief();
        one.failed_checks = vec![FailedCheck {
            name: "job1".to_string(),
            state: "FAILURE".to_string(),
            details_url: None,
            log_status: LogStatus::Ok,
            log_tail: Some("failing line that cannot fit inline".to_string()),
            log_truncated: false,
        }];
        let hdr_len = format_pr_text(&sample_pr_brief(), 3600).len();
        let sum0_len = format_failed_check_line(&one.failed_checks[0]).len() + 1;
        let orphan_tight = format_pr_text(&one, hdr_len + "failed-checks:\n".len() + sum0_len + 6);
        assert!(
            !orphan_tight.contains("failed-checks:"),
            "orphaned failed-checks header:\n{orphan_tight}"
        );
        assert!(orphan_tight.ends_with("[truncated: +1 more]\n"));

        // n == 1: budget fits header + summary + 21-byte footer (still < 24-byte inline marker) -> preserves summary
        let fits_footer = format_pr_text(&one, hdr_len + "failed-checks:\n".len() + sum0_len + 21);
        assert!(fits_footer.contains("failed-checks:\n  - job1 [FAILURE] (ok)\n"));
        assert!(fits_footer.ends_with("[truncated: +1 more]\n"));

        // n == 2: check 0 omits its tail with 25 bytes left; check 1 (18 bytes) must not consume footer reserve
        let mut two = sample_pr_brief();
        two.failed_checks = vec![
            FailedCheck {
                name: "job-alpha".to_string(),
                state: "FAILURE".to_string(),
                details_url: None,
                log_status: LogStatus::Ok,
                log_tail: Some("long log line on job-alpha".to_string()),
                log_truncated: false,
            },
            FailedCheck {
                name: "x".to_string(),
                state: "FAIL".to_string(),
                details_url: None,
                log_status: LogStatus::Ok,
                log_tail: None,
                log_truncated: false,
            },
        ];
        let s0 = format_failed_check_line(&two.failed_checks[0]).len() + 1;
        let s1 = format_failed_check_line(&two.failed_checks[1]).len() + 1;
        assert!(s1 < 24, "unexpected s1={s1}");

        let two_tight_budget = hdr_len + "failed-checks:\n".len() + s0 + 25;
        let two_tight = format_pr_text(&two, two_tight_budget);
        assert!(two_tight.len() <= two_tight_budget);
        assert!(
            two_tight.contains("  - job-alpha [FAILURE] (ok)\n"),
            "job-alpha deleted by force_footer:\n{two_tight}"
        );
        assert!(!two_tight.contains("  - x "), "got:\n{two_tight}");
        assert!(
            two_tight.ends_with("[truncated: +2 more]\n"),
            "expected +2 omitted when x does not fit alongside footer, got:\n{two_tight}"
        );

        // When enough budget exists for both check 1 and footer (avail = 18 < 24), both summaries and footer survive
        let two_both_budget = hdr_len + "failed-checks:\n".len() + s0 + s1 + 21;
        let two_both = format_pr_text(&two, two_both_budget);
        assert!(two_both.len() <= two_both_budget);
        assert!(two_both.contains("  - job-alpha [FAILURE] (ok)\n"));
        assert!(two_both.contains("  - x [FAIL] (ok)\n"), "got:\n{two_both}");
        assert!(two_both.ends_with("[truncated: +1 more]\n"));
    }

    #[test]
    fn format_git_text_sanitizes_terminal_escape_bytes() {
        let mut brief = sample_git_brief();
        brief.branch = Some("feat/\x1b]0;pwn\x07demo".to_string());
        brief.commits.push(CommitSummary {
            sha: "abcdef123456".to_string(),
            subject: "msg\x1b[31m red\x1b[0m\tline\n".to_string(),
            author: "dev\x1b(B".to_string(),
            committed_at: "2026-12-13T00:00:00Z".to_string(),
        });
        let txt = format_git_text(&brief, 3600);
        assert!(!txt.contains('\x1b'), "escape leaked:\n{txt}");
        assert!(!txt.contains('\x07'), "BEL leaked:\n{txt}");
        assert!(txt.contains("branch: feat/demo"));
        assert!(txt.contains("abcdef1 msg red line  (dev)"));
    }
}
