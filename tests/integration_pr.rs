use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_vcs-brief")
}

#[test]
fn pr_usage_error_exits_without_gh() {
    for args in [
        vec!["42", "--max-bytes", "0"],
        vec!["--max-bytes", "0"],
        vec!["42", "--repo", ""],
        vec!["42", "--repo", "invalid"],
        vec!["42", "--repo", "/repo"],
        vec!["42", "--repo", "owner/"],
        vec!["42", "--repo", "a/b/c"],
        vec![""],
        vec!["0"],
        vec!["#0"],
        vec!["not-a-pr"],
        vec!["https://github.com/acme/widget/issues/42"],
        vec!["https://github.com/acme/widget/pull/42/unknown"],
        vec!["https://user@github.com/acme/widget/pull/42"],
    ] {
        let out = Command::new(bin())
            .arg("pr")
            .args(&args)
            .output()
            .expect("vcs-brief pr should run");
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {:?}", args);
    }
}

#[test]
fn pr_actions_job_id_ignores_owner_or_repo_prefix() {
    use std::sync::Mutex;
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct RecordingGh {
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl GhRunner for RecordingGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            if args.first() == Some(&"api") {
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{
                      "data": {
                        "repository": {
                          "pullRequest": {
                            "number": 10,
                            "url": "https://github.com/job/111/pull/10",
                            "title": "Prefix job url test",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/job-url",
                            "reviewDecision": null,
                            "reviews": {"nodes": []},
                            "reviewThreads": {"nodes": []},
                            "comments": {"nodes": []},
                            "commits": {"nodes": [{
                              "commit": {
                                "statusCheckRollup": {
                                  "contexts": {"nodes": [
                                    {
                                      "__typename": "CheckRun",
                                      "name": "prefixed-job",
                                      "conclusion": "FAILURE",
                                      "status": "COMPLETED",
                                      "detailsUrl": "https://github.com/job/111/actions/runs/456/job/789"
                                    },
                                    {
                                      "__typename": "CheckRun",
                                      "name": "prefixed-jobs",
                                      "conclusion": "FAILURE",
                                      "status": "COMPLETED",
                                      "detailsUrl": "https://github.com/acme/jobs/222/actions/runs/457/jobs/890"
                                    }
                                  ]}
                                }
                              }
                            }]}
                          }
                        }
                      }
                    }"#
                    .to_vec(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: b"failed line\n".to_vec(),
                stderr: String::new(),
            })
        }
    }

    let runner = RecordingGh {
        calls: Mutex::new(Vec::new()),
    };
    let args = PrArgs {
        reference: Some("https://github.com/job/111/pull/10".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let brief = collect_pr_brief(&args, &runner).unwrap();
    assert_eq!(brief.failed_checks.len(), 2);

    let calls = runner.calls.lock().unwrap();
    assert!(calls
        .iter()
        .any(|c| c.windows(2).any(|w| w == ["--hostname", "github.com"])));
    assert!(calls
        .iter()
        .any(|c| c.windows(2).any(|w| w == ["-R", "github.com/job/111"])));
    assert!(calls
        .iter()
        .any(|c| { c.windows(4).any(|w| w == ["view", "456", "--job", "789"]) }));
    assert!(calls
        .iter()
        .any(|c| { c.windows(4).any(|w| w == ["view", "457", "--job", "890"]) }));
}

#[test]
fn pr_rejects_malformed_repo_view_url_instead_of_defaulting_host() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct MalformedRepoUrlGh {
        url: &'static str,
    }

    impl GhRunner for MalformedRepoUrlGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            assert_eq!(args.first(), Some(&"repo"), "must fail before api call");
            Ok(CmdOutput {
                status: 0,
                stdout: format!(r#"{{"nameWithOwner":"acme/widget","url":"{}"}}"#, self.url)
                    .into_bytes(),
                stderr: String::new(),
            })
        }
    }

    let args = PrArgs {
        reference: Some("42".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };

    for bad_url in [
        "",
        "git@github.com:acme/widget.git",
        "https://",
        "https://user@github.com/acme/widget",
    ] {
        let runner = MalformedRepoUrlGh { url: bad_url };
        let err = collect_pr_brief(&args, &runner).unwrap_err();
        assert!(
            matches!(err, AppError::Runtime(_)),
            "expected Runtime error for repo url {bad_url:?}, got: {err}"
        );
    }
}

#[test]
fn pr_review_filtering_original_line_ghost_and_node_id_anchors() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct FixtureGh;
    impl GhRunner for FixtureGh {
        fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{
                  "data": {
                    "repository": {
                      "pullRequest": {
                        "number": 55,
                        "url": "https://github.com/acme/widget/pull/55",
                        "title": "Review filtering",
                        "state": "OPEN",
                        "isDraft": false,
                        "mergeable": "MERGEABLE",
                        "baseRefName": "master",
                        "headRefName": "feat/reviews",
                        "reviewDecision": "CHANGES_REQUESTED",
                        "reviews": {
                          "nodes": [
                            {"fullDatabaseId": "100", "id": "PRR_OLD", "author": {"login": "bob"}, "state": "COMMENTED", "body": "Older note"},
                            {"fullDatabaseId": "101", "id": "PRR_APP", "author": {"login": "dan"}, "state": "APPROVED", "body": "Earlier approval"},
                            {"fullDatabaseId": "102", "id": "PRR_CR", "author": null, "state": "CHANGES_REQUESTED", "body": "Fix bug"},
                            {"fullDatabaseId": "103", "id": "PRR_LAST", "author": {"login": "alice"}, "state": "COMMENTED", "body": "Latest non-empty"},
                            {"fullDatabaseId": "104", "id": "PRR_EMPTY", "author": {"login": "eve"}, "state": "APPROVED", "body": "   "}
                          ]
                        },
                        "reviewThreads": {
                          "nodes": [
                            {
                              "id": "RT_ORIG",
                              "path": "src/lib.rs",
                              "line": null,
                              "originalLine": 44,
                              "isResolved": true,
                              "isOutdated": true,
                              "comments": {
                                "nodes": [
                                  {"fullDatabaseId": "500", "id": "C_NODE_RES", "author": null, "body": "Deleted user"},
                                  {"fullDatabaseId": "501", "id": "C_NODE_RES2", "author": {"login": "alice"}, "body": "Follow-up"}
                                ]
                              }
                            }
                          ]
                        },
                        "comments": {"nodes": [{"author": null, "body": "Ghost issue comment"}]},
                        "commits": {"nodes": []}
                      }
                    }
                  }
                }"#
                .to_vec(),
                stderr: String::new(),
            })
        }
    }

    let base = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/55".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };

    let def_brief = collect_pr_brief(&base, &FixtureGh).unwrap();
    let review_ids: Vec<&str> = def_brief.reviews.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(review_ids, vec!["102", "103"]);
    assert_eq!(def_brief.reviews[0].author, "ghost");
    assert!(def_brief.threads.is_empty());

    let all_args = PrArgs {
        all_comments: true,
        ..base.clone()
    };
    let all_brief = collect_pr_brief(&all_args, &FixtureGh).unwrap();
    let all_ids: Vec<&str> = all_brief.reviews.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(all_ids, vec!["100", "101", "102", "103"]);
    assert_eq!(all_brief.issue_comments[0].author, "ghost");

    // Node-ID anchors for both #pullrequestreview-<node_id> and #discussion_r<node_id>
    let rev_anchor = PrArgs {
        reference: Some(
            "https://github.com/acme/widget/pull/55#pullrequestreview-PRR_OLD".to_string(),
        ),
        ..base.clone()
    };
    let rev_brief = collect_pr_brief(&rev_anchor, &FixtureGh).unwrap();
    assert_eq!(rev_brief.reviews[0].id, "100");

    let disc_anchor = PrArgs {
        reference: Some(
            "https://github.com/acme/widget/pull/55#discussion_rC_NODE_RES".to_string(),
        ),
        ..base
    };
    let disc_brief = collect_pr_brief(&disc_anchor, &FixtureGh).unwrap();
    assert_eq!(disc_brief.threads.len(), 1);
    assert_eq!(disc_brief.threads[0].line, Some(44));
    assert_eq!(disc_brief.threads[0].comments.len(), 2);
    assert_eq!(disc_brief.threads[0].comments[0].author, "ghost");
    assert_eq!(disc_brief.threads[0].comments[1].author, "alice");
}

