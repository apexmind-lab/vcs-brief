use std::borrow::Cow;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::ansi::clean_log;
use crate::cli::PrArgs;
use crate::error::AppError;
use crate::git::CmdOutput;

pub trait GhRunner: Sync {
    fn run(&self, host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SubprocessGhRunner;

impl GhRunner for SubprocessGhRunner {
    fn run(&self, host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
        let mut cmd = Command::new("gh");
        cmd.args(args);
        if let Some(h) = host {
            cmd.env("GH_HOST", h);
        }
        let out = cmd.output().map_err(|err| {
            AppError::Runtime(format!("failed to execute gh {}: {err}", args.join(" ")))
        })?;
        Ok(CmdOutput {
            status: out.status.code().unwrap_or(1),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrReview {
    pub id: String,
    pub author: String,
    pub state: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrThreadComment {
    pub author: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrReviewThread {
    pub id: String,
    pub path: String,
    pub line: Option<u64>,
    pub is_resolved: bool,
    pub is_outdated: bool,
    pub comments: Vec<PrThreadComment>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrIssueComment {
    pub author: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrOmitted {
    pub resolved_threads: usize,
    pub issue_comments: usize,
    pub threads: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct PrChecksSummary {
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LogStatus {
    Ok,
    ExternalNoLog,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    pub state: String,
    pub details_url: Option<String>,
    pub log_status: LogStatus,
    pub log_tail: Option<String>,
    pub log_truncated: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PrBrief {
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub title: String,
    pub state: String,
    pub is_draft: bool,
    pub mergeable: String,
    pub base: String,
    pub head: String,
    pub review_decision: Option<String>,
    pub focus_anchor: Option<String>,
    pub reviews: Vec<PrReview>,
    pub threads: Vec<PrReviewThread>,
    pub issue_comments: Vec<PrIssueComment>,
    pub omitted: PrOmitted,
    pub checks_summary: PrChecksSummary,
    pub failed_checks: Vec<FailedCheck>,
    pub warnings: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedPrTarget {
    host: String,
    owner: String,
    repo: String,
    number: u64,
    focus_anchor: Option<String>,
}

impl ParsedPrTarget {
    fn owner_repo(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

const MAX_GRAPHQL_PAGES: usize = 20;
const MAX_LOG_FETCH_CONCURRENCY: usize = 8;

const PR_GRAPHQL_QUERY: &str = r#"query($owner: String!, $repo: String!, $number: Int!) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      number
      url
      title
      state
      isDraft
      mergeable
      baseRefName
      headRefName
      reviewDecision
      reviews(first: 100) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          fullDatabaseId
          id
          author { login }
          state
          body
          submittedAt
        }
      }
      reviewThreads(first: 100) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id
          path
          line
          originalLine
          isResolved
          isOutdated
          comments(first: 50) {
            totalCount
            pageInfo { hasNextPage endCursor }
            nodes {
              fullDatabaseId
              id
              author { login }
              body
            }
          }
        }
      }
      comments(first: 100) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          author { login }
          body
        }
      }
      commits(last: 1) {
        nodes {
          commit {
            statusCheckRollup {
              contexts(first: 100) {
                checkRunCount
                statusContextCount
                pageInfo { hasNextPage endCursor }
                nodes {
                  __typename
                  ... on CheckRun {
                    name
                    conclusion
                    status
                    detailsUrl
                  }
                  ... on StatusContext {
                    context
                    state
                    targetUrl
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}"#;

const REVIEWS_PAGE_QUERY: &str = r#"query($owner: String!, $repo: String!, $number: Int!, $cursor: String!) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      reviews(first: 100, after: $cursor) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          fullDatabaseId
          id
          author { login }
          state
          body
          submittedAt
        }
      }
    }
  }
}"#;

const THREADS_PAGE_QUERY: &str = r#"query($owner: String!, $repo: String!, $number: Int!, $cursor: String!) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      reviewThreads(first: 100, after: $cursor) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          id
          path
          line
          originalLine
          isResolved
          isOutdated
          comments(first: 50) {
            totalCount
            pageInfo { hasNextPage endCursor }
            nodes {
              fullDatabaseId
              id
              author { login }
              body
            }
          }
        }
      }
    }
  }
}"#;

const ISSUE_COMMENTS_PAGE_QUERY: &str = r#"query($owner: String!, $repo: String!, $number: Int!, $cursor: String!) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      comments(first: 100, after: $cursor) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          author { login }
          body
        }
      }
    }
  }
}"#;

const CONTEXTS_PAGE_QUERY: &str = r#"query($owner: String!, $repo: String!, $number: Int!, $cursor: String!) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      commits(last: 1) {
        nodes {
          commit {
            statusCheckRollup {
              contexts(first: 100, after: $cursor) {
                checkRunCount
                statusContextCount
                pageInfo { hasNextPage endCursor }
                nodes {
                  __typename
                  ... on CheckRun {
                    name
                    conclusion
                    status
                    detailsUrl
                  }
                  ... on StatusContext {
                    context
                    state
                    targetUrl
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}"#;

const THREAD_COMMENTS_PAGE_QUERY: &str = r#"query($id: ID!, $cursor: String!) {
  node(id: $id) {
    ... on PullRequestReviewThread {
      comments(first: 50, after: $cursor) {
        totalCount
        pageInfo { hasNextPage endCursor }
        nodes {
          fullDatabaseId
          id
          author { login }
          body
        }
      }
    }
  }
}"#;

pub fn collect_pr_brief(args: &PrArgs, runner: &dyn GhRunner) -> Result<PrBrief, AppError> {
    args.validate()?;
    let target = resolve_pr_target(args, runner)?;

    let mut use_legacy_database_id = false;
    let data: GqlData = match run_graphql_query(
        &target.host,
        PR_GRAPHQL_QUERY,
        &[("owner", &target.owner), ("repo", &target.repo)],
        &[("number", target.number)],
        runner,
    ) {
        Ok(d) => d,
        Err(err) if is_missing_full_database_id_error(&err) => {
            use_legacy_database_id = true;
            let legacy_query = with_legacy_database_id(PR_GRAPHQL_QUERY, true);
            run_graphql_query(
                &target.host,
                legacy_query.as_ref(),
                &[("owner", &target.owner), ("repo", &target.repo)],
                &[("number", target.number)],
                runner,
            )?
        }
        Err(err) => return Err(err),
    };

    let repo = data.repository.ok_or_else(|| {
        AppError::Runtime(format!(
            "repository {} not found or inaccessible",
            target.owner_repo()
        ))
    })?;
    let mut pr = repo.pull_request.ok_or_else(|| {
        AppError::NotFound(format!(
            "pull request #{} not found in {}",
            target.number,
            target.owner_repo()
        ))
    })?;

    let mut warnings = Vec::new();
    let mut api_truncated = paginate_pr_connections(
        &target,
        &mut pr,
        runner,
        &mut warnings,
        use_legacy_database_id,
    )?;

    let (reviews, threads, mut issue_comments_omitted_extra) = (
        &pr.reviews,
        &pr.review_threads,
        pr.comments
            .total_count
            .map_or(0, |tc| tc.saturating_sub(pr.comments.nodes.len())),
    );
    let _ = (reviews, threads);
    if pr.comments.page_info.has_next_page && issue_comments_omitted_extra == 0 {
        issue_comments_omitted_extra = 1;
    }
    let mut threads_omitted_extra = pr
        .review_threads
        .total_count
        .map_or(0, |tc| tc.saturating_sub(pr.review_threads.nodes.len()));
    if pr.review_threads.page_info.has_next_page && threads_omitted_extra == 0 {
        threads_omitted_extra = 1;
    }

    let (reviews, threads, issue_comments, mut omitted, reviews_truncated) =
        filter_discussions(&pr, target.focus_anchor.as_deref(), args);
    if threads_omitted_extra > 0 {
        omitted.threads += threads_omitted_extra;
        api_truncated = true;
    }
    if issue_comments_omitted_extra > 0 {
        omitted.issue_comments += issue_comments_omitted_extra;
        api_truncated = true;
    }

    let (checks_summary, pending_checks) = partition_checks(&pr);
    let (failed_checks, mut log_warnings) = fetch_failed_check_logs(
        &target.host,
        &target.owner_repo(),
        pending_checks,
        args.tail_lines,
        runner,
    );
    warnings.append(&mut log_warnings);

    let truncated = reviews_truncated
        || omitted.threads > 0
        || (args.all_comments && omitted.issue_comments > 0)
        || issue_comments_omitted_extra > 0
        || failed_checks.iter().any(|c| c.log_truncated)
        || api_truncated;

    let repo_str = target.owner_repo();
    Ok(PrBrief {
        host: target.host,
        repo: repo_str,
        number: pr.number,
        url: pr.url,
        title: pr.title,
        state: pr.state,
        is_draft: pr.is_draft,
        mergeable: pr.mergeable,
        base: pr.base_ref_name,
        head: pr.head_ref_name,
        review_decision: pr.review_decision,
        focus_anchor: target.focus_anchor,
        reviews,
        threads,
        issue_comments,
        omitted,
        checks_summary,
        failed_checks,
        warnings,
        truncated,
    })
}

fn with_legacy_database_id(query: &str, legacy: bool) -> Cow<'_, str> {
    if legacy {
        Cow::Owned(query.replace("fullDatabaseId", "databaseId"))
    } else {
        Cow::Borrowed(query)
    }
}

fn is_missing_full_database_id_error(err: &AppError) -> bool {
    let AppError::Runtime(msg) = err else {
        return false;
    };
    let lower = msg.to_ascii_lowercase();
    lower.contains("fulldatabaseid")
        && (lower.contains("doesn't exist")
            || lower.contains("does not exist")
            || lower.contains("not defined")
            || lower.contains("unknown field")
            || lower.contains("cannot query field"))
}

fn run_graphql_query<R: serde::de::DeserializeOwned>(
    host: &str,
    query: &str,
    string_vars: &[(&str, &str)],
    int_vars: &[(&str, u64)],
    runner: &dyn GhRunner,
) -> Result<R, AppError> {
    let owned_str_vars: Vec<String> = string_vars
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let owned_int_vars: Vec<String> = int_vars.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let query_arg = format!("query={query}");

    let mut gql_args: Vec<&str> = vec!["api", "graphql"];
    for kv in &owned_str_vars {
        gql_args.push("-f");
        gql_args.push(kv);
    }
    for kv in &owned_int_vars {
        gql_args.push("-F");
        gql_args.push(kv);
    }
    gql_args.push("-f");
    gql_args.push(&query_arg);
    gql_args.push("--hostname");
    gql_args.push(host);

    let gql_out = runner.run(Some(host), &gql_args)?;
    if gql_out.status != 0 {
        return Err(classify_gh_error(&gql_out.stderr, "gh api graphql failed"));
    }

    let resp: GraphQlResponse<R> = serde_json::from_slice(&gql_out.stdout)
        .map_err(|err| AppError::Runtime(format!("invalid gh graphql JSON: {err}")))?;

    if let Some(errors) = resp.errors {
        let msg = errors
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
            .join("; ");
        if !msg.is_empty() {
            return Err(classify_gh_error(&msg, &msg));
        }
    }

    resp.data
        .ok_or_else(|| AppError::Runtime("missing data in gh graphql response".to_string()))
}

fn paginate_connection<T, F>(
    conn: &mut GqlConnection<T>,
    label: &str,
    expected_total: Option<usize>,
    mut fetch_page: F,
    warnings: &mut Vec<String>,
) -> Result<bool, AppError>
where
    F: FnMut(&str) -> Result<GqlConnection<T>, AppError>,
{
    let mut prev_cursor: Option<String> = None;
    let mut pages = 1usize;

    while conn.page_info.has_next_page {
        if pages >= MAX_GRAPHQL_PAGES {
            warnings.push(format!(
                "truncated {label}: fetched {} items (page limit reached)",
                conn.nodes.len()
            ));
            return Ok(true);
        }
        let Some(cursor) = conn.page_info.end_cursor.clone().filter(|c| !c.is_empty()) else {
            warnings.push(format!(
                "truncated {label}: fetched {} items (missing endCursor)",
                conn.nodes.len()
            ));
            return Ok(true);
        };
        if prev_cursor.as_deref() == Some(cursor.as_str()) {
            warnings.push(format!(
                "truncated {label}: fetched {} items (repeated cursor)",
                conn.nodes.len()
            ));
            return Ok(true);
        }
        prev_cursor = Some(cursor.clone());

        let mut next_page = fetch_page(&cursor)?;
        if next_page.nodes.is_empty() && next_page.page_info.has_next_page {
            warnings.push(format!(
                "truncated {label}: fetched {} items (empty continuation page)",
                conn.nodes.len()
            ));
            return Ok(true);
        }
        conn.nodes.append(&mut next_page.nodes);
        conn.page_info = next_page.page_info;
        if next_page.total_count.is_some() {
            conn.total_count = next_page.total_count;
        }
        if next_page.check_run_count.is_some() {
            conn.check_run_count = next_page.check_run_count;
        }
        if next_page.status_context_count.is_some() {
            conn.status_context_count = next_page.status_context_count;
        }
        pages += 1;
    }

    if let Some(total) = expected_total.or(conn.total_count) {
        if total > conn.nodes.len() {
            warnings.push(format!(
                "truncated {label}: fetched {} of {total} items",
                conn.nodes.len()
            ));
            return Ok(true);
        }
    }

    Ok(false)
}

fn paginate_pr_connections(
    target: &ParsedPrTarget,
    pr: &mut GqlPullRequest,
    runner: &dyn GhRunner,
    warnings: &mut Vec<String>,
    use_legacy_database_id: bool,
) -> Result<bool, AppError> {
    let mut truncated = false;
    let host = target.host.as_str();
    let owner = target.owner.as_str();
    let repo = target.repo.as_str();
    let number = target.number;

    let need_reviews = pr.reviews.page_info.has_next_page;
    let need_threads = pr.review_threads.page_info.has_next_page;
    let need_comments = pr.comments.page_info.has_next_page;
    let need_contexts = pr
        .commits
        .nodes
        .first()
        .and_then(|c| c.commit.status_check_rollup.as_ref())
        .is_some_and(|r| r.contexts.page_info.has_next_page);

    if need_reviews || need_threads || need_comments || need_contexts {
        let mut reviews_conn = std::mem::replace(
            &mut pr.reviews,
            GqlConnection {
                nodes: Vec::new(),
                page_info: GqlPageInfo::default(),
                total_count: None,
                check_run_count: None,
                status_context_count: None,
            },
        );
        let mut threads_conn = std::mem::replace(
            &mut pr.review_threads,
            GqlConnection {
                nodes: Vec::new(),
                page_info: GqlPageInfo::default(),
                total_count: None,
                check_run_count: None,
                status_context_count: None,
            },
        );
        let mut comments_conn = std::mem::replace(
            &mut pr.comments,
            GqlConnection {
                nodes: Vec::new(),
                page_info: GqlPageInfo::default(),
                total_count: None,
                check_run_count: None,
                status_context_count: None,
            },
        );
        let mut contexts_conn = pr
            .commits
            .nodes
            .first_mut()
            .and_then(|c| c.commit.status_check_rollup.as_mut())
            .map(|r| {
                std::mem::replace(
                    &mut r.contexts,
                    GqlConnection {
                        nodes: Vec::new(),
                        page_info: GqlPageInfo::default(),
                        total_count: None,
                        check_run_count: None,
                        status_context_count: None,
                    },
                )
            });

        let (r_res, t_res, c_res, ctx_res) = std::thread::scope(|s| {
            let r_h = s.spawn(|| -> Result<(bool, Vec<String>), AppError> {
                let mut w = Vec::new();
                let trunc = paginate_connection(
                    &mut reviews_conn,
                    "reviews",
                    None,
                    |cursor| {
                        let q = with_legacy_database_id(REVIEWS_PAGE_QUERY, use_legacy_database_id);
                        let d: GqlDataReviews = run_graphql_query(
                            host,
                            q.as_ref(),
                            &[("owner", owner), ("repo", repo), ("cursor", cursor)],
                            &[("number", number)],
                            runner,
                        )?;
                        d.repository
                            .and_then(|r| r.pull_request)
                            .map(|p| p.reviews)
                            .ok_or_else(|| AppError::Runtime("missing reviews page".to_string()))
                    },
                    &mut w,
                )?;
                Ok((trunc, w))
            });
            let t_h = s.spawn(|| -> Result<(bool, Vec<String>), AppError> {
                let mut w = Vec::new();
                let trunc = paginate_connection(
                    &mut threads_conn,
                    "reviewThreads",
                    None,
                    |cursor| {
                        let q = with_legacy_database_id(THREADS_PAGE_QUERY, use_legacy_database_id);
                        let d: GqlDataThreads = run_graphql_query(
                            host,
                            q.as_ref(),
                            &[("owner", owner), ("repo", repo), ("cursor", cursor)],
                            &[("number", number)],
                            runner,
                        )?;
                        d.repository
                            .and_then(|r| r.pull_request)
                            .map(|p| p.review_threads)
                            .ok_or_else(|| {
                                AppError::Runtime("missing reviewThreads page".to_string())
                            })
                    },
                    &mut w,
                )?;
                Ok((trunc, w))
            });
            let c_h = s.spawn(|| -> Result<(bool, Vec<String>), AppError> {
                let mut w = Vec::new();
                let trunc = paginate_connection(
                    &mut comments_conn,
                    "comments",
                    None,
                    |cursor| {
                        let d: GqlDataComments = run_graphql_query(
                            host,
                            ISSUE_COMMENTS_PAGE_QUERY,
                            &[("owner", owner), ("repo", repo), ("cursor", cursor)],
                            &[("number", number)],
                            runner,
                        )?;
                        d.repository
                            .and_then(|r| r.pull_request)
                            .map(|p| p.comments)
                            .ok_or_else(|| AppError::Runtime("missing comments page".to_string()))
                    },
                    &mut w,
                )?;
                Ok((trunc, w))
            });
            let ctx_h = s.spawn(|| -> Result<(bool, Vec<String>), AppError> {
                let mut w = Vec::new();
                let trunc = if let Some(ref mut ctx) = contexts_conn {
                    let expected = ctx
                        .check_run_count
                        .zip(ctx.status_context_count)
                        .map(|(a, b)| a + b);
                    paginate_connection(
                        ctx,
                        "statusCheckRollup.contexts",
                        expected,
                        |cursor| {
                            let d: GqlDataContexts = run_graphql_query(
                                host,
                                CONTEXTS_PAGE_QUERY,
                                &[("owner", owner), ("repo", repo), ("cursor", cursor)],
                                &[("number", number)],
                                runner,
                            )?;
                            d.repository
                                .and_then(|r| r.pull_request)
                                .and_then(|p| p.commits.nodes.into_iter().next())
                                .and_then(|c| c.commit.status_check_rollup)
                                .map(|r| r.contexts)
                                .ok_or_else(|| {
                                    AppError::Runtime("missing contexts page".to_string())
                                })
                        },
                        &mut w,
                    )?
                } else {
                    false
                };
                Ok((trunc, w))
            });

            (
                r_h.join().unwrap(),
                t_h.join().unwrap(),
                c_h.join().unwrap(),
                ctx_h.join().unwrap(),
            )
        });

        pr.reviews = reviews_conn;
        pr.review_threads = threads_conn;
        pr.comments = comments_conn;
        if let (Some(ctx_conn), Some(rollup)) = (
            contexts_conn,
            pr.commits
                .nodes
                .first_mut()
                .and_then(|c| c.commit.status_check_rollup.as_mut()),
        ) {
            rollup.contexts = ctx_conn;
        }
        for res in [r_res, t_res, c_res, ctx_res] {
            let (trunc, mut w) = res?;
            truncated |= trunc;
            warnings.append(&mut w);
        }
    } else {
        // Even when hasNextPage is false, detect mismatches against reported totalCount/rollup counts
        for (len, total, label) in [
            (pr.reviews.nodes.len(), pr.reviews.total_count, "reviews"),
            (
                pr.review_threads.nodes.len(),
                pr.review_threads.total_count,
                "reviewThreads",
            ),
            (pr.comments.nodes.len(), pr.comments.total_count, "comments"),
        ] {
            if let Some(tc) = total {
                if tc > len {
                    warnings.push(format!("truncated {label}: fetched {len} of {tc} items"));
                    truncated = true;
                }
            }
        }
        if let Some(rollup) = pr
            .commits
            .nodes
            .first()
            .and_then(|c| c.commit.status_check_rollup.as_ref())
        {
            if let Some(total) = rollup
                .contexts
                .check_run_count
                .zip(rollup.contexts.status_context_count)
                .map(|(a, b)| a + b)
            {
                if total > rollup.contexts.nodes.len() {
                    warnings.push(format!(
                        "truncated statusCheckRollup.contexts: fetched {} of {total} items",
                        rollup.contexts.nodes.len()
                    ));
                    truncated = true;
                }
            }
        }
    }

    // Paginate per-thread comments if any thread exceeded 50 comments
    for thread in &mut pr.review_threads.nodes {
        if thread.comments.page_info.has_next_page
            || thread
                .comments
                .total_count
                .is_some_and(|tc| tc > thread.comments.nodes.len())
        {
            let tid = thread.id.clone();
            let trunc = paginate_connection(
                &mut thread.comments,
                &format!("thread({tid}).comments"),
                None,
                |cursor| {
                    let q =
                        with_legacy_database_id(THREAD_COMMENTS_PAGE_QUERY, use_legacy_database_id);
                    let d: GqlNodeThreadComments = run_graphql_query(
                        host,
                        q.as_ref(),
                        &[("id", &tid), ("cursor", cursor)],
                        &[],
                        runner,
                    )?;
                    d.node
                        .map(|n| n.comments)
                        .ok_or_else(|| AppError::Runtime(format!("missing thread {tid} page")))
                },
                warnings,
            )?;
            truncated |= trunc;
        }
    }

    Ok(truncated)
}

fn resolve_pr_target(args: &PrArgs, runner: &dyn GhRunner) -> Result<ParsedPrTarget, AppError> {
    match args.reference.as_deref().map(str::trim) {
        Some("") => Err(AppError::Usage("PR reference cannot be empty".to_string())),
        Some(raw) if raw.starts_with("http://") || raw.starts_with("https://") => parse_pr_url(raw),
        Some(raw) => {
            let num_str = raw.strip_prefix('#').unwrap_or(raw);
            let number = num_str
                .parse::<u64>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or_else(|| AppError::Usage(format!("invalid PR reference: {raw}")))?;
            resolve_repo_for_number(args.repo.as_deref(), number, runner)
        }
        None => resolve_current_branch_pr(args.repo.as_deref(), runner),
    }
}

fn resolve_repo_for_number(
    repo_flag: Option<&str>,
    number: u64,
    runner: &dyn GhRunner,
) -> Result<ParsedPrTarget, AppError> {
    if let Some(repo) = repo_flag {
        let (owner, name) = split_owner_repo(repo)?;
        let host = std::env::var("GH_HOST")
            .ok()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "github.com".to_string());
        return Ok(ParsedPrTarget {
            host,
            owner: owner.to_string(),
            repo: name.to_string(),
            number,
            focus_anchor: None,
        });
    }

    let out = runner.run(None, &["repo", "view", "--json", "nameWithOwner,url"])?;
    if out.status != 0 {
        let msg = if out.stderr.is_empty() {
            "gh repo view failed".to_string()
        } else {
            out.stderr
        };
        return Err(AppError::Runtime(msg));
    }
    let info: RepoView = serde_json::from_slice(&out.stdout)
        .map_err(|err| AppError::Runtime(format!("invalid gh repo view JSON: {err}")))?;
    let host = extract_host(&info.url).ok_or_else(|| {
        AppError::Runtime(format!(
            "invalid repository URL from gh repo view: {}",
            info.url
        ))
    })?;
    let (owner, name) = split_owner_repo(&info.name_with_owner)?;
    Ok(ParsedPrTarget {
        host,
        owner: owner.to_string(),
        repo: name.to_string(),
        number,
        focus_anchor: None,
    })
}

fn resolve_current_branch_pr(
    repo_flag: Option<&str>,
    runner: &dyn GhRunner,
) -> Result<ParsedPrTarget, AppError> {
    let mut cmd_args: Vec<String> = vec!["pr".into(), "view".into()];
    if let Some(r) = repo_flag {
        let branch = current_git_branch()?;
        cmd_args.push(branch);
        cmd_args.push("--json".into());
        cmd_args.push("number,url".into());
        cmd_args.push("-R".into());
        cmd_args.push(r.to_string());
    } else {
        cmd_args.push("--json".into());
        cmd_args.push("number,url".into());
    }
    let arg_refs: Vec<&str> = cmd_args.iter().map(String::as_str).collect();
    let out = runner.run(None, &arg_refs)?;
    if out.status != 0 {
        return Err(classify_gh_error(&out.stderr, "gh pr view failed"));
    }
    let view: PrViewRef = serde_json::from_slice(&out.stdout)
        .map_err(|err| AppError::Runtime(format!("invalid gh pr view JSON: {err}")))?;
    let mut parsed = parse_pr_url(&view.url)?;
    parsed.number = view.number;
    Ok(parsed)
}

fn current_git_branch() -> Result<String, AppError> {
    current_git_branch_with(&crate::git::SubprocessGitRunner)
}

fn current_git_branch_with(git: &dyn crate::git::GitRunner) -> Result<String, AppError> {
    let out = git.run(None, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    if out.status == 1 {
        return Err(AppError::NotFound(
            "no current branch PR: HEAD is detached".to_string(),
        ));
    }
    if out.status != 0 {
        let msg = if out.stderr.is_empty() {
            "failed to resolve current git branch".to_string()
        } else {
            out.stderr
        };
        return Err(AppError::Runtime(msg));
    }
    let branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if branch.is_empty() {
        return Err(AppError::NotFound(
            "no current branch PR: HEAD is detached".to_string(),
        ));
    }
    Ok(branch)
}

fn parse_pr_url(raw: &str) -> Result<ParsedPrTarget, AppError> {
    let without_scheme = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .ok_or_else(|| AppError::Usage(format!("unsupported PR URL scheme: {raw}")))?;

    let (before_frag, fragment) = match without_scheme.split_once('#') {
        Some((pre, frag)) => (pre, Some(frag)),
        None => (without_scheme, None),
    };
    let before_query = before_frag.split('?').next().unwrap_or(before_frag);
    let (host, path) = before_query
        .split_once('/')
        .ok_or_else(|| AppError::Usage(format!("invalid PR URL: {raw}")))?;
    if host.is_empty() || host.contains('@') {
        return Err(AppError::Usage(format!("invalid PR URL host: {raw}")));
    }

    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    // Expect: <owner>/<repo>/pull/<number>[/(files|checks|commits)|/commits/<sha>|/files/<rev>]
    if segments.len() < 4 || segments.len() > 6 || segments[2] != "pull" {
        return Err(AppError::Usage(format!("invalid PR URL path: {raw}")));
    }
    match segments.len() {
        4 => {}
        5 => {
            if !matches!(segments[4], "files" | "checks" | "commits") {
                return Err(AppError::Usage(format!("invalid PR URL subpath: {raw}")));
            }
        }
        6 => {
            let valid_subpath = match segments[4] {
                "commits" => is_valid_commit_sha(segments[5]),
                "files" => is_valid_files_revision(segments[5]),
                _ => false,
            };
            if !valid_subpath {
                return Err(AppError::Usage(format!("invalid PR URL subpath: {raw}")));
            }
        }
        _ => unreachable!(),
    }
    let number = segments[3]
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| AppError::Usage(format!("invalid PR number in URL: {raw}")))?;

    let focus_anchor = fragment
        .filter(|f| f.starts_with("pullrequestreview-") || f.starts_with("discussion_r"))
        .map(str::to_string);

    Ok(ParsedPrTarget {
        host: host.to_ascii_lowercase(),
        owner: segments[0].to_string(),
        repo: segments[1].to_string(),
        number,
        focus_anchor,
    })
}

fn is_valid_commit_sha(s: &str) -> bool {
    (4..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_valid_revision_atom(s: &str) -> bool {
    s == "HEAD" || is_valid_commit_sha(s)
}

fn is_valid_files_revision(s: &str) -> bool {
    if is_valid_revision_atom(s) {
        return true;
    }
    if let Some((a, b)) = s.split_once("...") {
        return is_valid_revision_atom(a) && is_valid_revision_atom(b);
    }
    if let Some((a, b)) = s.split_once("..") {
        return is_valid_revision_atom(a) && is_valid_revision_atom(b);
    }
    false
}

fn extract_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') || host.chars().any(char::is_whitespace) {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

fn split_owner_repo(s: &str) -> Result<(&str, &str), AppError> {
    let mut parts = s.split('/');
    let owner = parts.next().unwrap_or("");
    let repo = parts.next().unwrap_or("");
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return Err(AppError::Usage(format!("invalid OWNER/REPO format: {s}")));
    }
    Ok((owner, repo))
}

fn classify_gh_error(stderr: &str, fallback: &str) -> AppError {
    let lower = stderr.to_ascii_lowercase();
    let is_repo_error = lower.contains("could not resolve to a repository")
        || lower.contains("repository not found");
    let msg = if stderr.is_empty() {
        fallback.to_string()
    } else {
        stderr.to_string()
    };
    if !is_repo_error
        && (lower.contains("could not resolve to a pullrequest")
            || lower.contains("could not resolve to a pull request")
            || lower.contains("no pull requests found")
            || (lower.contains("pull request") && lower.contains("not found")))
    {
        AppError::NotFound(msg)
    } else {
        AppError::Runtime(msg)
    }
}

fn filter_discussions(
    pr: &GqlPullRequest,
    focus_anchor: Option<&str>,
    args: &PrArgs,
) -> (
    Vec<PrReview>,
    Vec<PrReviewThread>,
    Vec<PrIssueComment>,
    PrOmitted,
    bool,
) {
    let focus_review_id = focus_anchor.and_then(|a| a.strip_prefix("pullrequestreview-"));
    let focus_comment_id = focus_anchor.and_then(|a| a.strip_prefix("discussion_r"));

    let mut reviews_raw: Vec<(&GqlReviewNode, bool)> = Vec::new();
    let all_reviews = &pr.reviews.nodes;
    let latest_non_empty_idx = all_reviews.iter().rposition(|r| !r.body.trim().is_empty());

    for (idx, r) in all_reviews.iter().enumerate() {
        let is_focused = focus_review_id
            .is_some_and(|fid| r.full_database_id.as_deref() == Some(fid) || r.id == fid);
        let non_empty = !r.body.trim().is_empty();
        let keep = is_focused
            || (non_empty
                && (args.all_comments
                    || r.state == "CHANGES_REQUESTED"
                    || Some(idx) == latest_non_empty_idx));
        if keep {
            reviews_raw.push((r, is_focused));
        }
    }
    reviews_raw.sort_by_key(|(_, focused)| usize::from(!focused));
    let reviews_truncated = reviews_raw.len() > args.max_comments;
    let reviews: Vec<PrReview> = reviews_raw
        .into_iter()
        .take(args.max_comments)
        .map(|(r, _)| PrReview {
            id: r.full_database_id.clone().unwrap_or_else(|| r.id.clone()),
            author: r
                .author
                .as_ref()
                .map(|a| a.login.clone())
                .unwrap_or_else(|| "ghost".to_string()),
            state: r.state.clone(),
            body: r.body.trim().to_string(),
        })
        .collect();

    let mut resolved_threads_omitted = 0usize;
    let mut threads_raw: Vec<(PrReviewThread, bool)> = Vec::new();
    for t in &pr.review_threads.nodes {
        let is_focused = focus_comment_id.is_some_and(|cid| {
            t.comments
                .nodes
                .iter()
                .any(|c| c.full_database_id.as_deref() == Some(cid) || c.id == cid)
        });
        if !args.all_comments && t.is_resolved && !is_focused {
            resolved_threads_omitted += 1;
            continue;
        }
        let comments = t
            .comments
            .nodes
            .iter()
            .map(|c| PrThreadComment {
                author: c
                    .author
                    .as_ref()
                    .map(|a| a.login.clone())
                    .unwrap_or_else(|| "ghost".to_string()),
                body: c.body.trim().to_string(),
            })
            .collect();
        threads_raw.push((
            PrReviewThread {
                id: t.id.clone(),
                path: t.path.clone(),
                line: t.line.or(t.original_line),
                is_resolved: t.is_resolved,
                is_outdated: t.is_outdated,
                comments,
            },
            is_focused,
        ));
    }
    threads_raw.sort_by_key(|(_, focused)| usize::from(!focused));
    let total_kept_threads = threads_raw.len();
    let threads_omitted = total_kept_threads.saturating_sub(args.max_comments);
    let threads: Vec<PrReviewThread> = threads_raw
        .into_iter()
        .take(args.max_comments)
        .map(|(t, _)| t)
        .collect();

    let total_issue_comments = pr.comments.nodes.len();
    let (issue_comments, issue_comments_omitted) = if args.all_comments {
        let list: Vec<PrIssueComment> = pr
            .comments
            .nodes
            .iter()
            .take(args.max_comments)
            .map(|c| PrIssueComment {
                author: c
                    .author
                    .as_ref()
                    .map(|a| a.login.clone())
                    .unwrap_or_else(|| "ghost".to_string()),
                body: c.body.trim().to_string(),
            })
            .collect();
        let omitted_ic = total_issue_comments.saturating_sub(list.len());
        (list, omitted_ic)
    } else {
        (Vec::new(), total_issue_comments)
    };

    (
        reviews,
        threads,
        issue_comments,
        PrOmitted {
            resolved_threads: resolved_threads_omitted,
            issue_comments: issue_comments_omitted,
            threads: threads_omitted,
        },
        reviews_truncated,
    )
}

#[derive(Debug, Clone)]
struct PendingFailedCheck {
    name: String,
    state: String,
    details_url: Option<String>,
    run_id: Option<String>,
    job_id: Option<String>,
}

fn partition_checks(pr: &GqlPullRequest) -> (PrChecksSummary, Vec<PendingFailedCheck>) {
    let mut summary = PrChecksSummary::default();
    let mut failed = Vec::new();

    let contexts = pr
        .commits
        .nodes
        .first()
        .and_then(|n| n.commit.status_check_rollup.as_ref())
        .map(|r| r.contexts.nodes.as_slice())
        .unwrap_or(&[]);

    for ctx in contexts {
        match ctx {
            GqlStatusContext::CheckRun {
                name,
                conclusion,
                status,
                details_url,
            } => {
                if status != "COMPLETED" {
                    summary.pending += 1;
                    continue;
                }
                let concl = conclusion.as_deref().unwrap_or("FAILURE");
                if matches!(concl, "SUCCESS" | "NEUTRAL" | "SKIPPED") {
                    summary.passed += 1;
                } else {
                    summary.failed += 1;
                    let (run_id, job_id) = details_url
                        .as_deref()
                        .map(parse_actions_run_and_job)
                        .unwrap_or((None, None));
                    failed.push(PendingFailedCheck {
                        name: name.clone(),
                        state: concl.to_string(),
                        details_url: details_url.clone(),
                        run_id,
                        job_id,
                    });
                }
            }
            GqlStatusContext::StatusContext {
                context,
                state,
                target_url,
            } => {
                if state == "SUCCESS" {
                    summary.passed += 1;
                } else if matches!(state.as_str(), "PENDING" | "EXPECTED") {
                    summary.pending += 1;
                } else {
                    summary.failed += 1;
                    failed.push(PendingFailedCheck {
                        name: context.clone(),
                        state: state.clone(),
                        details_url: target_url.clone(),
                        run_id: None,
                        job_id: None,
                    });
                }
            }
            GqlStatusContext::Unknown => {}
        }
    }

    (summary, failed)
}

fn parse_actions_run_and_job(url: &str) -> (Option<String>, Option<String>) {
    let marker = "/actions/runs/";
    let Some(idx) = url.find(marker) else {
        return (None, None);
    };
    let after = &url[idx + marker.len()..];
    let run_digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    if run_digits.is_empty() {
        return (None, None);
    }
    let rest = &after[run_digits.len()..];
    let job_id = [("/job/", 5usize), ("/jobs/", 6usize)]
        .into_iter()
        .filter_map(|(pat, len)| rest.find(pat).map(|jidx| (jidx, &rest[jidx + len..])))
        .min_by_key(|(jidx, _)| *jidx)
        .and_then(|(_, sub)| {
            let jdigits: String = sub.chars().take_while(|c| c.is_ascii_digit()).collect();
            if jdigits.is_empty() {
                None
            } else {
                Some(jdigits)
            }
        });
    (Some(run_digits), job_id)
}

fn fetch_single_failed_check_log(
    host: &str,
    owner_repo: &str,
    chk: PendingFailedCheck,
    tail_lines: usize,
    runner: &dyn GhRunner,
) -> (FailedCheck, Option<String>) {
    let Some(run_id) = chk.run_id else {
        return (
            FailedCheck {
                name: chk.name,
                state: chk.state,
                details_url: chk.details_url,
                log_status: LogStatus::ExternalNoLog,
                log_tail: None,
                log_truncated: false,
            },
            None,
        );
    };

    let mut args = vec!["run", "view", &run_id];
    let job_str;
    if let Some(jid) = &chk.job_id {
        job_str = jid.clone();
        args.push("--job");
        args.push(&job_str);
    }
    let host_owner_repo = format!("{host}/{owner_repo}");
    args.push("--log-failed");
    args.push("-R");
    args.push(&host_owner_repo);

    match runner.run(Some(host), &args) {
        Ok(out) if out.status == 0 => {
            let cleaned = clean_log(&String::from_utf8_lossy(&out.stdout));
            if cleaned.trim().is_empty() {
                let warn = format!(
                    "unavailable Actions log for {} (run {}): empty --log-failed output",
                    chk.name, run_id
                );
                (
                    FailedCheck {
                        name: chk.name,
                        state: chk.state,
                        details_url: chk.details_url,
                        log_status: LogStatus::Unavailable,
                        log_tail: None,
                        log_truncated: false,
                    },
                    Some(warn),
                )
            } else {
                let (tail, log_truncated) = tail_log_lines(&cleaned, tail_lines);
                (
                    FailedCheck {
                        name: chk.name,
                        state: chk.state,
                        details_url: chk.details_url,
                        log_status: LogStatus::Ok,
                        log_tail: Some(tail),
                        log_truncated,
                    },
                    None,
                )
            }
        }
        Ok(out) => {
            let reason = if out.stderr.is_empty() {
                format!("gh run view exited {}", out.status)
            } else {
                out.stderr
            };
            let warn = format!(
                "unavailable Actions log for {} (run {}): {}",
                chk.name, run_id, reason
            );
            (
                FailedCheck {
                    name: chk.name,
                    state: chk.state,
                    details_url: chk.details_url,
                    log_status: LogStatus::Unavailable,
                    log_tail: None,
                    log_truncated: false,
                },
                Some(warn),
            )
        }
        Err(err) => {
            let warn = format!(
                "unavailable Actions log for {} (run {}): {}",
                chk.name, run_id, err
            );
            (
                FailedCheck {
                    name: chk.name,
                    state: chk.state,
                    details_url: chk.details_url,
                    log_status: LogStatus::Unavailable,
                    log_tail: None,
                    log_truncated: false,
                },
                Some(warn),
            )
        }
    }
}

type LogFetchResult = (FailedCheck, Option<String>);

fn fetch_failed_check_logs(
    host: &str,
    owner_repo: &str,
    pending: Vec<PendingFailedCheck>,
    tail_lines: usize,
    runner: &dyn GhRunner,
) -> (Vec<FailedCheck>, Vec<String>) {
    if pending.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let total = pending.len();
    let slots: Vec<Mutex<Option<PendingFailedCheck>>> =
        pending.into_iter().map(|c| Mutex::new(Some(c))).collect();
    let results: Vec<Mutex<Option<LogFetchResult>>> =
        (0..total).map(|_| Mutex::new(None)).collect();
    let next_idx = AtomicUsize::new(0);
    let worker_count = total.min(MAX_LOG_FETCH_CONCURRENCY);

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                if idx >= total {
                    break;
                }
                let chk = slots[idx]
                    .lock()
                    .unwrap()
                    .take()
                    .expect("each slot index is claimed once");
                let res = fetch_single_failed_check_log(host, owner_repo, chk, tail_lines, runner);
                *results[idx].lock().unwrap() = Some(res);
            });
        }
    });

    let mut checks = Vec::with_capacity(total);
    let mut warnings = Vec::new();
    for slot in results {
        let (chk, warn) = slot
            .into_inner()
            .unwrap()
            .expect("every check slot must complete");
        checks.push(chk);
        if let Some(w) = warn {
            warnings.push(w);
        }
    }
    (checks, warnings)
}

fn tail_log_lines(cleaned: &str, max_lines: usize) -> (String, bool) {
    let lines: Vec<&str> = cleaned.lines().collect();
    if max_lines == 0 {
        return (String::new(), !lines.is_empty());
    }
    if lines.len() <= max_lines {
        (lines.join("\n"), false)
    } else {
        let start = lines.len() - max_lines;
        (lines[start..].join("\n"), true)
    }
}

#[derive(Debug, Deserialize)]
struct RepoView {
    #[serde(rename = "nameWithOwner")]
    name_with_owner: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct PrViewRef {
    number: u64,
    url: String,
}

#[derive(Debug, Deserialize)]
struct GraphQlResponse<T> {
    data: Option<T>,
    errors: Option<Vec<GqlError>>,
}

#[derive(Debug, Deserialize)]
struct GqlError {
    message: String,
}

#[derive(Debug, Deserialize)]
struct GqlData {
    repository: Option<GqlRepository>,
}

#[derive(Debug, Deserialize)]
struct GqlRepository {
    #[serde(rename = "pullRequest")]
    pull_request: Option<GqlPullRequest>,
}

#[derive(Debug, Deserialize)]
struct GqlDataReviews {
    repository: Option<GqlRepoReviews>,
}

#[derive(Debug, Deserialize)]
struct GqlRepoReviews {
    #[serde(rename = "pullRequest")]
    pull_request: Option<GqlPrReviews>,
}

#[derive(Debug, Deserialize)]
struct GqlPrReviews {
    reviews: GqlConnection<GqlReviewNode>,
}

#[derive(Debug, Deserialize)]
struct GqlDataThreads {
    repository: Option<GqlRepoThreads>,
}

#[derive(Debug, Deserialize)]
struct GqlRepoThreads {
    #[serde(rename = "pullRequest")]
    pull_request: Option<GqlPrThreads>,
}

#[derive(Debug, Deserialize)]
struct GqlPrThreads {
    #[serde(rename = "reviewThreads")]
    review_threads: GqlConnection<GqlReviewThreadNode>,
}

#[derive(Debug, Deserialize)]
struct GqlDataComments {
    repository: Option<GqlRepoComments>,
}

#[derive(Debug, Deserialize)]
struct GqlRepoComments {
    #[serde(rename = "pullRequest")]
    pull_request: Option<GqlPrComments>,
}

#[derive(Debug, Deserialize)]
struct GqlPrComments {
    comments: GqlConnection<GqlIssueCommentNode>,
}

#[derive(Debug, Deserialize)]
struct GqlDataContexts {
    repository: Option<GqlRepoContexts>,
}

#[derive(Debug, Deserialize)]
struct GqlRepoContexts {
    #[serde(rename = "pullRequest")]
    pull_request: Option<GqlPrContexts>,
}

#[derive(Debug, Deserialize)]
struct GqlPrContexts {
    commits: GqlConnection<GqlCommitNodeWrap>,
}

#[derive(Debug, Deserialize)]
struct GqlNodeThreadComments {
    node: Option<GqlThreadCommentsOnly>,
}

#[derive(Debug, Deserialize)]
struct GqlThreadCommentsOnly {
    comments: GqlConnection<GqlThreadCommentNode>,
}

#[derive(Debug, Deserialize)]
struct GqlPullRequest {
    number: u64,
    url: String,
    title: String,
    state: String,
    #[serde(rename = "isDraft")]
    is_draft: bool,
    mergeable: String,
    #[serde(rename = "baseRefName")]
    base_ref_name: String,
    #[serde(rename = "headRefName")]
    head_ref_name: String,
    #[serde(rename = "reviewDecision")]
    review_decision: Option<String>,
    reviews: GqlConnection<GqlReviewNode>,
    #[serde(rename = "reviewThreads")]
    review_threads: GqlConnection<GqlReviewThreadNode>,
    comments: GqlConnection<GqlIssueCommentNode>,
    commits: GqlConnection<GqlCommitNodeWrap>,
}

#[derive(Debug, Default, Deserialize)]
struct GqlPageInfo {
    #[serde(rename = "hasNextPage", default)]
    has_next_page: bool,
    #[serde(rename = "endCursor", default)]
    end_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlConnection<T> {
    #[serde(default = "Vec::new")]
    nodes: Vec<T>,
    #[serde(rename = "pageInfo", default)]
    page_info: GqlPageInfo,
    #[serde(rename = "totalCount", default)]
    total_count: Option<usize>,
    #[serde(rename = "checkRunCount", default)]
    check_run_count: Option<usize>,
    #[serde(rename = "statusContextCount", default)]
    status_context_count: Option<usize>,
}

fn deserialize_opt_bigint<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct BigIntVisitor;