#[test]
fn pr_check_classifications_actions_urls_graphql_errors_and_runner_err() {
    use std::sync::Mutex;
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner, LogStatus};
    use vcs_brief::git::CmdOutput;

    struct ChecksAndErrorsGh {
        mode: &'static str,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl GhRunner for ChecksAndErrorsGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            match (self.mode, args.first().copied()) {
                ("bad_repo_json", Some("repo")) => Ok(CmdOutput {
                    status: 0,
                    stdout: b"{not json".to_vec(),
                    stderr: String::new(),
                }),
                ("bad_pr_view_json", Some("pr")) => Ok(CmdOutput {
                    status: 0,
                    stdout: b"{not json".to_vec(),
                    stderr: String::new(),
                }),
                ("bad_graphql_json", Some("api")) => Ok(CmdOutput {
                    status: 0,
                    stdout: b"{not json".to_vec(),
                    stderr: String::new(),
                }),
                ("gql_errors", Some("api")) => Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":null,"errors":[{"message":"API rate limit exceeded"}]}"#
                        .to_vec(),
                    stderr: String::new(),
                }),
                ("null_pr", Some("api")) => Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":null}}}"#.to_vec(),
                    stderr: String::new(),
                }),
                ("mixed", Some("api")) => Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{
                      "data": {
                        "repository": {
                          "pullRequest": {
                            "number": 77,
                            "url": "https://github.com/acme/widget/pull/77",
                            "title": "Mixed checks",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/checks",
                            "reviewDecision": null,
                            "reviews": {"nodes": []},
                            "reviewThreads": {"nodes": []},
                            "comments": {"nodes": []},
                            "commits": {"nodes": [{
                              "commit": {
                                "statusCheckRollup": {
                                  "contexts": {"nodes": [
                                    {"__typename": "CheckRun", "name": "in-progress", "conclusion": null, "status": "IN_PROGRESS", "detailsUrl": null},
                                    {"__typename": "CheckRun", "name": "neutral-chk", "conclusion": "NEUTRAL", "status": "COMPLETED", "detailsUrl": null},
                                    {"__typename": "CheckRun", "name": "skipped-chk", "conclusion": "SKIPPED", "status": "COMPLETED", "detailsUrl": null},
                                    {"__typename": "StatusContext", "context": "sc/ok", "state": "SUCCESS", "targetUrl": null},
                                    {"__typename": "StatusContext", "context": "sc/pending", "state": "PENDING", "targetUrl": null},
                                    {"__typename": "StatusContext", "context": "sc/expected", "state": "EXPECTED", "targetUrl": null},
                                    {"__typename": "CheckRun", "name": "ext-null-concl", "conclusion": null, "status": "COMPLETED", "detailsUrl": "https://ci.example.com/builds/1"},
                                    {"__typename": "CheckRun", "name": "run-only", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/501"},
                                    {"__typename": "CheckRun", "name": "jobs-err", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/502/jobs/602"}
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
                ("mixed", Some("run")) => {
                    if args.contains(&"502") {
                        Err(AppError::Runtime("spawn gh failed".to_string()))
                    } else {
                        Ok(CmdOutput {
                            status: 0,
                            stdout: b"run-only failure line\n".to_vec(),
                            stderr: String::new(),
                        })
                    }
                }
                _ => Ok(CmdOutput {
                    status: 0,
                    stdout: Vec::new(),
                    stderr: String::new(),
                }),
            }
        }
    }

    let url_args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/77".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };

    let runner = ChecksAndErrorsGh {
        mode: "mixed",
        calls: Mutex::new(Vec::new()),
    };
    let brief = collect_pr_brief(&url_args, &runner).unwrap();
    assert_eq!(brief.checks_summary.passed, 3);
    assert_eq!(brief.checks_summary.pending, 3);
    assert_eq!(brief.checks_summary.failed, 3);

    let ext = brief
        .failed_checks
        .iter()
        .find(|c| c.name == "ext-null-concl")
        .unwrap();
    assert_eq!(ext.state, "FAILURE");
    assert_eq!(ext.log_status, LogStatus::ExternalNoLog);

    let run_only = brief
        .failed_checks
        .iter()
        .find(|c| c.name == "run-only")
        .unwrap();
    assert_eq!(run_only.log_status, LogStatus::Ok);
    assert_eq!(run_only.log_tail.as_deref(), Some("run-only failure line"));

    let jobs_err = brief
        .failed_checks
        .iter()
        .find(|c| c.name == "jobs-err")
        .unwrap();
    assert_eq!(jobs_err.log_status, LogStatus::Unavailable);
    assert!(brief
        .warnings
        .iter()
        .any(|w| w.contains("jobs-err") && w.contains("spawn gh failed")));

    let calls = runner.calls.lock().unwrap();
    let run_501 = calls
        .iter()
        .find(|c| c.first().map(String::as_str) == Some("run") && c.contains(&"501".to_string()))
        .unwrap();
    assert!(
        !run_501.contains(&"--job".to_string()),
        "run-only URL should not pass --job: {run_501:?}"
    );
    let run_502 = calls
        .iter()
        .find(|c| c.first().map(String::as_str) == Some("run") && c.contains(&"502".to_string()))
        .unwrap();
    assert!(run_502.windows(2).any(|w| w == ["--job", "602"]));

    // GraphQL HTTP 200 errors[], pullRequest: null, and malformed JSON error paths
    let gql_err_runner = ChecksAndErrorsGh {
        mode: "gql_errors",
        calls: Mutex::new(Vec::new()),
    };
    assert!(matches!(
        collect_pr_brief(&url_args, &gql_err_runner),
        Err(AppError::Runtime(_))
    ));

    let null_pr_runner = ChecksAndErrorsGh {
        mode: "null_pr",
        calls: Mutex::new(Vec::new()),
    };
    assert!(matches!(
        collect_pr_brief(&url_args, &null_pr_runner),
        Err(AppError::NotFound(_))
    ));

    let bad_gql_runner = ChecksAndErrorsGh {
        mode: "bad_graphql_json",
        calls: Mutex::new(Vec::new()),
    };
    assert!(matches!(
        collect_pr_brief(&url_args, &bad_gql_runner),
        Err(AppError::Runtime(_))
    ));

    let num_args = PrArgs {
        reference: Some("77".to_string()),
        ..url_args.clone()
    };
    let bad_repo_runner = ChecksAndErrorsGh {
        mode: "bad_repo_json",
        calls: Mutex::new(Vec::new()),
    };
    assert!(matches!(
        collect_pr_brief(&num_args, &bad_repo_runner),
        Err(AppError::Runtime(_))
    ));

    let cur_args = PrArgs {
        reference: None,
        ..url_args
    };
    let bad_pr_view_runner = ChecksAndErrorsGh {
        mode: "bad_pr_view_json",
        calls: Mutex::new(Vec::new()),
    };
    assert!(matches!(
        collect_pr_brief(&cur_args, &bad_pr_view_runner),
        Err(AppError::Runtime(_))
    ));
}

#[cfg(unix)]
mod unix_stub_tests {
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output};

    use serde_json::Value;
    use tempfile::TempDir;

    use super::bin;

    fn install_gh_stub(dir: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("gh");
        let script = r#"#!/bin/bash
set -euo pipefail
MODE="${GH_STUB_MODE:-ok}"
LOG_FILE="${GH_STUB_LOG:-}"
if [ -n "$LOG_FILE" ]; then
  printf 'GH_HOST=%s ARGS=%s\n' "${GH_HOST:-}" "$*" >> "$LOG_FILE"
fi

cmd="${1:-}"
sub="${2:-}"

case "$MODE" in
  auth_fail)
    echo "error: authentication required (not logged in)" >&2
    exit 1
    ;;
  no_pr)
    echo "no pull requests found for branch \"feat/none\"" >&2
    exit 1
    ;;
  not_found)
    if [ "$cmd/$sub" != "repo/view" ]; then
      echo "GraphQL: Could not resolve to a PullRequest with the number of 999." >&2
      exit 1
    fi
    ;;
esac
case "$cmd/$sub" in
  repo/view)
    if [ "$MODE" = "ghe_repo" ]; then
      echo '{"nameWithOwner":"acme/widget","url":"https://ghe.example.com/acme/widget"}'
    else
      echo '{"nameWithOwner":"acme/widget","url":"https://github.com/acme/widget"}'
    fi
    ;;
  pr/view)
    case " $* " in
      *" -R "*)
        if [ "${3:-}" = "--json" ] || [ "${3:-}" = "-R" ] || [ -z "${3:-}" ]; then
          echo "argument required when using the --repo flag" >&2
          exit 1
        fi
        ;;
    esac
    echo '{"number":42,"url":"https://github.com/acme/widget/pull/42"}'
    ;;
  api/graphql)
    if [ "$MODE" = "empty_nodes" ]; then
      cat <<'JSON'
{
  "data": {
    "repository": {
      "pullRequest": {
        "number": 42,
        "url": "https://github.com/acme/widget/pull/42",
        "title": "Empty connection nodes",
        "state": "OPEN",
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "baseRefName": "master",
        "headRefName": "feat/empty",
        "reviewDecision": null,
        "reviews": {},
        "reviewThreads": {},
        "comments": {},
        "commits": {}
      }
    }
  }
}
JSON
    elif [ "$MODE" = "rich" ]; then
      cat <<'JSON'
{
  "data": {
    "repository": {
      "pullRequest": {
        "number": 42,
        "url": "https://github.com/acme/widget/pull/42",
        "title": "Rich PR fixture",
        "state": "OPEN",
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "baseRefName": "master",
        "headRefName": "feat/rich",
        "reviewDecision": "REVIEW_REQUIRED",
        "reviews": {
          "nodes": [
            {"fullDatabaseId": "8001", "id": "PRR_1", "author": {"login": "bob"}, "state": "COMMENTED", "body": "Old comment"}
          ]
        },
        "reviewThreads": {
          "nodes": [
            {
              "id": "RT_1",
              "path": "src/a.rs",
              "line": 10,
              "originalLine": 10,
              "isResolved": false,
              "isOutdated": false,
              "comments": {"nodes": [{"fullDatabaseId": "7010", "id": "C_7010", "author": {"login": "alice"}, "body": "First thread"}]}
            },
            {
              "id": "RT_2",
              "path": "src/b.rs",
              "line": 20,
              "originalLine": 20,
              "isResolved": false,
              "isOutdated": false,
              "comments": {"nodes": [{"fullDatabaseId": "7011", "id": "C_7011", "author": {"login": "bob"}, "body": "Second thread"}]}
            },
            {
              "id": "RT_3",
              "path": "src/c.rs",
              "line": 30,
              "originalLine": 30,
              "isResolved": false,
              "isOutdated": false,
              "comments": {"nodes": [{"fullDatabaseId": "7012", "id": "C_7012", "author": {"login": "carol"}, "body": "Third focused thread"}]}
            }
          ]
        },
        "comments": {
          "nodes": [
            {"author": {"login": "bot1"}, "body": "Comment 1"},
            {"author": {"login": "bot2"}, "body": "Comment 2"},
            {"author": {"login": "bot3"}, "body": "Comment 3"}
          ]
        },
        "commits": {
          "nodes": [{
            "commit": {
              "statusCheckRollup": {
                "contexts": {
                  "nodes": [
                    {"__typename": "CheckRun", "name": "in-progress-job", "conclusion": null, "status": "IN_PROGRESS", "detailsUrl": "https://github.com/acme/widget/actions/runs/200/job/300"},
                    {"__typename": "StatusContext", "context": "ci/pending", "state": "PENDING", "targetUrl": "https://ci.example.com/1"},
                    {"__typename": "StatusContext", "context": "ci/expected", "state": "EXPECTED", "targetUrl": "https://ci.example.com/2"},
                    {"__typename": "CheckRun", "name": "job-one", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/301/job/401"},
                    {"__typename": "CheckRun", "name": "job-two", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/302/job/402"}
                  ]
                }
              }
            }
          }]
        }
      }
    }
  }
}
JSON
    else
      cat <<'JSON'
{
  "data": {
    "repository": {
      "pullRequest": {
        "number": 42,
        "url": "https://github.com/acme/widget/pull/42",
        "title": "Add deterministic budgeter",
        "state": "OPEN",
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "baseRefName": "master",
        "headRefName": "feat/budget",
        "reviewDecision": "CHANGES_REQUESTED",
        "reviews": {
          "nodes": [
            {
              "fullDatabaseId": "8001",
              "id": "PRR_1",
              "author": {"login": "bob"},
              "state": "COMMENTED",
              "body": "Earlier note"
            },
            {
              "fullDatabaseId": "9001",
              "id": "PRR_2",
              "author": {"login": "alice"},
              "state": "CHANGES_REQUESTED",
              "body": "Please cap stdout below 3600 bytes"
            }
          ]
        },
        "reviewThreads": {
          "nodes": [
            {
              "id": "RT_resolved",
              "path": "src/old.rs",
              "line": 12,
              "originalLine": 12,
              "isResolved": true,
              "isOutdated": false,
              "comments": {
                "nodes": [
                  {"fullDatabaseId": "7002", "id": "C_7002", "author": {"login": "carol"}, "body": "Resolved but anchored"}
                ]
              }
            },
            {
              "id": "RT_open",
              "path": "src/format.rs",
              "line": 88,
              "originalLine": 88,
              "isResolved": false,
              "isOutdated": false,
              "comments": {
                "nodes": [
                  {"fullDatabaseId": "7003", "id": "C_7003", "author": {"login": "alice"}, "body": "Handle multibyte UTF-8 boundary"}
                ]
              }
            }
          ]
        },
        "comments": {
          "nodes": [
            {"author": {"login": "bot"}, "body": "Preview deployed"}
          ]
        },
        "commits": {
          "nodes": [
            {
              "commit": {
                "statusCheckRollup": {
                  "contexts": {
                    "nodes": [
                      {
                        "__typename": "CheckRun",
                        "name": "fmt-and-clippy",
                        "conclusion": "SUCCESS",
                        "status": "COMPLETED",
                        "detailsUrl": "https://github.com/acme/widget/actions/runs/100/job/200"
                      },
                      {
                        "__typename": "CheckRun",
                        "name": "cargo-test",
                        "conclusion": "FAILURE",
                        "status": "COMPLETED",
                        "detailsUrl": "https://github.com/acme/widget/actions/runs/101/job/201"
                      },
                      {
                        "__typename": "CheckRun",
                        "name": "expired-ci",
                        "conclusion": "FAILURE",
                        "status": "COMPLETED",
                        "detailsUrl": "https://github.com/acme/widget/actions/runs/102/job/202"
                      },
                      {
                        "__typename": "StatusContext",
                        "context": "vercel/deploy",
                        "state": "FAILURE",
                        "targetUrl": "https://vercel.com/acme/widget/deploy/123"
                      }
                    ]
                  }
                }
              }
            }
          ]
        }
      }
    }
  }
}
JSON
    fi
    ;;
  run/view)
    run_id="$3"
    if [ "$run_id" = "102" ]; then
      echo "HTTP 410: log expired" >&2
      exit 1
    fi
    if [ "$run_id" = "301" ] || [ "$run_id" = "302" ]; then
      for i in $(seq 1 12); do
        printf 'short line %02d for run %s\n' "$i" "$run_id"
      done
      exit 0
    fi
    for i in $(seq 1 5000); do
      printf '\033[31mline %04d\033[0m: progress 10%%\rline %04d: failure detail on test_%04d\n' "$i" "$i" "$i"
    done
    ;;
  *)
    echo "unexpected gh args: $*" >&2
    exit 1
    ;;
esac
"#;
        fs::write(&p, script).unwrap();
        let mut perms = fs::metadata(&p).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&p, perms).unwrap();
    }

    fn run_pr(stub_dir: &Path, args: &[&str], mode: &str, log_file: Option<&Path>) -> Output {
        run_pr_env(stub_dir, args, mode, log_file, &[])
    }

    fn run_pr_env(
        stub_dir: &Path,
        args: &[&str],
        mode: &str,
        log_file: Option<&Path>,
        envs: &[(&str, &str)],
    ) -> Output {
        run_pr_cwd(stub_dir, None, args, mode, log_file, envs)
    }

    fn run_pr_cwd(
        stub_dir: &Path,
        cwd: Option<&Path>,
        args: &[&str],
        mode: &str,
        log_file: Option<&Path>,
        envs: &[(&str, &str)],
    ) -> Output {
        let mut cmd = Command::new(bin());
        let base_path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        let path_env = format!("{}:{base_path}", stub_dir.display());
        cmd.arg("pr")
            .args(args)
            .env("PATH", path_env)
            .env("GH_STUB_MODE", mode);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        if let Some(lf) = log_file {
            cmd.env("GH_STUB_LOG", lf);
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("vcs-brief pr should run")
    }

    #[test]
    fn pr_numeric_current_branch_filtering_degradation_and_budget() {
        let stub = TempDir::new().unwrap();
        install_gh_stub(stub.path());
        let log_file = stub.path().join("calls.log");

        // Numeric PR default unresolved filtering + mixed checks + budget <= 3600 B
        let out = run_pr(stub.path(), &["42"], "ok", Some(&log_file));
        assert_eq!(out.status.code(), Some(0));
        assert!(
            out.stdout.len() <= 3600,
            "PR brief exceeded 3600 bytes: {}",
            out.stdout.len()
        );
        let txt = String::from_utf8_lossy(&out.stdout);
        assert!(txt.contains("acme/widget#42"));
        assert!(txt.contains("src/format.rs:88"));
        assert!(!txt.contains("src/old.rs:12"));
        assert!(txt.contains("warning: unavailable Actions log for expired-ci"));
        assert!(txt.contains("external-no-log"));
        assert!(txt.contains("[truncated: +"));

        // Tight --max-bytes where log slice_budget < 52 still preserves line newline & marker
        let full_txt = String::from_utf8_lossy(&out.stdout);
        let hdr_pos = full_txt.find("  - cargo-test").unwrap();
        let tight_budget = hdr_pos + 140;
        let tight_out = run_pr(
            stub.path(),
            &["42", "--max-bytes", &tight_budget.to_string()],
            "ok",
            None,
        );
        assert_eq!(tight_out.status.code(), Some(0));
        assert!(tight_out.stdout.len() <= tight_budget);
        let tight_txt = String::from_utf8_lossy(&tight_out.stdout);
        assert!(tight_txt.contains("[truncated: +"), "got:\n{tight_txt}");
        assert!(tight_txt.ends_with('\n'), "got:\n{tight_txt}");

        // JSON schema + exact checks + ANSI/CR stripped log tail
        let json_out = run_pr(stub.path(), &["--json"], "ok", Some(&log_file));
        assert_eq!(json_out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&json_out.stdout).unwrap();
        assert_eq!(j["host"], "github.com");
        assert_eq!(j["repo"], "acme/widget");
        assert_eq!(j["number"], 42);
        assert_eq!(j["checks_summary"]["passed"], 1);
        assert_eq!(j["checks_summary"]["failed"], 3);
        assert_eq!(j["omitted"]["resolved_threads"], 1);
        assert_eq!(j["omitted"]["issue_comments"], 1);
        assert_eq!(j["threads"].as_array().unwrap().len(), 1);
        assert_eq!(j["warnings"].as_array().unwrap().len(), 1);
        assert_eq!(j["reviews"].as_array().unwrap().len(), 1);
        assert_eq!(j["reviews"][0]["id"], "9001");
        assert_eq!(j["reviews"][0]["state"], "CHANGES_REQUESTED");

        let failed = j["failed_checks"].as_array().unwrap();
        let actions = failed.iter().find(|c| c["name"] == "cargo-test").unwrap();
        assert_eq!(actions["log_status"], "ok");
        assert_eq!(actions["log_truncated"], true);
        let tail = actions["log_tail"].as_str().unwrap();
        assert!(!tail.contains('\x1b'));
        assert!(!tail.contains("progress 10%"));
        assert!(tail.contains("line 5000: failure detail on test_5000"));
        assert_eq!(tail.lines().count(), 40);

        let expired = failed.iter().find(|c| c["name"] == "expired-ci").unwrap();
        assert_eq!(expired["log_status"], "unavailable");
        let ext = failed
            .iter()
            .find(|c| c["name"] == "vercel/deploy")
            .unwrap();
        assert_eq!(ext["log_status"], "external-no-log");
        assert_eq!(
            ext["details_url"],
            "https://vercel.com/acme/widget/deploy/123"
        );

        // --all-comments includes resolved threads + general issue comments + older non-empty reviews
        let all_out = run_pr(stub.path(), &["42", "--all-comments", "--json"], "ok", None);
        assert_eq!(all_out.status.code(), Some(0));
        let all_j: Value = serde_json::from_slice(&all_out.stdout).unwrap();
        assert_eq!(all_j["threads"].as_array().unwrap().len(), 2);
        assert_eq!(all_j["issue_comments"].as_array().unwrap().len(), 1);
        assert_eq!(all_j["omitted"]["resolved_threads"], 0);
        assert_eq!(all_j["reviews"].as_array().unwrap().len(), 2);

        let calls = fs::read_to_string(&log_file).unwrap();
        assert!(
            calls.contains("ARGS=repo view --json nameWithOwner,url"),
            "missing repo view in calls.log:\n{calls}"
        );
        assert!(
            calls.contains("ARGS=pr view --json number,url"),
            "missing pr view in calls.log:\n{calls}"
        );
        assert!(
            calls.contains("run view 101 --job 201 --log-failed -R github.com/acme/widget"),
            "missing --job 201 run view in calls.log:\n{calls}"
        );
        assert!(
            calls.contains("GH_HOST=github.com") && calls.contains("--hostname github.com"),
            "missing explicit github.com host override in calls.log:\n{calls}"
        );
    }

    #[test]
    fn pr_ghe_url_anchors_and_exit_codes() {
        let stub = TempDir::new().unwrap();
        install_gh_stub(stub.path());
        let log_file = stub.path().join("calls.log");

        // GHE URL with #discussion_r7002 pins resolved thread 7002 first and forwards GHE host
        let disc_out = run_pr(
            stub.path(),
            &[
                "https://ghe.example.com/acme/widget/pull/42/files#discussion_r7002",
                "--json",
            ],
            "ok",
            Some(&log_file),
        );
        assert_eq!(disc_out.status.code(), Some(0));
        let disc_j: Value = serde_json::from_slice(&disc_out.stdout).unwrap();
        assert_eq!(disc_j["host"], "ghe.example.com");
        assert_eq!(disc_j["focus_anchor"], "discussion_r7002");
        assert_eq!(disc_j["threads"][0]["id"], "RT_resolved");

        let calls = fs::read_to_string(&log_file).unwrap();
        assert!(calls.contains("GH_HOST=ghe.example.com"));
        assert!(calls.contains("--hostname ghe.example.com"));

        // #pullrequestreview-8001 pins review 8001 first
        let rev_out = run_pr(
            stub.path(),
            &[
                "https://github.com/acme/widget/pull/42#pullrequestreview-8001",
                "--json",
            ],
            "ok",
            None,
        );
        assert_eq!(rev_out.status.code(), Some(0));
        let rev_j: Value = serde_json::from_slice(&rev_out.stdout).unwrap();
        assert_eq!(rev_j["focus_anchor"], "pullrequestreview-8001");
        assert_eq!(rev_j["reviews"][0]["id"], "8001");

        // Exit 1: auth/API error
        let auth_err = run_pr(stub.path(), &["42"], "auth_fail", None);
        assert_eq!(auth_err.status.code(), Some(1));

        // Exit 2: malformed URL / non-PR URL / bad --repo
        let bad_url = run_pr(
            stub.path(),
            &["https://github.com/acme/widget/issues/42"],
            "ok",
            None,
        );
        assert_eq!(bad_url.status.code(), Some(2));
        let bad_ref = run_pr(stub.path(), &["not-a-pr"], "ok", None);
        assert_eq!(bad_ref.status.code(), Some(2));
        let bad_repo = run_pr(stub.path(), &["42", "--repo", "invalid"], "ok", None);
        assert_eq!(bad_repo.status.code(), Some(2));

        // Exit 3: target PR missing or current branch has no PR
        let missing_pr = run_pr(stub.path(), &["999"], "not_found", None);
        assert_eq!(missing_pr.status.code(), Some(3));
        let no_branch_pr = run_pr(stub.path(), &[], "no_pr", None);
        assert_eq!(no_branch_pr.status.code(), Some(3));
    }

    #[test]
    fn pr_gql_connections_default_omitted_nodes_to_empty() {
        let stub = TempDir::new().unwrap();
        install_gh_stub(stub.path());
        let out = run_pr(stub.path(), &["42", "--json"], "empty_nodes", None);
        assert_eq!(out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["reviews"].as_array().unwrap().len(), 0);
        assert_eq!(j["threads"].as_array().unwrap().len(), 0);
        assert_eq!(j["issue_comments"].as_array().unwrap().len(), 0);
        assert_eq!(j["checks_summary"]["passed"], 0);
        assert_eq!(j["checks_summary"]["failed"], 0);
        assert_eq!(j["checks_summary"]["pending"], 0);
    }

    #[test]
    fn pr_explicit_github_url_overrides_inherited_gh_host_and_repo_flag_inherits_gh_host() {
        let stub = TempDir::new().unwrap();
        install_gh_stub(stub.path());
        let log_file = stub.path().join("calls.log");

        // Pre-set GH_HOST=ghe.example.com, target explicit github.com URL
        let out = run_pr_env(
            stub.path(),
            &["https://github.com/acme/widget/pull/42", "--json"],
            "ok",
            Some(&log_file),
            &[("GH_HOST", "ghe.example.com")],
        );
        assert_eq!(out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["host"], "github.com");

        let calls = fs::read_to_string(&log_file).unwrap();
        assert!(calls.contains("GH_HOST=github.com"), "got:\n{calls}");
        assert!(calls.contains("--hostname github.com"), "got:\n{calls}");
        assert!(calls.contains("-R github.com/acme/widget"), "got:\n{calls}");
        assert!(
            !calls.contains("GH_HOST=ghe.example.com"),
            "inherited GH_HOST leaked:\n{calls}"
        );

        // --repo OWNER/REPO with GH_HOST=ghe.example.com routes to ghe.example.com
        let repo_log = stub.path().join("repo_calls.log");
        let repo_out = run_pr_env(
            stub.path(),
            &["42", "--repo", "acme/widget", "--json"],
            "ok",
            Some(&repo_log),
            &[("GH_HOST", "ghe.example.com")],
        );
        assert_eq!(repo_out.status.code(), Some(0));
        let repo_j: Value = serde_json::from_slice(&repo_out.stdout).unwrap();
        assert_eq!(repo_j["host"], "ghe.example.com");
        let repo_calls = fs::read_to_string(&repo_log).unwrap();
        assert!(
            repo_calls.contains("GH_HOST=ghe.example.com"),
            "got:\n{repo_calls}"
        );
        assert!(
            repo_calls.contains("--hostname ghe.example.com"),
            "got:\n{repo_calls}"
        );
        assert!(
            repo_calls.contains("-R ghe.example.com/acme/widget"),
            "got:\n{repo_calls}"
        );
    }

    #[test]
    fn pr_cli_flags_repo_resolution_refs_pending_checks_and_budget_splitting() {
        let stub = TempDir::new().unwrap();
        install_gh_stub(stub.path());
        let log_file = stub.path().join("calls.log");

        // 1. Valid numeric PR with --repo OWNER/REPO skips gh repo view
        let num_repo = run_pr(
            stub.path(),
            &["42", "--repo", "acme/widget", "--json"],
            "ok",
            Some(&log_file),
        );
        assert_eq!(num_repo.status.code(), Some(0));
        let calls_num = fs::read_to_string(&log_file).unwrap();
        assert!(!calls_num.contains("ARGS=repo view"));

        // 2. Current-branch fallback with --repo OWNER/REPO passes current branch positionally
        let repo_dir = TempDir::new().unwrap();
        let run_git = |args: &[&str]| {
            let o = Command::new("git")
                .args(args)
                .current_dir(repo_dir.path())
                .env("GIT_AUTHOR_NAME", "Tester")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "Tester")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .unwrap();
            assert!(o.status.success());
        };
        run_git(&["init", "-b", "feat/budget"]);
        fs::write(repo_dir.path().join("f.txt"), "hi\n").unwrap();
        run_git(&["add", "f.txt"]);
        run_git(&["commit", "-m", "init"]);

        let branch_log = stub.path().join("branch_calls.log");
        let cur_repo = run_pr_cwd(
            stub.path(),
            Some(repo_dir.path()),
            &["--repo", "acme/widget", "--json"],
            "ok",
            Some(&branch_log),
            &[],
        );
        assert_eq!(
            cur_repo.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&cur_repo.stderr)
        );
        let bcalls = fs::read_to_string(&branch_log).unwrap();
        assert!(
            bcalls.contains("ARGS=pr view feat/budget --json number,url -R acme/widget"),
            "got:\n{bcalls}"
        );

        // Detached HEAD with --repo returns exit 3 (NotFound)
        run_git(&["checkout", "--detach", "HEAD"]);
        let det_repo = run_pr_cwd(
            stub.path(),
            Some(repo_dir.path()),
            &["--repo", "acme/widget"],
            "ok",
            None,
            &[],
        );
        assert_eq!(det_repo.status.code(), Some(3));

        // 3. Ref & URL variants: #42, /checks, /commits, ?w=1, #issuecomment-1, GHE from gh repo view
        for url in [
            "#42",
            "https://github.com/acme/widget/pull/42/checks?w=1",
            "https://github.com/acme/widget/pull/42/commits#issuecomment-99",
        ] {
            let out = run_pr(stub.path(), &[url, "--json"], "ok", None);
            assert_eq!(out.status.code(), Some(0), "failed for {url}");
            let j: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(j["number"], 42);
            assert!(j["focus_anchor"].is_null());
        }

        let ghe_repo = run_pr(stub.path(), &["42", "--json"], "ghe_repo", None);
        assert_eq!(ghe_repo.status.code(), Some(0));
        let ghe_j: Value = serde_json::from_slice(&ghe_repo.stdout).unwrap();
        assert_eq!(ghe_j["host"], "ghe.example.com");

        // 4. --max-comments 1 prioritizes focused thread ahead of cap and reports omitted counts
        let capped_comments = run_pr(
            stub.path(),
            &[
                "https://github.com/acme/widget/pull/42#discussion_r7012",
                "--all-comments",
                "--max-comments",
                "1",
                "--json",
            ],
            "rich",
            None,
        );
        assert_eq!(capped_comments.status.code(), Some(0));
        let cj: Value = serde_json::from_slice(&capped_comments.stdout).unwrap();
        assert_eq!(cj["threads"].as_array().unwrap().len(), 1);
        assert_eq!(cj["threads"][0]["id"], "RT_3");
        assert_eq!(cj["omitted"]["threads"], 2);
        assert_eq!(cj["issue_comments"].as_array().unwrap().len(), 1);
        assert_eq!(cj["omitted"]["issue_comments"], 2);
        assert_eq!(cj["truncated"], true);

        // Pending checks (CheckRun IN_PROGRESS + StatusContext PENDING/EXPECTED)
        assert_eq!(cj["checks_summary"]["pending"], 3);
        assert_eq!(cj["checks_summary"]["failed"], 2);

        // Short logs (< 40 lines) are not marked truncated
        let j1 = cj["failed_checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "job-one")
            .unwrap();
        assert_eq!(j1["log_truncated"], false);
        assert_eq!(j1["log_tail"].as_str().unwrap().lines().count(), 12);

        // 5. --tail-lines 5 and --tail-lines 0
        let tail5 = run_pr(
            stub.path(),
            &["42", "--tail-lines", "5", "--json"],
            "rich",
            None,
        );
        assert_eq!(tail5.status.code(), Some(0));
        let t5j: Value = serde_json::from_slice(&tail5.stdout).unwrap();
        let t5_chk = &t5j["failed_checks"][0];
        assert_eq!(t5_chk["log_truncated"], true);
        assert_eq!(t5_chk["log_tail"].as_str().unwrap().lines().count(), 5);

        let tail0 = run_pr(
            stub.path(),
            &["42", "--tail-lines", "0", "--json"],
            "rich",
            None,
        );
        assert_eq!(tail0.status.code(), Some(0));
        let t0j: Value = serde_json::from_slice(&tail0.stdout).unwrap();
        let t0_chk = &t0j["failed_checks"][0];
        assert_eq!(t0_chk["log_truncated"], true);
        assert_eq!(t0_chk["log_tail"], "");

        // 6. Plain-text multi-check per_job_budget splitting and --max-bytes truncation
        let multi_txt = run_pr(stub.path(), &["42", "--max-bytes", "900"], "rich", None);
        assert_eq!(multi_txt.status.code(), Some(0));
        assert!(multi_txt.stdout.len() <= 900);
        let mtxt = String::from_utf8_lossy(&multi_txt.stdout);
        assert!(mtxt.contains("job-one"));
        assert!(mtxt.contains("job-two"));
        assert!(mtxt.contains("[truncated: +"), "got:\n{mtxt}");
    }
}

#[test]
fn pr_plain_text_renders_draft_focus_threads_issue_comments_and_utf8_overflows() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::format::format_pr_text;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct RichTextGh;
    impl GhRunner for RichTextGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            if args.first() == Some(&"api") {
                let reviews: Vec<String> = (0..8)
                    .map(|i| {
                        format!(
                            r#"{{"fullDatabaseId":"{}","id":"R{i}","author":{{"login":"rev{i}"}},"state":"CHANGES_REQUESTED","body":"评审内容 {i} {}"}}"#,
                            100 + i,
                            "汉".repeat(35)
                        )
                    })
                    .collect();
                let threads: Vec<String> = (0..6)
                    .map(|i| {
                        format!(
                            r#"{{"id":"T{i}","path":"src/文件_{i}.rs","line":null,"originalLine":null,"isResolved":false,"isOutdated":true,"comments":{{"nodes":[{{"fullDatabaseId":"{}","id":"C{i}","author":{{"login":"alice"}},"body":"问题说明 {i}"}},{{"fullDatabaseId":"{}","id":"C{i}b","author":{{"login":"bob"}},"body":"回复"}}]}}}}"#,
                            200 + i,
                            300 + i
                        )
                    })
                    .collect();
                let issue_comments: Vec<String> = (0..6)
                    .map(|i| {
                        format!(
                            r#"{{"author":{{"login":"ic{i}"}},"body":"通用讨论 {i} {}"}}"#,
                            "文".repeat(35)
                        )
                    })
                    .collect();
                let json = format!(
                    r#"{{
                      "data": {{
                        "repository": {{
                          "pullRequest": {{
                            "number": 88,
                            "url": "https://github.com/acme/widget/pull/88",
                            "title": "Draft UTF-8 PR 测试",
                            "state": "OPEN",
                            "isDraft": true,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/utf8",
                            "reviewDecision": "CHANGES_REQUESTED",
                            "reviews": {{"nodes": [{}]}},
                            "reviewThreads": {{"nodes": [{}]}},
                            "comments": {{"nodes": [{}]}},
                            "commits": {{"nodes": [{{"commit":{{"statusCheckRollup":{{"contexts":{{"nodes":[
                              {{"__typename":"CheckRun","name":"check-a","conclusion":"FAILURE","status":"COMPLETED","detailsUrl":"https://github.com/acme/widget/actions/runs/701/job/801"}},
                              {{"__typename":"CheckRun","name":"check-b","conclusion":"FAILURE","status":"COMPLETED","detailsUrl":"https://github.com/acme/widget/actions/runs/702/job/802"}}
                            ]}}}}}}}}]}}
                          }}
                        }}
                      }}
                    }}"#,
                    reviews.join(","),
                    threads.join(","),
                    issue_comments.join(",")
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: json.into_bytes(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: b"short log tail line\n".to_vec(),
                stderr: String::new(),
            })
        }
    }

    let args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/88#discussion_r200".to_string()),
        repo: None,
        all_comments: true,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: false,
    };
    let brief = collect_pr_brief(&args, &RichTextGh).unwrap();
    let full = format_pr_text(&brief, 3600);
    assert!(full.len() <= 3600);
    assert!(full.contains("[DRAFT]"));
    assert!(full.contains("focus: #discussion_r200"));
    assert!(full.contains("src/文件_0.rs — @alice: 问题说明 0 (+1 replies)"));
    assert!(full.contains("issue-comments:"));
    assert!(full.contains("failed-checks:"));

    // Sweep tight budgets across reviews, threads, issue_comments, and failed_checks
    for budget in [120usize, 320, 650, 1200, 2200] {
        let out = format_pr_text(&brief, budget);
        assert!(out.len() <= budget);
        assert!(std::str::from_utf8(out.as_bytes()).is_ok());
        assert!(out.contains("[truncated: +"), "budget {budget} got:\n{out}");
    }
}