    impl<'de> serde::de::Visitor<'de> for BigIntVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("null, a BigInt string, or an unsigned integer")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D2>(self, d: D2) -> Result<Self::Value, D2::Error>
        where
            D2: serde::Deserializer<'de>,
        {
            d.deserialize_any(self)
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            self.visit_str(&v)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            if v < 0 {
                return Err(E::custom(format!("negative BigInt id: {v}")));
            }
            Ok(Some(v.to_string()))
        }
    }

    deserializer.deserialize_option(BigIntVisitor)
}

#[derive(Debug, Deserialize)]
struct GqlAuthor {
    login: String,
}

#[derive(Debug, Deserialize)]
struct GqlReviewNode {
    #[serde(
        rename = "fullDatabaseId",
        alias = "databaseId",
        default,
        deserialize_with = "deserialize_opt_bigint"
    )]
    full_database_id: Option<String>,
    id: String,
    author: Option<GqlAuthor>,
    state: String,
    body: String,
}

#[derive(Debug, Deserialize)]
struct GqlReviewThreadNode {
    id: String,
    path: String,
    line: Option<u64>,
    #[serde(rename = "originalLine")]
    original_line: Option<u64>,
    #[serde(rename = "isResolved")]
    is_resolved: bool,
    #[serde(rename = "isOutdated")]
    is_outdated: bool,
    comments: GqlConnection<GqlThreadCommentNode>,
}