#[test]
fn pr_paginates_graphql_connections_and_reports_unfetched_truncation() {
    use std::sync::Mutex;
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct PaginatedGh {
        stop_early: bool,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl GhRunner for PaginatedGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            let has_kv = |flag: &str, expected: &str| {
                args.windows(2).any(|w| w[0] == flag && w[1] == expected)
            };
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            if query.contains("reviews(first: 100)") && query.contains("reviewThreads(first: 100)")
            {
                assert!(query.contains("pageInfo { hasNextPage endCursor }"));
                assert!(query.contains("totalCount"));
                assert!(query.contains("checkRunCount"));
                assert!(has_kv("-f", "owner=acme") && has_kv("-f", "repo=widget"));
                assert!(has_kv("-F", "number=91"));
                let (rev_cur, thr_cur, tc_cur, com_cur, ctx_cur) = if self.stop_early {
                    ("null", "null", "null", "null", "null")
                } else {
                    (
                        "\"rev-c1\"",
                        "\"thr-c1\"",
                        "\"tc-c1\"",
                        "\"com-c1\"",
                        "\"ctx-c1\"",
                    )
                };
                let json = format!(
                    r#"{{
                      "data": {{
                        "repository": {{
                          "pullRequest": {{
                            "number": 91,
                            "url": "https://github.com/acme/widget/pull/91",
                            "title": "Paginated PR",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/paginate",
                            "reviewDecision": null,
                            "reviews": {{
                              "totalCount": 2,
                              "pageInfo": {{"hasNextPage": true, "endCursor": {rev_cur}}},
                              "nodes": [{{"fullDatabaseId": "1", "id": "R1", "author": {{"login": "alice"}}, "state": "COMMENTED", "body": "Page 1"}}]
                            }},
                            "reviewThreads": {{
                              "totalCount": 2,
                              "pageInfo": {{"hasNextPage": true, "endCursor": {thr_cur}}},
                              "nodes": [{{
                                "id": "T1",
                                "path": "src/a.rs",
                                "line": 1,
                                "originalLine": 1,
                                "isResolved": false,
                                "isOutdated": false,
                                "comments": {{
                                  "totalCount": 2,
                                  "pageInfo": {{"hasNextPage": true, "endCursor": {tc_cur}}},
                                  "nodes": [{{"fullDatabaseId": "10", "id": "C1", "author": {{"login": "alice"}}, "body": "Thread page 1"}}]
                                }}
                              }}]
                            }},
                            "comments": {{
                              "totalCount": 2,
                              "pageInfo": {{"hasNextPage": true, "endCursor": {com_cur}}},
                              "nodes": [{{"author": {{"login": "bot"}}, "body": "Issue page 1"}}]
                            }},
                            "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {{
                              "contexts": {{
                                "checkRunCount": 2,
                                "statusContextCount": 0,
                                "pageInfo": {{"hasNextPage": true, "endCursor": {ctx_cur}}},
                                "nodes": [{{"__typename": "CheckRun", "name": "ok-1", "conclusion": "SUCCESS", "status": "COMPLETED", "detailsUrl": null}}]
                              }}
                            }}}}}}]}}
                          }}
                        }}
                      }}
                    }}"#
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: json.into_bytes(),
                    stderr: String::new(),
                });
            }
            if query.contains("reviews(first: 100, after: $cursor)") {
                assert!(
                    has_kv("-f", "cursor=rev-c1"),
                    "bad reviews cursor: {args:?}"
                );
                assert!(
                    has_kv("-f", "owner=acme")
                        && has_kv("-f", "repo=widget")
                        && has_kv("-F", "number=91")
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":{"reviews":{"totalCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"fullDatabaseId":"2","id":"R2","author":{"login":"bob"},"state":"CHANGES_REQUESTED","body":"Page 2 review"}]}}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            if query.contains("reviewThreads(first: 100, after: $cursor)") {
                assert!(
                    has_kv("-f", "cursor=thr-c1"),
                    "bad threads cursor: {args:?}"
                );
                assert!(
                    has_kv("-f", "owner=acme")
                        && has_kv("-f", "repo=widget")
                        && has_kv("-F", "number=91")
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"totalCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"T2","path":"src/b.rs","line":2,"originalLine":2,"isResolved":false,"isOutdated":false,"comments":{"totalCount":1,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"fullDatabaseId":"12","id":"C2","author":{"login":"carol"},"body":"Page 2 thread"}]}}]}}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            if query.contains("comments(first: 100, after: $cursor)") {
                assert!(
                    has_kv("-f", "cursor=com-c1"),
                    "bad comments cursor: {args:?}"
                );
                assert!(
                    has_kv("-f", "owner=acme")
                        && has_kv("-f", "repo=widget")
                        && has_kv("-F", "number=91")
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":{"comments":{"totalCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"author":{"login":"bot2"},"body":"Issue page 2"}]}}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            if query.contains("contexts(first: 100, after: $cursor)") {
                assert!(
                    has_kv("-f", "cursor=ctx-c1"),
                    "bad contexts cursor: {args:?}"
                );
                assert!(
                    has_kv("-f", "owner=acme")
                        && has_kv("-f", "repo=widget")
                        && has_kv("-F", "number=91")
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{"statusCheckRollup":{"contexts":{"checkRunCount":2,"statusContextCount":0,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"__typename":"CheckRun","name":"fail-2","conclusion":"FAILURE","status":"COMPLETED","detailsUrl":"https://ci.ext/2"}]}}}}]}}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            if query.contains("node(id: $id)") {
                assert!(has_kv("-f", "id=T1"), "bad thread id arg: {args:?}");
                assert!(
                    has_kv("-f", "cursor=tc-c1"),
                    "bad thread cursor arg: {args:?}"
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"node":{"comments":{"totalCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"fullDatabaseId":"11","id":"C1_P2","author":{"login":"dan"},"body":"Thread page 2 reply"}]}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            Err(AppError::Runtime("unexpected query".to_string()))
        }
    }

    let args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/91".to_string()),
        repo: None,
        all_comments: true,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };

    // Full multi-page pagination collects all page-2 items without warnings
    let full_gh = PaginatedGh {
        stop_early: false,
        calls: Mutex::new(Vec::new()),
    };
    let full = collect_pr_brief(&args, &full_gh).unwrap();
    assert!(
        full.warnings.is_empty(),
        "got warnings: {:?}",
        full.warnings
    );
    assert_eq!(full.reviews.len(), 2);
    assert_eq!(full.reviews[1].id, "2");
    assert_eq!(full.threads.len(), 2);
    assert_eq!(full.threads[0].comments.len(), 2);
    assert_eq!(full.threads[1].id, "T2");
    assert_eq!(full.issue_comments.len(), 2);
    assert_eq!(full.checks_summary.passed, 1);
    assert_eq!(full.checks_summary.failed, 1);
    assert_eq!(full.failed_checks[0].name, "fail-2");
    assert!(!full.truncated);
    assert_eq!(full_gh.calls.lock().unwrap().len(), 6);

    // Missing cursor stops pagination cleanly, surfaces all connection warnings, updates omitted counts, and sets truncated: true
    let partial_gh = PaginatedGh {
        stop_early: true,
        calls: Mutex::new(Vec::new()),
    };
    let partial = collect_pr_brief(&args, &partial_gh).unwrap();
    assert!(partial.truncated);
    assert_eq!(partial.reviews.len(), 1);
    assert_eq!(partial.reviews[0].id, "1");
    assert_eq!(partial.checks_summary.passed, 1);
    assert_eq!(partial.checks_summary.failed, 0);
    assert_eq!(partial.checks_summary.pending, 0);
    assert_eq!(partial.omitted.threads, 1);
    assert_eq!(partial.omitted.issue_comments, 1);
    for expected in [
        "truncated reviews: fetched 1 items (missing endCursor)",
        "truncated reviewThreads: fetched 1 items (missing endCursor)",
        "truncated comments: fetched 1 items (missing endCursor)",
        "truncated statusCheckRollup.contexts: fetched 1 items (missing endCursor)",
        "truncated thread(T1).comments: fetched 1 items (missing endCursor)",
    ] {
        assert!(
            partial.warnings.iter().any(|w| w == expected),
            "missing stop_early warning {expected:?} in {:?}",
            partial.warnings
        );
    }
    assert_eq!(partial_gh.calls.lock().unwrap().len(), 1);
}

#[test]
fn pr_uses_full_database_id_bigint_for_queries_and_anchors() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct BigIntGh;
    impl GhRunner for BigIntGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            assert!(
                !query.contains("databaseId"),
                "GraphQL query must not send deprecated databaseId:\n{query}"
            );
            assert!(
                query.contains("fullDatabaseId"),
                "GraphQL query must request fullDatabaseId:\n{query}"
            );
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{
                  "data": {
                    "repository": {
                      "pullRequest": {
                        "number": 99,
                        "url": "https://github.com/acme/widget/pull/99",
                        "title": "BigInt fullDatabaseId",
                        "state": "OPEN",
                        "isDraft": false,
                        "mergeable": "MERGEABLE",
                        "baseRefName": "master",
                        "headRefName": "feat/bigint",
                        "reviewDecision": null,
                        "reviews": {
                          "nodes": [
                            {"fullDatabaseId": "9007199254740993", "id": "PRR_BIG1", "author": {"login": "bob"}, "state": "COMMENTED", "body": "Older BigInt review"},
                            {"fullDatabaseId": "9007199254740995", "id": "PRR_BIG2", "author": {"login": "alice"}, "state": "APPROVED", "body": "Latest review"}
                          ]
                        },
                        "reviewThreads": {
                          "nodes": [
                            {
                              "id": "RT_BIG",
                              "path": "src/lib.rs",
                              "line": 12,
                              "originalLine": 12,
                              "isResolved": true,
                              "isOutdated": false,
                              "comments": {
                                "nodes": [
                                  {"fullDatabaseId": "9007199254740994", "id": "C_BIG", "author": {"login": "carol"}, "body": "64-bit BigInt discussion comment"}
                                ]
                              }
                            }
                          ]
                        },
                        "comments": {"nodes": []},
                        "commits": {"nodes": []}
                      }
                    }
                  }
                }"#.to_vec(),
                stderr: String::new(),
            })
        }
    }

    let rev_args = PrArgs {
        reference: Some(
            "https://github.com/acme/widget/pull/99#pullrequestreview-9007199254740993".to_string(),
        ),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let rev_brief = collect_pr_brief(&rev_args, &BigIntGh).unwrap();
    assert_eq!(rev_brief.reviews[0].id, "9007199254740993");

    let disc_args = PrArgs {
        reference: Some(
            "https://github.com/acme/widget/pull/99#discussion_r9007199254740994".to_string(),
        ),
        ..rev_args
    };
    let disc_brief = collect_pr_brief(&disc_args, &BigIntGh).unwrap();
    assert_eq!(disc_brief.threads.len(), 1);
    assert_eq!(disc_brief.threads[0].id, "RT_BIG");

    // Null, omitted, whitespace fullDatabaseId fall back to node id, legacy databaseId alias works, and negative BigInt errors
    struct BigIntEdgeGh {
        payload: &'static [u8],
    }
    impl GhRunner for BigIntEdgeGh {
        fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
            Ok(CmdOutput {
                status: 0,
                stdout: self.payload.to_vec(),
                stderr: String::new(),
            })
        }
    }

    let edge_payload = br#"{
      "data": {
        "repository": {
          "pullRequest": {
            "number": 100,
            "url": "https://github.com/acme/widget/pull/100",
            "title": "BigInt edge cases",
            "state": "OPEN",
            "isDraft": false,
            "mergeable": "MERGEABLE",
            "baseRefName": "master",
            "headRefName": "feat/bigint-edge",
            "reviewDecision": null,
            "reviews": {
              "nodes": [
                {"fullDatabaseId": null, "id": "PRR_NULL", "author": {"login": "a"}, "state": "CHANGES_REQUESTED", "body": "null id"},
                {"id": "PRR_OMIT", "author": {"login": "b"}, "state": "CHANGES_REQUESTED", "body": "omitted id"},
                {"fullDatabaseId": "   ", "id": "PRR_WS", "author": {"login": "c"}, "state": "CHANGES_REQUESTED", "body": "ws id"},
                {"databaseId": 7777777777, "id": "PRR_ALIAS", "author": {"login": "d"}, "state": "APPROVED", "body": "legacy alias"}
              ]
            },
            "reviewThreads": {
              "nodes": [{
                "id": "RT_ALIAS",
                "path": "src/lib.rs",
                "line": 5,
                "originalLine": 5,
                "isResolved": true,
                "isOutdated": false,
                "comments": {
                  "nodes": [
                    {"databaseId": "8888888888", "id": "C_ALIAS", "author": {"login": "e"}, "body": "alias comment"}
                  ]
                }
              }]
            },
            "comments": {"nodes": []},
            "commits": {"nodes": []}
          }
        }
      }
    }"#;
    let edge_args = PrArgs {
        reference: Some(
            "https://github.com/acme/widget/pull/100#discussion_r8888888888".to_string(),
        ),
        ..disc_args
    };
    let edge_brief = collect_pr_brief(
        &edge_args,
        &BigIntEdgeGh {
            payload: edge_payload,
        },
    )
    .unwrap();
    assert_eq!(edge_brief.reviews[0].id, "PRR_NULL");
    assert_eq!(edge_brief.reviews[1].id, "PRR_OMIT");
    assert_eq!(edge_brief.reviews[2].id, "PRR_WS");
    assert_eq!(edge_brief.reviews[3].id, "7777777777");
    assert_eq!(edge_brief.threads[0].id, "RT_ALIAS");

    let neg_payload = br#"{
      "data": {
        "repository": {
          "pullRequest": {
            "number": 100,
            "url": "https://github.com/acme/widget/pull/100",
            "title": "Negative BigInt",
            "state": "OPEN",
            "isDraft": false,
            "mergeable": "MERGEABLE",
            "baseRefName": "master",
            "headRefName": "feat/bigint-neg",
            "reviewDecision": null,
            "reviews": {"nodes": [{"fullDatabaseId": -5, "id": "PRR_NEG", "state": "COMMENTED", "body": "bad"}]},
            "reviewThreads": {"nodes": []},
            "comments": {"nodes": []},
            "commits": {"nodes": []}
          }
        }
      }
    }"#;
    let neg_err = collect_pr_brief(
        &edge_args,
        &BigIntEdgeGh {
            payload: neg_payload,
        },
    )
    .unwrap_err();
    assert!(
        neg_err.to_string().contains("negative BigInt id: -5"),
        "got: {neg_err}"
    );
}