#[derive(Debug, Deserialize)]
struct GqlThreadCommentNode {
    #[serde(
        rename = "fullDatabaseId",
        alias = "databaseId",
        default,
        deserialize_with = "deserialize_opt_bigint"
    )]
    full_database_id: Option<String>,
    id: String,
    author: Option<GqlAuthor>,
    body: String,
}

#[derive(Debug, Deserialize)]
struct GqlIssueCommentNode {
    author: Option<GqlAuthor>,
    body: String,
}

#[derive(Debug, Deserialize)]
struct GqlCommitNodeWrap {
    commit: GqlCommit,
}

#[derive(Debug, Deserialize)]
struct GqlCommit {
    #[serde(rename = "statusCheckRollup")]
    status_check_rollup: Option<GqlStatusRollup>,
}

#[derive(Debug, Deserialize)]
struct GqlStatusRollup {
    contexts: GqlConnection<GqlStatusContext>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "__typename")]
enum GqlStatusContext {
    CheckRun {
        name: String,
        conclusion: Option<String>,
        status: String,
        #[serde(rename = "detailsUrl")]
        details_url: Option<String>,
    },
    StatusContext {
        context: String,
        state: String,
        #[serde(rename = "targetUrl")]
        target_url: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_conn<T>(nodes: Vec<T>) -> GqlConnection<T> {
        GqlConnection {
            nodes,
            page_info: GqlPageInfo::default(),
            total_count: None,
            check_run_count: None,
            status_context_count: None,
        }
    }

    #[test]
    fn gql_connection_defaults_missing_nodes_to_empty_vec() {
        let empty: GqlConnection<GqlIssueCommentNode> = serde_json::from_str("{}").unwrap();
        assert!(empty.nodes.is_empty());

        let populated: GqlConnection<GqlIssueCommentNode> =
            serde_json::from_str(r#"{"nodes":[{"author":{"login":"octo"},"body":"hi"}]}"#).unwrap();
        assert_eq!(populated.nodes.len(), 1);
        assert_eq!(populated.nodes[0].body, "hi");
    }

    #[test]
    fn parse_actions_run_and_job_ignores_job_segments_before_actions_runs() {
        assert_eq!(
            parse_actions_run_and_job("https://github.com/job/111/actions/runs/456/job/789"),
            (Some("456".to_string()), Some("789".to_string()))
        );
        assert_eq!(
            parse_actions_run_and_job(
                "https://github.com/org/jobs/999/actions/runs/457/jobs/890?check_suite_focus=true"
            ),
            (Some("457".to_string()), Some("890".to_string()))
        );
        assert_eq!(
            parse_actions_run_and_job("https://github.com/job/111/actions/runs/458"),
            (Some("458".to_string()), None)
        );
    }

    #[test]
    fn filter_discussions_handles_reviews_original_line_ghost_and_node_anchors() {
        let pr = GqlPullRequest {
            number: 1,
            url: "https://github.com/acme/widget/pull/1".to_string(),
            title: "t".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            mergeable: "MERGEABLE".to_string(),
            base_ref_name: "master".to_string(),
            head_ref_name: "feat".to_string(),
            review_decision: None,
            reviews: test_conn(vec![
                GqlReviewNode {
                    full_database_id: Some("10".to_string()),
                    id: "PRR_OLD".to_string(),
                    author: Some(GqlAuthor {
                        login: "bob".to_string(),
                    }),
                    state: "COMMENTED".to_string(),
                    body: "older note".to_string(),
                },
                GqlReviewNode {
                    full_database_id: Some("11".to_string()),
                    id: "PRR_CR".to_string(),
                    author: None,
                    state: "CHANGES_REQUESTED".to_string(),
                    body: "must fix".to_string(),
                },
                GqlReviewNode {
                    full_database_id: Some("12".to_string()),
                    id: "PRR_LATEST".to_string(),
                    author: Some(GqlAuthor {
                        login: "alice".to_string(),
                    }),
                    state: "APPROVED".to_string(),
                    body: "lgtm".to_string(),
                },
                GqlReviewNode {
                    full_database_id: Some("13".to_string()),
                    id: "PRR_EMPTY".to_string(),
                    author: Some(GqlAuthor {
                        login: "carol".to_string(),
                    }),
                    state: "COMMENTED".to_string(),
                    body: "   ".to_string(),
                },
            ]),
            review_threads: test_conn(vec![GqlReviewThreadNode {
                id: "RT_RES".to_string(),
                path: "src/old.rs".to_string(),
                line: None,
                original_line: Some(77),
                is_resolved: true,
                is_outdated: true,
                comments: test_conn(vec![
                    GqlThreadCommentNode {
                        full_database_id: Some("20".to_string()),
                        id: "C_RES".to_string(),
                        author: None,
                        body: "first".to_string(),
                    },
                    GqlThreadCommentNode {
                        full_database_id: Some("21".to_string()),
                        id: "C_RES2".to_string(),
                        author: Some(GqlAuthor {
                            login: "dan".to_string(),
                        }),
                        body: "reply".to_string(),
                    },
                ]),
            }]),
            comments: test_conn(Vec::new()),
            commits: test_conn(Vec::new()),
        };

        let args = PrArgs {
            reference: None,
            repo: None,
            all_comments: false,
            max_comments: 20,
            tail_lines: 40,
            max_bytes: 3600,
            json: true,
        };

        // Default filtering keeps CHANGES_REQUESTED (ghost) + latest non-empty APPROVED, drops older & empty
        let (reviews, threads, _, omitted, _) = filter_discussions(&pr, None, &args);
        assert_eq!(reviews.len(), 2);
        assert_eq!(reviews[0].author, "ghost");
        assert_eq!(reviews[1].id, "12");
        assert!(threads.is_empty());
        assert_eq!(omitted.resolved_threads, 1);

        // Node-ID discussion anchor pins resolved thread with originalLine & multi-comment ghost fallback
        let (_, anchored_threads, _, _, _) =
            filter_discussions(&pr, Some("discussion_rC_RES"), &args);
        assert_eq!(anchored_threads.len(), 1);
        assert_eq!(anchored_threads[0].line, Some(77));
        assert_eq!(anchored_threads[0].comments.len(), 2);
        assert_eq!(anchored_threads[0].comments[0].author, "ghost");
        assert_eq!(anchored_threads[0].comments[1].author, "dan");

        // Node-ID review anchor pins older review first
        let (anchored_reviews, _, _, _, _) =
            filter_discussions(&pr, Some("pullrequestreview-PRR_OLD"), &args);
        assert_eq!(anchored_reviews[0].id, "10");
    }

    #[test]
    fn partition_checks_classifies_pending_neutral_skipped_null_and_status_context() {
        let pr = GqlPullRequest {
            number: 1,
            url: "https://github.com/acme/widget/pull/1".to_string(),
            title: "t".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            mergeable: "MERGEABLE".to_string(),
            base_ref_name: "master".to_string(),
            head_ref_name: "feat".to_string(),
            review_decision: None,
            reviews: test_conn(Vec::new()),
            review_threads: test_conn(Vec::new()),
            comments: test_conn(Vec::new()),
            commits: test_conn(vec![GqlCommitNodeWrap {
                commit: GqlCommit {
                    status_check_rollup: Some(GqlStatusRollup {
                        contexts: test_conn(vec![
                            GqlStatusContext::CheckRun {
                                name: "queued".to_string(),
                                conclusion: None,
                                status: "QUEUED".to_string(),
                                details_url: None,
                            },
                            GqlStatusContext::CheckRun {
                                name: "neutral".to_string(),
                                conclusion: Some("NEUTRAL".to_string()),
                                status: "COMPLETED".to_string(),
                                details_url: None,
                            },
                            GqlStatusContext::CheckRun {
                                name: "skipped".to_string(),
                                conclusion: Some("SKIPPED".to_string()),
                                status: "COMPLETED".to_string(),
                                details_url: None,
                            },
                            GqlStatusContext::CheckRun {
                                name: "null-concl".to_string(),
                                conclusion: None,
                                status: "COMPLETED".to_string(),
                                details_url: Some("https://ci.ext/build/9".to_string()),
                            },
                            GqlStatusContext::StatusContext {
                                context: "sc/ok".to_string(),
                                state: "SUCCESS".to_string(),
                                target_url: None,
                            },
                            GqlStatusContext::StatusContext {
                                context: "sc/pend".to_string(),
                                state: "PENDING".to_string(),
                                target_url: None,
                            },
                            GqlStatusContext::StatusContext {
                                context: "sc/exp".to_string(),
                                state: "EXPECTED".to_string(),
                                target_url: None,
                            },
                        ]),
                    }),
                },
            }]),
        };

        let (summary, failed) = partition_checks(&pr);
        assert_eq!(summary.passed, 3);
        assert_eq!(summary.pending, 3);
        assert_eq!(summary.failed, 1);
        assert_eq!(failed[0].name, "null-concl");
        assert_eq!(failed[0].state, "FAILURE");
        assert_eq!(failed[0].run_id, None);
    }

    #[test]
    fn collect_pr_brief_with_in_process_mock_gh_runner() {
        use std::sync::Mutex;

        struct InProcessGh {
            recorded: Mutex<Vec<(Option<String>, Vec<String>)>>,
        }

        impl GhRunner for InProcessGh {
            fn run(&self, host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
                self.recorded.lock().unwrap().push((
                    host.map(str::to_string),
                    args.iter().map(|s| s.to_string()).collect(),
                ));
                match (args.first().copied(), args.get(1).copied()) {
                    (Some("repo"), Some("view")) => Ok(CmdOutput {
                        status: 0,
                        stdout: br#"{"nameWithOwner":"acme/widget","url":"https://github.com/acme/widget"}"#.to_vec(),
                        stderr: String::new(),
                    }),
                    (Some("pr"), Some("view")) => Ok(CmdOutput {
                        status: 0,
                        stdout: br#"{"number":42,"url":"https://ghe.example.com/acme/widget/pull/42"}"#.to_vec(),
                        stderr: String::new(),
                    }),
                    (Some("api"), Some("graphql")) => Ok(CmdOutput {
                        status: 0,
                        stdout: br#"{
                          "data": {
                            "repository": {
                              "pullRequest": {
                                "number": 42,
                                "url": "https://github.com/acme/widget/pull/42",
                                "title": "In-process mock PR",
                                "state": "OPEN",
                                "isDraft": false,
                                "mergeable": "MERGEABLE",
                                "baseRefName": "master",
                                "headRefName": "feat/in-process",
                                "reviewDecision": null,
                                "reviews": {"nodes": []},
                                "reviewThreads": {"nodes": []},
                                "comments": {"nodes": []},
                                "commits": {"nodes": [{
                                  "commit": {
                                    "statusCheckRollup": {
                                      "contexts": {"nodes": [
                                        {"__typename": "CheckRun", "name": "ci", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/901/job/902"}
                                      ]}
                                    }
                                  }
                                }]}
                              }
                            }
                          }
                        }"#.to_vec(),
                        stderr: String::new(),
                    }),
                    (Some("run"), Some("view")) => Ok(CmdOutput {
                        status: 0,
                        stdout: b"\x1b[31merror\x1b[0m: fail\n".to_vec(),
                        stderr: String::new(),
                    }),
                    _ => Err(AppError::Runtime("unexpected call".to_string())),
                }
            }
        }

        // Numeric PR triggers repo view -> graphql -> run view --job with explicit github.com host
        let num_runner = InProcessGh {
            recorded: Mutex::new(Vec::new()),
        };
        let num_args = PrArgs {
            reference: Some("42".to_string()),
            repo: None,
            all_comments: false,
            max_comments: 20,
            tail_lines: 40,
            max_bytes: 3600,
            json: true,
        };
        let num_brief = collect_pr_brief(&num_args, &num_runner).unwrap();
        assert_eq!(num_brief.host, "github.com");
        assert_eq!(
            num_brief.failed_checks[0].log_tail.as_deref(),
            Some("error: fail")
        );
        let num_calls = num_runner.recorded.lock().unwrap();
        assert_eq!(num_calls[0].0, None);
        assert_eq!(
            num_calls[0].1,
            ["repo", "view", "--json", "nameWithOwner,url"]
        );
        assert_eq!(num_calls[1].0.as_deref(), Some("github.com"));
        assert!(num_calls[1]
            .1
            .windows(2)
            .any(|w| w == ["--hostname", "github.com"]));
        assert_eq!(num_calls[2].0.as_deref(), Some("github.com"));
        assert!(num_calls[2].1.windows(2).any(|w| w == ["--job", "902"]));

        // Current-branch fallback triggers pr view -> graphql with GHE host from pr view URL
        let cur_runner = InProcessGh {
            recorded: Mutex::new(Vec::new()),
        };
        let cur_args = PrArgs {
            reference: None,
            repo: None,
            all_comments: false,
            max_comments: 20,
            tail_lines: 40,
            max_bytes: 3600,
            json: true,
        };
        let cur_brief = collect_pr_brief(&cur_args, &cur_runner).unwrap();
        assert_eq!(cur_brief.host, "ghe.example.com");
        let cur_calls = cur_runner.recorded.lock().unwrap();
        assert_eq!(cur_calls[0].1, ["pr", "view", "--json", "number,url"]);
        assert_eq!(cur_calls[1].0.as_deref(), Some("ghe.example.com"));
        assert!(cur_calls[1]
            .1
            .windows(2)
            .any(|w| w == ["--hostname", "ghe.example.com"]));
    }

    #[test]
    fn graphql_queries_request_full_database_id_and_parse_64bit_bigint_strings() {
        for q in [
            PR_GRAPHQL_QUERY,
            REVIEWS_PAGE_QUERY,
            THREADS_PAGE_QUERY,
            THREAD_COMMENTS_PAGE_QUERY,
        ] {
            assert!(
                !q.contains("databaseId"),
                "query must not reference deprecated databaseId:\n{q}"
            );
            assert!(
                q.contains("fullDatabaseId"),
                "query must request fullDatabaseId:\n{q}"
            );
        }

        let str_review: GqlReviewNode = serde_json::from_str(
            r#"{"fullDatabaseId":"9007199254740993","id":"PRR_BIG","state":"COMMENTED","body":"big"}"#,
        )
        .unwrap();
        assert_eq!(
            str_review.full_database_id.as_deref(),
            Some("9007199254740993")
        );

        let num_comment: GqlThreadCommentNode =
            serde_json::from_str(r#"{"fullDatabaseId":8589934592,"id":"C_BIG","body":"ok"}"#)
                .unwrap();
        assert_eq!(num_comment.full_database_id.as_deref(), Some("8589934592"));

        // JSON null and omitted field default to None
        let null_review: GqlReviewNode = serde_json::from_str(
            r#"{"fullDatabaseId":null,"id":"PRR_NULL","state":"COMMENTED","body":"n"}"#,
        )
        .unwrap();
        assert_eq!(null_review.full_database_id, None);

        let omitted_review: GqlReviewNode =
            serde_json::from_str(r#"{"id":"PRR_OMIT","state":"COMMENTED","body":"o"}"#).unwrap();
        assert_eq!(omitted_review.full_database_id, None);

        // Empty and whitespace-only strings return None; padded non-empty strings trim
        for raw in ["", "   \\t\\n"] {
            let payload = format!(r#"{{"fullDatabaseId":"{raw}","id":"C_EMPTY","body":"e"}}"#);
            let c: GqlThreadCommentNode = serde_json::from_str(&payload).unwrap();
            assert_eq!(c.full_database_id, None, "expected None for {raw:?}");
        }
        let padded: GqlReviewNode = serde_json::from_str(
            r#"{"fullDatabaseId":" 42 ","id":"PRR_PAD","state":"COMMENTED","body":"p"}"#,
        )
        .unwrap();
        assert_eq!(padded.full_database_id.as_deref(), Some("42"));

        // Negative integer fails deserialization via visit_i64
        let neg_err = serde_json::from_str::<GqlReviewNode>(
            r#"{"fullDatabaseId":-1,"id":"PRR_NEG","state":"COMMENTED","body":"bad"}"#,
        )
        .unwrap_err();
        assert!(
            neg_err.to_string().contains("negative BigInt id: -1"),
            "unexpected error: {neg_err}"
        );

        // Legacy databaseId alias deserializes into full_database_id on both reviews and comments
        let alias_review: GqlReviewNode = serde_json::from_str(
            r#"{"databaseId":"9007199254740999","id":"PRR_ALIAS","state":"COMMENTED","body":"a"}"#,
        )
        .unwrap();
        assert_eq!(
            alias_review.full_database_id.as_deref(),
            Some("9007199254740999")
        );
        let alias_comment: GqlThreadCommentNode =
            serde_json::from_str(r#"{"databaseId":8589934593,"id":"C_ALIAS","body":"ac"}"#)
                .unwrap();
        assert_eq!(
            alias_comment.full_database_id.as_deref(),
            Some("8589934593")
        );
    }

    #[test]
    fn paginate_connection_guards_and_errors_and_missing_gql_data() {
        // 1. MAX_GRAPHQL_PAGES limit
        let mut max_conn = test_conn(vec![1usize]);
        max_conn.page_info = GqlPageInfo {
            has_next_page: true,
            end_cursor: Some("c1".to_string()),
        };
        let mut warnings = Vec::new();
        let mut seq = 1usize;
        let trunc = paginate_connection(
            &mut max_conn,
            "reviews",
            None,
            |_cursor| {
                seq += 1;
                Ok(GqlConnection {
                    nodes: vec![seq],
                    page_info: GqlPageInfo {
                        has_next_page: true,
                        end_cursor: Some(format!("c{seq}")),
                    },
                    total_count: None,
                    check_run_count: None,
                    status_context_count: None,
                })
            },
            &mut warnings,
        )
        .unwrap();
        assert!(trunc);
        assert_eq!(max_conn.nodes.len(), MAX_GRAPHQL_PAGES);
        assert_eq!(
            warnings,
            vec![format!(
                "truncated reviews: fetched {MAX_GRAPHQL_PAGES} items (page limit reached)"
            )]
        );

        // 2. Repeated cursor
        let mut rep_conn = test_conn(vec![1usize]);
        rep_conn.page_info = GqlPageInfo {
            has_next_page: true,
            end_cursor: Some("c1".to_string()),
        };
        warnings.clear();
        let trunc = paginate_connection(
            &mut rep_conn,
            "reviews",
            None,
            |_| {
                Ok(GqlConnection {
                    nodes: vec![2],
                    page_info: GqlPageInfo {
                        has_next_page: true,
                        end_cursor: Some("c1".to_string()),
                    },
                    total_count: None,
                    check_run_count: None,
                    status_context_count: None,
                })
            },
            &mut warnings,
        )
        .unwrap();
        assert!(trunc);
        assert_eq!(
            warnings,
            vec!["truncated reviews: fetched 2 items (repeated cursor)"]
        );

        // 3. Empty continuation page with hasNextPage=true
        let mut empty_conn = test_conn(vec![1usize]);
        empty_conn.page_info = GqlPageInfo {
            has_next_page: true,
            end_cursor: Some("c1".to_string()),
        };
        warnings.clear();
        let trunc = paginate_connection(
            &mut empty_conn,
            "comments",
            None,
            |_| {
                Ok(GqlConnection {
                    nodes: Vec::new(),
                    page_info: GqlPageInfo {
                        has_next_page: true,
                        end_cursor: Some("c2".to_string()),
                    },
                    total_count: None,
                    check_run_count: None,
                    status_context_count: None,
                })
            },
            &mut warnings,
        )
        .unwrap();
        assert!(trunc);
        assert_eq!(
            warnings,
            vec!["truncated comments: fetched 1 items (empty continuation page)"]
        );

        // 4. fetch_page Err propagation without pushing warning
        let mut err_conn = test_conn(vec![1usize]);
        err_conn.page_info = GqlPageInfo {
            has_next_page: true,
            end_cursor: Some("c1".to_string()),
        };
        warnings.clear();
        let err = paginate_connection(
            &mut err_conn,
            "reviews",
            None,
            |_| Err(AppError::Runtime("boom".to_string())),
            &mut warnings,
        )
        .unwrap_err();
        assert_eq!(err, AppError::Runtime("boom".to_string()));
        assert!(warnings.is_empty());

        // 5. Post-pagination total > nodes.len() (both expected_total and conn.total_count)
        let mut tot_conn = test_conn(vec![1usize]);
        tot_conn.total_count = Some(3);
        tot_conn.page_info = GqlPageInfo {
            has_next_page: true,
            end_cursor: Some("c1".to_string()),
        };
        warnings.clear();
        let trunc = paginate_connection(
            &mut tot_conn,
            "statusCheckRollup.contexts",
            Some(5),
            |_| {
                Ok(GqlConnection {
                    nodes: vec![2],
                    page_info: GqlPageInfo {
                        has_next_page: false,
                        end_cursor: None,
                    },
                    total_count: Some(3),
                    check_run_count: Some(4),
                    status_context_count: Some(1),
                })
            },
            &mut warnings,
        )
        .unwrap();
        assert!(trunc);
        assert_eq!(
            warnings,
            vec!["truncated statusCheckRollup.contexts: fetched 2 of 5 items"]
        );

        let mut tc_conn = test_conn(vec![1usize]);
        tc_conn.total_count = Some(4);
        warnings.clear();
        let trunc = paginate_connection(
            &mut tc_conn,
            "thread(T1).comments",
            None,
            |_| unreachable!(),
            &mut warnings,
        )
        .unwrap();
        assert!(trunc);
        assert_eq!(
            warnings,
            vec!["truncated thread(T1).comments: fetched 1 of 4 items"]
        );

        // 6. run_graphql_query missing data response
        struct NullDataGh {
            payload: &'static [u8],
        }
        impl GhRunner for NullDataGh {
            fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
                Ok(CmdOutput {
                    status: 0,
                    stdout: self.payload.to_vec(),
                    stderr: String::new(),
                })
            }
        }
        for payload in [br#"{}"#.as_slice(), br#"{"data":null}"#.as_slice()] {
            let res: Result<GqlData, AppError> = run_graphql_query(
                "github.com",
                PR_GRAPHQL_QUERY,
                &[("owner", "acme"), ("repo", "widget")],
                &[("number", 1)],
                &NullDataGh { payload },
            );
            assert_eq!(
                res.unwrap_err(),
                AppError::Runtime("missing data in gh graphql response".to_string())
            );
        }
    }

    #[test]
    fn current_git_branch_with_handles_empty_detached_and_non_1_errors() {
        struct MockGit {
            res: Result<CmdOutput, AppError>,
        }
        impl crate::git::GitRunner for MockGit {
            fn run(
                &self,
                _repo: Option<&std::path::Path>,
                args: &[&str],
            ) -> Result<CmdOutput, AppError> {
                assert_eq!(args, ["symbolic-ref", "--quiet", "--short", "HEAD"]);
                self.res.clone()
            }
        }

        assert_eq!(
            current_git_branch_with(&MockGit {
                res: Ok(CmdOutput {
                    status: 0,
                    stdout: b"feat/ok\n".to_vec(),
                    stderr: String::new(),
                }),
            })
            .unwrap(),
            "feat/ok"
        );

        for empty_stdout in [b"".as_slice(), b"   \n".as_slice()] {
            let err = current_git_branch_with(&MockGit {
                res: Ok(CmdOutput {
                    status: 0,
                    stdout: empty_stdout.to_vec(),
                    stderr: String::new(),
                }),
            })
            .unwrap_err();
            assert_eq!(err.exit_code(), 3);
        }

        let detached = current_git_branch_with(&MockGit {
            res: Ok(CmdOutput {
                status: 1,
                stdout: Vec::new(),
                stderr: String::new(),
            }),
        })
        .unwrap_err();
        assert_eq!(detached.exit_code(), 3);

        let non1_empty = current_git_branch_with(&MockGit {
            res: Ok(CmdOutput {
                status: 128,
                stdout: Vec::new(),
                stderr: String::new(),
            }),
        })
        .unwrap_err();
        assert_eq!(
            non1_empty,
            AppError::Runtime("failed to resolve current git branch".to_string())
        );

        let non1_stderr = current_git_branch_with(&MockGit {
            res: Ok(CmdOutput {
                status: 128,
                stdout: Vec::new(),
                stderr: "fatal: not a git repository".to_string(),
            }),
        })
        .unwrap_err();
        assert_eq!(
            non1_stderr,
            AppError::Runtime("fatal: not a git repository".to_string())
        );

        let runner_err = current_git_branch_with(&MockGit {
            res: Err(AppError::Runtime("failed to execute git".to_string())),
        })
        .unwrap_err();
        assert_eq!(
            runner_err,
            AppError::Runtime("failed to execute git".to_string())
        );
    }
}