#[test]
fn pr_propagates_graphql_pagination_errors_instead_of_returning_partial_brief() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    enum FailKind {
        ReviewsExit1,
        ThreadCommentsRunnerErr,
        ReviewsNotFound,
    }

    struct FailingPageGh {
        kind: FailKind,
    }

    impl GhRunner for FailingPageGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            if query.contains("reviews(first: 100)") && query.contains("reviewThreads(first: 100)")
            {
                let (rev_next, thr_next) = match self.kind {
                    FailKind::ReviewsExit1 | FailKind::ReviewsNotFound => (true, false),
                    FailKind::ThreadCommentsRunnerErr => (false, true),
                };
                let json = format!(
                    r#"{{
                      "data": {{
                        "repository": {{
                          "pullRequest": {{
                            "number": 91,
                            "url": "https://github.com/acme/widget/pull/91",
                            "title": "Paginated failure",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/paginate-err",
                            "reviewDecision": null,
                            "reviews": {{
                              "totalCount": 2,
                              "pageInfo": {{"hasNextPage": {rev_next}, "endCursor": "c1"}},
                              "nodes": []
                            }},
                            "reviewThreads": {{
                              "totalCount": 1,
                              "pageInfo": {{"hasNextPage": false, "endCursor": null}},
                              "nodes": [{{
                                "id": "T1",
                                "path": "src/a.rs",
                                "line": 1,
                                "originalLine": 1,
                                "isResolved": false,
                                "isOutdated": false,
                                "comments": {{
                                  "totalCount": 2,
                                  "pageInfo": {{"hasNextPage": {thr_next}, "endCursor": "tc1"}},
                                  "nodes": []
                                }}
                              }}]
                            }},
                            "comments": {{"totalCount": 0, "pageInfo": {{"hasNextPage": false, "endCursor": null}}, "nodes": []}},
                            "commits": {{"nodes": []}}
                          }}
                        }}
                      }}
                    }}"#
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: json.into_bytes(),
                    stderr: String::new(),
                });
            }
            if query.contains("reviews(first: 100, after: $cursor)") {
                return match self.kind {
                    FailKind::ReviewsExit1 => Ok(CmdOutput {
                        status: 1,
                        stdout: Vec::new(),
                        stderr: "gh: HTTP 502 Bad Gateway".to_string(),
                    }),
                    FailKind::ReviewsNotFound => Ok(CmdOutput {
                        status: 1,
                        stdout: Vec::new(),
                        stderr: "GraphQL: Could not resolve to a PullRequest".to_string(),
                    }),
                    FailKind::ThreadCommentsRunnerErr => unreachable!(),
                };
            }
            if query.contains("node(id: $id)") {
                return Err(AppError::Runtime("gh network timeout".to_string()));
            }
            Err(AppError::Runtime(format!("unexpected query: {query}")))
        }
    }

    let args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/91".to_string()),
        repo: None,
        all_comments: true,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };

    let err1 = collect_pr_brief(
        &args,
        &FailingPageGh {
            kind: FailKind::ReviewsExit1,
        },
    )
    .unwrap_err();
    assert_eq!(err1.exit_code(), 1);
    assert!(matches!(err1, AppError::Runtime(ref m) if m.contains("502")));

    let err2 = collect_pr_brief(
        &args,
        &FailingPageGh {
            kind: FailKind::ThreadCommentsRunnerErr,
        },
    )
    .unwrap_err();
    assert_eq!(err2.exit_code(), 1);
    assert!(matches!(err2, AppError::Runtime(ref m) if m.contains("network timeout")));

    let err3 = collect_pr_brief(
        &args,
        &FailingPageGh {
            kind: FailKind::ReviewsNotFound,
        },
    )
    .unwrap_err();
    assert_eq!(err3.exit_code(), 3);
}

#[test]
fn pr_detects_non_paginated_count_mismatches_and_missing_page_errors() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct NonPaginatedMismatchGh;
    impl GhRunner for NonPaginatedMismatchGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            assert!(
                query.contains("reviews(first: 100)"),
                "unexpected pagination query when hasNextPage is false: {query}"
            );
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{
                  "data": {
                    "repository": {
                      "pullRequest": {
                        "number": 92,
                        "url": "https://github.com/acme/widget/pull/92",
                        "title": "Count mismatch without hasNextPage",
                        "state": "OPEN",
                        "isDraft": false,
                        "mergeable": "MERGEABLE",
                        "baseRefName": "master",
                        "headRefName": "feat/counts",
                        "reviewDecision": null,
                        "reviews": {
                          "totalCount": 3,
                          "pageInfo": {"hasNextPage": false, "endCursor": null},
                          "nodes": [{"fullDatabaseId": "1", "id": "R1", "author": {"login": "alice"}, "state": "COMMENTED", "body": "Only 1"}]
                        },
                        "reviewThreads": {
                          "totalCount": 4,
                          "pageInfo": {"hasNextPage": false, "endCursor": null},
                          "nodes": [{
                            "id": "T1",
                            "path": "src/a.rs",
                            "line": 1,
                            "originalLine": 1,
                            "isResolved": false,
                            "isOutdated": false,
                            "comments": {
                              "totalCount": 3,
                              "pageInfo": {"hasNextPage": false, "endCursor": null},
                              "nodes": [{"fullDatabaseId": "10", "id": "C1", "author": {"login": "alice"}, "body": "Thread comment"}]
                            }
                          }]
                        },
                        "comments": {
                          "totalCount": 5,
                          "pageInfo": {"hasNextPage": false, "endCursor": null},
                          "nodes": [{"author": {"login": "bot"}, "body": "Issue comment"}]
                        },
                        "commits": {"nodes": [{"commit": {"statusCheckRollup": {
                          "contexts": {
                            "checkRunCount": 2,
                            "statusContextCount": 1,
                            "pageInfo": {"hasNextPage": false, "endCursor": null},
                            "nodes": [{"__typename": "CheckRun", "name": "ok-1", "conclusion": "SUCCESS", "status": "COMPLETED", "detailsUrl": null}]
                          }
                        }}}]}
                      }
                    }
                  }
                }"#.to_vec(),
                stderr: String::new(),
            })
        }
    }

    let args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/92".to_string()),
        repo: None,
        all_comments: true,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let mismatch = collect_pr_brief(&args, &NonPaginatedMismatchGh).unwrap();
    assert!(mismatch.truncated);
    assert_eq!(mismatch.omitted.threads, 3);
    assert_eq!(mismatch.omitted.issue_comments, 4);
    for expected in [
        "truncated reviews: fetched 1 of 3 items",
        "truncated reviewThreads: fetched 1 of 4 items",
        "truncated comments: fetched 1 of 5 items",
        "truncated statusCheckRollup.contexts: fetched 1 of 3 items",
        "truncated thread(T1).comments: fetched 1 of 3 items",
    ] {
        assert!(
            mismatch.warnings.iter().any(|w| w == expected),
            "missing warning {expected:?} in {:?}",
            mismatch.warnings
        );
    }

    // Missing continuation pages and missing GraphQL data propagate errors
    #[derive(Clone, Copy)]
    enum MissingCase {
        Data,
        ReviewsPage,
        ThreadsPage,
        CommentsPage,
        ContextsPage,
        ThreadNodePage,
    }

    struct MissingPageGh(MissingCase);
    impl GhRunner for MissingPageGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            if query.contains("reviews(first: 100)") && query.contains("reviewThreads(first: 100)")
            {
                if matches!(self.0, MissingCase::Data) {
                    return Ok(CmdOutput {
                        status: 0,
                        stdout: br#"{"data":null}"#.to_vec(),
                        stderr: String::new(),
                    });
                }
                let rev_next = matches!(self.0, MissingCase::ReviewsPage);
                let thr_next = matches!(self.0, MissingCase::ThreadsPage);
                let com_next = matches!(self.0, MissingCase::CommentsPage);
                let ctx_next = matches!(self.0, MissingCase::ContextsPage);
                let node_next = matches!(self.0, MissingCase::ThreadNodePage);
                let json = format!(
                    r#"{{
                      "data": {{
                        "repository": {{
                          "pullRequest": {{
                            "number": 93,
                            "url": "https://github.com/acme/widget/pull/93",
                            "title": "Missing pages",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/missing",
                            "reviewDecision": null,
                            "reviews": {{"pageInfo": {{"hasNextPage": {rev_next}, "endCursor": "c1"}}, "nodes": []}},
                            "reviewThreads": {{
                              "pageInfo": {{"hasNextPage": {thr_next}, "endCursor": "c1"}},
                              "nodes": [{{
                                "id": "T1",
                                "path": "src/a.rs",
                                "line": 1,
                                "originalLine": 1,
                                "isResolved": false,
                                "isOutdated": false,
                                "comments": {{"pageInfo": {{"hasNextPage": {node_next}, "endCursor": "tc1"}}, "nodes": []}}
                              }}]
                            }},
                            "comments": {{"pageInfo": {{"hasNextPage": {com_next}, "endCursor": "c1"}}, "nodes": []}},
                            "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {{
                              "contexts": {{"pageInfo": {{"hasNextPage": {ctx_next}, "endCursor": "c1"}}, "nodes": []}}
                            }}}}}}]}}
                          }}
                        }}
                      }}
                    }}"#
                );
                return Ok(CmdOutput {
                    status: 0,
                    stdout: json.into_bytes(),
                    stderr: String::new(),
                });
            }
            if query.contains("node(id: $id)") {
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"node":null}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{"data":{"repository":{"pullRequest":null}}}"#.to_vec(),
                stderr: String::new(),
            })
        }
    }

    for (case, expected_substr) in [
        (MissingCase::Data, "missing data in gh graphql response"),
        (MissingCase::ReviewsPage, "missing reviews page"),
        (MissingCase::ThreadsPage, "missing reviewThreads page"),
        (MissingCase::CommentsPage, "missing comments page"),
        (MissingCase::ContextsPage, "missing contexts page"),
        (MissingCase::ThreadNodePage, "missing thread T1 page"),
    ] {
        let err = collect_pr_brief(&args, &MissingPageGh(case)).unwrap_err();
        assert_eq!(err.exit_code(), 1);
        assert!(
            err.to_string().contains(expected_substr),
            "expected {expected_substr:?}, got {err}"
        );
    }
}

#[test]
fn pr_repo_fallback_outside_git_repo_exits_runtime_error() {
    let non_git = tempfile::TempDir::new().unwrap();
    let out = Command::new(bin())
        .args(["pr", "--repo", "acme/widget"])
        .current_dir(non_git.path())
        .output()
        .expect("vcs-brief pr should run");
    assert_eq!(
        out.status.code(),
        Some(1),
        "expected exit 1 outside git repo, stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn pr_missing_gh_on_empty_path_exits_runtime_error_all_platforms() {
    let work = tempfile::TempDir::new().unwrap();
    let empty_bin = tempfile::TempDir::new().unwrap();

    for (args, expected_cmd) in [
        (vec!["pr", "42"], "failed to execute gh repo view"),
        (
            vec!["pr", "42", "--repo", "acme/widget", "--json"],
            "failed to execute gh api graphql",
        ),
        (
            vec!["pr", "https://github.com/acme/widget/pull/42"],
            "failed to execute gh api graphql",
        ),
        (vec!["pr"], "failed to execute gh pr view"),
    ] {
        let out = Command::new(bin())
            .args(&args)
            .current_dir(work.path())
            .env("PATH", empty_bin.path())
            .output()
            .expect("vcs-brief pr should execute");
        assert_eq!(
            out.status.code(),
            Some(1),
            "expected exit 1 for {args:?}, stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_cmd),
            "expected {expected_cmd:?} in stderr for {args:?}, got: {stderr}"
        );
    }
}

#[test]
fn format_text_unmarked_omitted_header_and_omitted_line_fallbacks() {
    use vcs_brief::format::{format_git_text, format_pr_text};
    use vcs_brief::gh::{PrBrief, PrChecksSummary, PrOmitted};
    use vcs_brief::git::{DiffStatSummary, GitBrief, GitCounts, GitDiffStat, GitOmitted};

    let pr = PrBrief {
        host: "github.com".to_string(),
        repo: "acme/widget".to_string(),
        number: 77,
        url: "https://github.com/acme/widget/pull/77".to_string(),
        title: "Fallback coverage PR".to_string(),
        state: "OPEN".to_string(),
        is_draft: false,
        mergeable: "MERGEABLE".to_string(),
        base: "master".to_string(),
        head: "feat/fallback".to_string(),
        review_decision: None,
        focus_anchor: None,
        reviews: Vec::new(),
        threads: Vec::new(),
        issue_comments: Vec::new(),
        omitted: PrOmitted {
            resolved_threads: 0,
            issue_comments: 4,
            threads: 0,
        },
        checks_summary: PrChecksSummary::default(),
        failed_checks: Vec::new(),
        warnings: Vec::new(),
        truncated: true,
    };
    let pr_hdr_overflow = format_pr_text(&pr, 40);
    assert!(pr_hdr_overflow.len() <= 40);
    assert!(
        pr_hdr_overflow.ends_with(" more]\n"),
        "got:\n{pr_hdr_overflow}"
    );

    let base_pr = PrBrief {
        omitted: PrOmitted {
            resolved_threads: 0,
            issue_comments: 0,
            threads: 0,
        },
        ..pr.clone()
    };
    let hdr_len = format_pr_text(&base_pr, 3600).len();
    let om_overflow = format_pr_text(&pr, hdr_len + 25);
    assert!(!om_overflow.contains("omitted:"));
    assert!(
        om_overflow.ends_with("[truncated: +1 more]\n"),
        "got:\n{om_overflow}"
    );

    let git = GitBrief {
        worktree_root: "/repo".to_string(),
        is_linked_worktree: false,
        branch: Some("feat/fallback".to_string()),
        detached: false,
        head: Some("abcdef1234567890".to_string()),
        upstream: None,
        upstream_gone: false,
        ahead: 0,
        behind: 0,
        state: "conflicted".to_string(),
        counts: GitCounts {
            staged: 0,
            unstaged: 0,
            untracked: 0,
            conflicted: 1,
        },
        conflicted: vec!["conflict.rs".to_string()],
        files: Vec::new(),
        diff_stat: GitDiffStat {
            staged: DiffStatSummary::default(),
            unstaged: DiffStatSummary::default(),
        },
        branch_diff: None,
        commits: Vec::new(),
        truncated: true,
        omitted: GitOmitted {
            files: 0,
            commits: 1,
        },
    };
    let git_hdr_overflow = format_git_text(&git, 30);
    assert!(git_hdr_overflow.len() <= 30);
    assert!(
        git_hdr_overflow.ends_with(" more]\n"),
        "got:\n{git_hdr_overflow}"
    );
}

#[test]
fn format_pr_text_failed_check_tail_omission_never_orphans_header_or_deletes_summary() {
    use vcs_brief::format::format_pr_text;
    use vcs_brief::gh::{FailedCheck, LogStatus, PrBrief, PrChecksSummary, PrOmitted};

    let base = PrBrief {
        host: "github.com".to_string(),
        repo: "acme/widget".to_string(),
        number: 78,
        url: "https://github.com/acme/widget/pull/78".to_string(),
        title: "Tail footer reserve".to_string(),
        state: "OPEN".to_string(),
        is_draft: false,
        mergeable: "MERGEABLE".to_string(),
        base: "master".to_string(),
        head: "feat/tail-reserve".to_string(),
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
        checks_summary: PrChecksSummary {
            passed: 0,
            failed: 2,
            pending: 0,
        },
        failed_checks: Vec::new(),
        warnings: Vec::new(),
        truncated: true,
    };
    let hdr_len = format_pr_text(&base, 3600).len();

    let one = PrBrief {
        failed_checks: vec![FailedCheck {
            name: "job1".to_string(),
            state: "FAILURE".to_string(),
            details_url: None,
            log_status: LogStatus::Ok,
            log_tail: Some("failing log line".to_string()),
            log_truncated: false,
        }],
        ..base.clone()
    };
    let s0 = "  - job1 [FAILURE] (ok)\n".len();
    let orphan_check = format_pr_text(&one, hdr_len + "failed-checks:\n".len() + s0 + 5);
    assert!(!orphan_check.contains("failed-checks:"));
    assert!(orphan_check.ends_with("[truncated: +1 more]\n"));

    let two = PrBrief {
        failed_checks: vec![
            FailedCheck {
                name: "job1".to_string(),
                state: "FAILURE".to_string(),
                details_url: None,
                log_status: LogStatus::Ok,
                log_tail: Some("failing log line".to_string()),
                log_truncated: false,
            },
            FailedCheck {
                name: "s2".to_string(),
                state: "FAILURE".to_string(),
                details_url: None,
                log_status: LogStatus::ExternalNoLog,
                log_tail: None,
                log_truncated: false,
            },
        ],
        ..base
    };
    let two_tight = format_pr_text(&two, hdr_len + "failed-checks:\n".len() + s0 + 38);
    assert!(two_tight.contains("  - job1 [FAILURE] (ok)\n"));
    assert!(!two_tight.contains("  - s2 "));
    assert!(two_tight.ends_with("[truncated: +2 more]\n"));
}

#[test]
fn pr_format_text_covers_failed_check_summary_fits_small_avail_tail_omission() {
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::format::format_pr_text;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct SingleCheckLogGh {
        log_lines: &'static str,
    }
    impl GhRunner for SingleCheckLogGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            if args.first() == Some(&"api") {
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{
                      "data": {
                        "repository": {
                          "pullRequest": {
                            "number": 79,
                            "url": "https://github.com/acme/widget/pull/79",
                            "title": "Small avail tail omission",
                            "state": "OPEN",
                            "isDraft": false,
                            "mergeable": "MERGEABLE",
                            "baseRefName": "master",
                            "headRefName": "feat/small-avail",
                            "reviewDecision": null,
                            "reviews": {"nodes": []},
                            "reviewThreads": {"nodes": []},
                            "comments": {"nodes": []},
                            "commits": {"nodes": [{
                              "commit": {
                                "statusCheckRollup": {
                                  "contexts": {"nodes": [
                                    {"__typename": "CheckRun", "name": "ci-build", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/501/job/601"}
                                  ]}
                                }
                              }
                            }]}
                          }
                        }
                      }
                    }"#.to_vec(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: self.log_lines.as_bytes().to_vec(),
                stderr: String::new(),
            })
        }
    }

    for (log_lines, tail_lines, expected_log_truncated) in [
        (
            "single failing error line exceeding small avail\n",
            40,
            false,
        ),
        ("line 1\nline 2\nline 3\n", 1, true),
    ] {
        let args = PrArgs {
            reference: Some("https://github.com/acme/widget/pull/79".to_string()),
            repo: None,
            all_comments: false,
            max_comments: 20,
            tail_lines,
            max_bytes: 3600,
            json: false,
        };
        let brief = collect_pr_brief(&args, &SingleCheckLogGh { log_lines }).unwrap();
        assert_eq!(brief.failed_checks[0].log_truncated, expected_log_truncated);

        let full = format_pr_text(&brief, 3600);
        let summary_line =
            "  - ci-build [FAILURE] (ok) https://github.com/acme/widget/actions/runs/501/job/601\n";
        let summary_end = full.find(summary_line).unwrap() + summary_line.len();
        // Leave avail == 21 (< 24-byte inline "    [truncated: +1 more]\n" marker, == 21-byte footer)
        let budget = summary_end + 21;
        let out = format_pr_text(&brief, budget);
        assert!(out.len() <= budget);
        assert!(out.contains("failed-checks:\n"), "got:\n{out}");
        assert!(out.contains(summary_line), "got:\n{out}");
        assert!(
            !out.contains("    [truncated:"),
            "inline marker should not fit at avail=21:\n{out}"
        );
        assert!(out.ends_with("[truncated: +1 more]\n"), "got:\n{out}");
    }
}

#[test]
fn pr_error_classification_urls_ghes_fallback_truncation_and_empty_logs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner, LogStatus};
    use vcs_brief::git::CmdOutput;

    // 1. Valid /commits/<sha> and /files/<rev> PR URLs succeed; malformed variants exit 2
    for good_url in [
        "https://github.com/acme/widget/pull/9/commits/0123abcd",
        "https://github.com/acme/widget/pull/9/files/deadbeef",
        "https://github.com/acme/widget/pull/9/files/0123abcd..deadbeef",
        "https://github.com/acme/widget/pull/9/files/0123abcd...HEAD#discussion_r500",
    ] {
        struct SimpleUrlGh {
            expected_url: &'static str,
        }
        impl GhRunner for SimpleUrlGh {
            fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
                Ok(CmdOutput {
                    status: 0,
                    stdout: format!(
                        r#"{{"data":{{"repository":{{"pullRequest":{{"number":9,"url":"{}","title":"URL test","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","baseRefName":"master","headRefName":"feat/url","reviewDecision":null,"reviews":{{"nodes":[]}},"reviewThreads":{{"nodes":[]}},"comments":{{"nodes":[]}},"commits":{{"nodes":[]}}}}}}}}}}"#,
                        self.expected_url
                    )
                    .into_bytes(),
                    stderr: String::new(),
                })
            }
        }
        let args = PrArgs {
            reference: Some(good_url.to_string()),
            repo: None,
            all_comments: false,
            max_comments: 20,
            tail_lines: 40,
            max_bytes: 3600,
            json: true,
        };
        let b = collect_pr_brief(
            &args,
            &SimpleUrlGh {
                expected_url: good_url,
            },
        )
        .unwrap_or_else(|e| panic!("good url {good_url} failed: {e}"));
        assert_eq!(b.number, 9);
    }

    for bad_url in [
        "https://github.com/acme/widget/pull/9/commits/not-a-sha",
        "https://github.com/acme/widget/pull/9/commits/abc",
        "https://github.com/acme/widget/pull/9/files/0123..dead..beef",
        "https://github.com/acme/widget/pull/9/checks/extra",
        "https://github.com/acme/widget/pull/9/commits/0123abcd/extra",
    ] {
        let out = Command::new(bin()).args(["pr", bad_url]).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for bad url {bad_url}"
        );
    }

    // 2. Mistyped --repo / 404 host errors / null repository return exit 1 Runtime, not exit 3 NotFound
    for repo_err_stderr in [
        "GraphQL: Could not resolve to a Repository with the name 'acme/typo'.",
        "gh: Repository not found (HTTP 404)",
        "gh: Not Found (HTTP 404)",
        "HTTP 404: https://ghe.example.com/api/graphql not found",
    ] {
        struct ErrGh {
            stderr: &'static str,
        }
        impl GhRunner for ErrGh {
            fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
                Ok(CmdOutput {
                    status: 1,
                    stdout: Vec::new(),
                    stderr: self.stderr.to_string(),
                })
            }
        }
        let args = PrArgs {
            reference: Some("9".to_string()),
            repo: Some("acme/typo".to_string()),
            all_comments: false,
            max_comments: 20,
            tail_lines: 40,
            max_bytes: 3600,
            json: true,
        };
        let err = collect_pr_brief(
            &args,
            &ErrGh {
                stderr: repo_err_stderr,
            },
        )
        .unwrap_err();
        assert_eq!(
            err.exit_code(),
            1,
            "expected exit 1 for {repo_err_stderr:?}, got {err}"
        );
    }

    struct NullRepoGh;
    impl GhRunner for NullRepoGh {
        fn run(&self, _host: Option<&str>, _args: &[&str]) -> Result<CmdOutput, AppError> {
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{"data":{"repository":null}}"#.to_vec(),
                stderr: String::new(),
            })
        }
    }
    let null_repo_args = PrArgs {
        reference: Some("9".to_string()),
        repo: Some("acme/typo".to_string()),
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let null_repo_err = collect_pr_brief(&null_repo_args, &NullRepoGh).unwrap_err();
    assert_eq!(null_repo_err.exit_code(), 1);

    // 3. Older GHES rejecting fullDatabaseId falls back to databaseId on initial query + pagination
    struct LegacyGhesGh {
        initial_calls: AtomicUsize,
    }
    impl GhRunner for LegacyGhesGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let query = args
                .iter()
                .find(|a| a.starts_with("query="))
                .copied()
                .unwrap_or("");
            if query.contains("fullDatabaseId") {
                self.initial_calls.fetch_add(1, Ordering::SeqCst);
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"errors":[{"message":"Field 'fullDatabaseId' doesn't exist on type 'PullRequestReview'"}]}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            assert!(
                query.contains("databaseId") || query.contains("comments(first: 100, after:"),
                "unexpected fallback query: {query}"
            );
            if query.contains("reviews(first: 100, after: $cursor)") {
                return Ok(CmdOutput {
                    status: 0,
                    stdout: br#"{"data":{"repository":{"pullRequest":{"reviews":{"totalCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"databaseId":222,"id":"R2","author":{"login":"bob"},"state":"CHANGES_REQUESTED","body":"legacy page 2"}]}}}}}"#.to_vec(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{
                  "data": {
                    "repository": {
                      "pullRequest": {
                        "number": 55,
                        "url": "https://ghe.internal/acme/widget/pull/55",
                        "title": "Legacy GHES",
                        "state": "OPEN",
                        "isDraft": false,
                        "mergeable": "MERGEABLE",
                        "baseRefName": "master",
                        "headRefName": "feat/ghes",
                        "reviewDecision": null,
                        "reviews": {
                          "totalCount": 2,
                          "pageInfo": {"hasNextPage": true, "endCursor": "c_r1"},
                          "nodes": [{"databaseId": 111, "id": "R1", "author": {"login": "alice"}, "state": "COMMENTED", "body": "legacy page 1"}]
                        },
                        "reviewThreads": {
                          "nodes": [{
                            "id": "RT_1",
                            "path": "src/lib.rs",
                            "line": 10,
                            "originalLine": 10,
                            "isResolved": false,
                            "isOutdated": false,
                            "comments": {"nodes": [{"databaseId": 333, "id": "C1", "author": {"login": "carol"}, "body": "legacy comment"}]}
                          }]
                        },
                        "comments": {"nodes": []},
                        "commits": {"nodes": []}
                      }
                    }
                  }
                }"#.to_vec(),
                stderr: String::new(),
            })
        }
    }
    let ghes_runner = LegacyGhesGh {
        initial_calls: AtomicUsize::new(0),
    };
    let ghes_args = PrArgs {
        reference: Some(
            "https://ghe.internal/acme/widget/pull/55#pullrequestreview-222".to_string(),
        ),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let ghes_brief = collect_pr_brief(&ghes_args, &ghes_runner).unwrap();
    assert_eq!(ghes_runner.initial_calls.load(Ordering::SeqCst), 1);
    assert_eq!(ghes_brief.reviews[0].id, "222");

    // 4. Default comment filtering sets omitted counts without spurious truncated: true; empty failed log degrades to unavailable
    struct FilteringAndEmptyLogGh;
    impl GhRunner for FilteringAndEmptyLogGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            if args.first() == Some(&"run") {
                return Ok(CmdOutput {
                    status: 0,
                    stdout: b"\r  \x1b[0m\n".to_vec(),
                    stderr: String::new(),
                });
            }
            Ok(CmdOutput {
                status: 0,
                stdout: br#"{
                  "data": {
                    "repository": {
                      "pullRequest": {
                        "number": 77,
                        "url": "https://github.com/acme/widget/pull/77",
                        "title": "Filtering and empty log",
                        "state": "OPEN",
                        "isDraft": false,
                        "mergeable": "MERGEABLE",
                        "baseRefName": "master",
                        "headRefName": "feat/clean",
                        "reviewDecision": null,
                        "reviews": {"nodes": []},
                        "reviewThreads": {
                          "nodes": [
                            {"id": "T_RES", "path": "a.rs", "line": 1, "originalLine": 1, "isResolved": true, "isOutdated": false, "comments": {"nodes": [{"id": "C_RES", "author": {"login": "a"}, "body": "done"}]}},
                            {"id": "T_OPEN", "path": "b.rs", "line": 2, "originalLine": 2, "isResolved": false, "isOutdated": false, "comments": {"nodes": [{"id": "C_OPEN", "author": {"login": "b"}, "body": "fix"}]}}
                          ]
                        },
                        "comments": {"nodes": [{"author": {"login": "c"}, "body": "general PR comment"}]},
                        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                          {"__typename": "CheckRun", "name": "empty-log-ci", "conclusion": "FAILURE", "status": "COMPLETED", "detailsUrl": "https://github.com/acme/widget/actions/runs/900/job/901"}
                        ]}}}}]}
                      }
                    }
                  }
                }"#.to_vec(),
                stderr: String::new(),
            })
        }
    }
    let clean_filter_args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/77".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 20,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let clean_brief = collect_pr_brief(&clean_filter_args, &FilteringAndEmptyLogGh).unwrap();
    assert_eq!(clean_brief.omitted.resolved_threads, 1);
    assert_eq!(clean_brief.omitted.issue_comments, 1);
    assert_eq!(clean_brief.omitted.threads, 0);
    assert!(
        !clean_brief.truncated,
        "default filtering within caps must not set truncated: true"
    );
    assert_eq!(clean_brief.failed_checks.len(), 1);
    assert_eq!(
        clean_brief.failed_checks[0].log_status,
        LogStatus::Unavailable
    );
    assert!(clean_brief.failed_checks[0].log_tail.is_none());
    assert!(clean_brief
        .warnings
        .iter()
        .any(|w| w.contains("empty --log-failed output")));
}

#[test]
fn pr_bounds_log_fetch_concurrency_and_caps_reviews_by_max_comments() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vcs_brief::cli::PrArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::gh::{collect_pr_brief, GhRunner};
    use vcs_brief::git::CmdOutput;

    struct ConcurrencyAndReviewsGh {
        active: AtomicUsize,
        peak: AtomicUsize,
    }
    impl GhRunner for ConcurrencyAndReviewsGh {
        fn run(&self, _host: Option<&str>, args: &[&str]) -> Result<CmdOutput, AppError> {
            if args.first() == Some(&"run") {
                let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                self.peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(15));
                self.active.fetch_sub(1, Ordering::SeqCst);
                let run_id = args.get(2).copied().unwrap_or("0");
                return Ok(CmdOutput {
                    status: 0,
                    stdout: format!("fail log for run {run_id}\n").into_bytes(),
                    stderr: String::new(),
                });
            }

            let checks: Vec<String> = (1..=20)
                .map(|i| {
                    format!(
                        r#"{{"__typename":"CheckRun","name":"chk-{i:02}","conclusion":"FAILURE","status":"COMPLETED","detailsUrl":"https://github.com/acme/widget/actions/runs/{}/job/{}"}}"#,
                        100 + i,
                        200 + i
                    )
                })
                .collect();
            let reviews: Vec<String> = (1..=5)
                .map(|i| {
                    format!(
                        r#"{{"fullDatabaseId":"{i}","id":"R{i}","author":{{"login":"rev{i}"}},"state":"CHANGES_REQUESTED","body":"review {i}"}}"#
                    )
                })
                .collect();
            let payload = format!(
                r#"{{"data":{{"repository":{{"pullRequest":{{"number":88,"url":"https://github.com/acme/widget/pull/88","title":"Bounded test","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","baseRefName":"master","headRefName":"feat/bound","reviewDecision":null,"reviews":{{"nodes":[{}]}},"reviewThreads":{{"nodes":[]}},"comments":{{"nodes":[]}},"commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"contexts":{{"nodes":[{}]}}}}}}}}]}}}}}}}}}}"#,
                reviews.join(","),
                checks.join(",")
            );
            Ok(CmdOutput {
                status: 0,
                stdout: payload.into_bytes(),
                stderr: String::new(),
            })
        }
    }

    let runner = ConcurrencyAndReviewsGh {
        active: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
    };
    let args = PrArgs {
        reference: Some("https://github.com/acme/widget/pull/88#pullrequestreview-5".to_string()),
        repo: None,
        all_comments: false,
        max_comments: 2,
        tail_lines: 40,
        max_bytes: 3600,
        json: true,
    };
    let brief = collect_pr_brief(&args, &runner).unwrap();
    let peak = runner.peak.load(Ordering::SeqCst);
    assert!(peak <= 8, "log fetch concurrency exceeded 8: {peak}");
    assert_eq!(brief.failed_checks.len(), 20);
    for (idx, chk) in brief.failed_checks.iter().enumerate() {
        assert_eq!(chk.name, format!("chk-{:02}", idx + 1));
    }
    assert_eq!(brief.reviews.len(), 2);
    assert_eq!(brief.reviews[0].id, "5");
    assert!(brief.truncated, "capping reviews must set truncated: true");
}
