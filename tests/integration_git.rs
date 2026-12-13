use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_vcs-brief")
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Tester")
        .env("GIT_AUTHOR_EMAIL", "tester@example.com")
        .env("GIT_COMMITTER_NAME", "Tester")
        .env("GIT_COMMITTER_EMAIL", "tester@example.com")
        .output()
        .expect("git command should spawn");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo_with_origin() -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let tmp = TempDir::new().unwrap();
    let bare = tmp.path().join("origin.git");
    let work = tmp.path().join("repo");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&work).unwrap();

    run_git(&bare, &["init", "--bare", "-b", "master"]);
    run_git(&work, &["init", "-b", "master"]);
    fs::write(work.join("README.md"), "hello\n").unwrap();
    run_git(&work, &["add", "README.md"]);
    run_git(&work, &["commit", "-m", "initial commit"]);
    run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    run_git(&work, &["push", "-u", "origin", "master"]);
    run_git(&work, &["remote", "set-head", "origin", "master"]);

    (tmp, work, bare)
}

fn run_cli(cwd: &Path, args: &[&str], custom_path: Option<&str>) -> Output {
    let mut cmd = Command::new(bin());
    cmd.args(args).current_dir(cwd);
    if let Some(p) = custom_path {
        cmd.env("PATH", p);
    }
    cmd.output().expect("vcs-brief should execute")
}

fn normalize_expected_path(raw: &str) -> String {
    raw.strip_prefix(r"\\?\").unwrap_or(raw).replace('\\', "/")
}

#[test]
fn bare_and_help_exit_zero_in_empty_dir_without_gh() {
    let empty = TempDir::new().unwrap();
    let empty_bin = TempDir::new().unwrap();
    let p = empty_bin.path().to_str().unwrap();

    for args in [
        vec![],
        vec!["--help"],
        vec!["git", "--help"],
        vec!["pr", "--help"],
        vec!["doctor", "--help"],
    ] {
        let out = run_cli(empty.path(), &args, Some(p));
        assert_eq!(
            out.status.code(),
            Some(0),
            "args {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("vcs-brief"), "missing usage for {:?}", args);
    }
    assert_eq!(fs::read_dir(empty.path()).unwrap().count(), 0);
}

#[test]
fn git_clean_default_branch_and_feature_branch_diff() {
    let (_tmp, work, _bare) = init_repo_with_origin();

    // Default branch -> branch_diff is null
    let out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["branch"], "master");
    assert_eq!(json["detached"], false);
    assert_eq!(json["is_linked_worktree"], false);
    assert_eq!(json["state"], "clean");
    assert!(json["branch_diff"].is_null());
    assert_eq!(json["commits"].as_array().unwrap().len(), 1);

    // Feature branch -> automatic branch_diff against origin/master
    run_git(&work, &["checkout", "-b", "feat/demo"]);
    fs::write(work.join("feat.txt"), "line1\nline2\n").unwrap();
    run_git(&work, &["add", "feat.txt"]);
    run_git(&work, &["commit", "-m", "add feat"]);

    let feat_out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(feat_out.status.code(), Some(0));
    let feat_json: Value = serde_json::from_slice(&feat_out.stdout).unwrap();
    assert_eq!(feat_json["branch"], "feat/demo");
    assert_eq!(feat_json["branch_diff"]["base"], "origin/master");
    assert_eq!(feat_json["branch_diff"]["files"], 1);
    assert_eq!(feat_json["branch_diff"]["insertions"], 2);
}

#[test]
fn git_detached_unborn_linked_worktree_and_non_ascii() {
    let tmp = TempDir::new().unwrap();
    let unborn = tmp.path().join("unborn");
    fs::create_dir_all(&unborn).unwrap();
    run_git(&unborn, &["init", "-b", "master"]);

    let out_unborn = run_cli(&unborn, &["git", "--json"], None);
    assert_eq!(out_unborn.status.code(), Some(0));
    let unborn_json: Value = serde_json::from_slice(&out_unborn.stdout).unwrap();
    assert_eq!(unborn_json["branch"], "master");
    assert!(unborn_json["head"].is_null());
    assert_eq!(unborn_json["commits"].as_array().unwrap().len(), 0);
    assert!(unborn_json["branch_diff"].is_null());

    // Detached HEAD + linked worktree + non-ASCII path
    let (_t2, work, _bare) = init_repo_with_origin();
    let wt = work.join(".work/feat-linked");
    run_git(
        &work,
        &["worktree", "add", "-b", "feat/linked", wt.to_str().unwrap()],
    );
    fs::create_dir_all(wt.join("中文目录")).unwrap();
    fs::write(wt.join("中文目录/笔记.md"), "内容\n").unwrap();
    run_git(&wt, &["add", "中文目录/笔记.md"]);

    let wt_out = run_cli(&wt, &["git", "--json"], None);
    assert_eq!(wt_out.status.code(), Some(0));
    let wt_json: Value = serde_json::from_slice(&wt_out.stdout).unwrap();
    assert_eq!(wt_json["is_linked_worktree"], true);
    let paths: Vec<&str> = wt_json["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert!(paths.iter().any(|p| p.contains("中文目录/笔记.md")));

    run_git(&work, &["checkout", "--detach", "HEAD"]);
    let det_out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(det_out.status.code(), Some(0));
    let det_json: Value = serde_json::from_slice(&det_out.stdout).unwrap();
    assert_eq!(det_json["detached"], true);
    assert!(det_json["branch"].is_null());
}

#[test]
fn git_conflict_states_and_500_file_budget_truncation() {
    let (_tmp, work, _bare) = init_repo_with_origin();
    run_git(&work, &["checkout", "-b", "branch-a"]);
    fs::write(work.join("README.md"), "from a\n").unwrap();
    run_git(&work, &["commit", "-am", "commit a"]);

    run_git(&work, &["checkout", "master"]);
    fs::write(work.join("README.md"), "from master\n").unwrap();
    run_git(&work, &["commit", "-am", "commit master"]);

    let merge = Command::new("git")
        .args(["merge", "branch-a"])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(!merge.status.success());

    let out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["state"], "merge");
    assert_eq!(json["counts"]["conflicted"], 1);
    assert_eq!(json["conflicted"][0], "README.md");

    run_git(&work, &["merge", "--abort"]);

    // Rebase conflict state
    run_git(&work, &["checkout", "branch-a"]);
    let rebase = Command::new("git")
        .args(["rebase", "master"])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(!rebase.status.success());
    let rb_out = run_cli(&work, &["git", "--json"], None);
    let rb_json: Value = serde_json::from_slice(&rb_out.stdout).unwrap();
    assert_eq!(rb_json["state"], "rebase");
    run_git(&work, &["rebase", "--abort"]);

    // Cherry-pick conflict state
    let branch_a_sha = Command::new("git")
        .args(["rev-parse", "branch-a"])
        .current_dir(&work)
        .output()
        .unwrap();
    let cp_sha = String::from_utf8_lossy(&branch_a_sha.stdout)
        .trim()
        .to_string();
    run_git(&work, &["checkout", "master"]);
    let cp = Command::new("git")
        .args(["cherry-pick", &cp_sha])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(!cp.status.success());
    let cp_out = run_cli(&work, &["git", "--json"], None);
    let cp_json: Value = serde_json::from_slice(&cp_out.stdout).unwrap();
    assert_eq!(cp_json["state"], "cherry-pick");
    run_git(&work, &["cherry-pick", "--abort"]);

    // 500 untracked files -> text capped <= 3600 B with truncation marker; JSON valid
    for i in 0..500 {
        fs::write(work.join(format!("file_{i:03}_extra_long_name.txt")), "x").unwrap();
    }
    let text_out = run_cli(&work, &["git"], None);
    assert_eq!(text_out.status.code(), Some(0));
    assert!(
        text_out.stdout.len() <= 3600,
        "text length {} exceeded 3600",
        text_out.stdout.len()
    );
    let text_str = String::from_utf8_lossy(&text_out.stdout);
    assert!(text_str.contains("[truncated: +"), "got:\n{text_str}");

    // --commits 0 on repo with commits renders commits truncation marker
    let zero_commits_txt = run_cli(&work, &["git", "--commits", "0"], None);
    assert_eq!(zero_commits_txt.status.code(), Some(0));
    let zc_str = String::from_utf8_lossy(&zero_commits_txt.stdout);
    assert!(
        zc_str.contains("commits:\n  [truncated: +"),
        "expected commits truncation marker for --commits 0, got:\n{zc_str}"
    );

    // Tight --max-bytes preserves section truncation markers without silent trailing drop
    let tight_txt = run_cli(&work, &["git", "--max-bytes", "320"], None);
    assert_eq!(tight_txt.status.code(), Some(0));
    assert!(tight_txt.stdout.len() <= 320);
    let tight_str = String::from_utf8_lossy(&tight_txt.stdout);
    assert!(tight_str.contains("[truncated: +"), "got:\n{tight_str}");

    let json_out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(json_out.status.code(), Some(0));
    let big_json: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(big_json["truncated"], true);
    assert_eq!(big_json["files"].as_array().unwrap().len(), 30);
    assert_eq!(big_json["omitted"]["files"], 470);
}

#[test]
fn git_error_exits_and_missing_git_doctor() {
    let empty = TempDir::new().unwrap();
    let bad_repo = run_cli(empty.path(), &["git"], None);
    assert_eq!(bad_repo.status.code(), Some(1));

    let bad_arg = run_cli(empty.path(), &["git", "--max-bytes", "0"], None);
    assert_eq!(bad_arg.status.code(), Some(2));

    // Empty PATH -> missing git & gh -> FAIL + exit 1 on all platforms
    let empty_bin = TempDir::new().unwrap();
    let no_git = run_cli(
        empty.path(),
        &["doctor"],
        Some(empty_bin.path().to_str().unwrap()),
    );
    assert_eq!(no_git.status.code(), Some(1));
    let no_git_txt = String::from_utf8_lossy(&no_git.stdout);
    assert!(no_git_txt.contains("FAIL: git"));
    assert!(no_git_txt.contains("FAIL: gh"));
    assert!(no_git_txt.contains("WARN: gh auth status (skipped (gh unavailable))"));

    // doctor --json failure output on all platforms
    let no_git_json_out = run_cli(
        empty.path(),
        &["doctor", "--json"],
        Some(empty_bin.path().to_str().unwrap()),
    );
    assert_eq!(no_git_json_out.status.code(), Some(1));
    let no_git_json: Value = serde_json::from_slice(&no_git_json_out.stdout).unwrap();
    assert_eq!(no_git_json["checks"][0]["status"], "FAIL");
    assert_eq!(no_git_json["checks"][1]["status"], "FAIL");
    assert_eq!(no_git_json["checks"][2]["status"], "WARN");
    assert_eq!(
        no_git_json["checks"][2]["detail"],
        "skipped (gh unavailable)"
    );
}

#[cfg(unix)]
#[test]
fn doctor_matrix_with_unix_stubs() {
    let empty = TempDir::new().unwrap();
    // Doctor matrix with stub binaries
    let stub_dir = TempDir::new().unwrap();
    write_stub(
        stub_dir.path(),
        "git",
        "#!/bin/bash\necho 'git version 2.47.0'\n",
    );
    write_stub(
        stub_dir.path(),
        "gh",
        "#!/bin/bash\nif [ \"${1:-}\" = \"auth\" ]; then echo 'not logged in' >&2; exit 1; fi\necho 'gh version 2.99.0'\n",
    );
    let warn_out = run_cli(
        empty.path(),
        &["doctor"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(warn_out.status.code(), Some(0));
    let warn_txt = String::from_utf8_lossy(&warn_out.stdout);
    assert!(warn_txt.contains("version="));
    assert!(warn_txt.contains("PASS: git"));
    assert!(warn_txt.contains("PASS: gh"));
    assert!(warn_txt.contains("WARN: gh auth status"));

    // Auth pass
    write_stub(
        stub_dir.path(),
        "gh",
        "#!/bin/bash\nif [ \"${1:-}\" = \"auth\" ]; then echo 'Logged in'; exit 0; fi\necho 'gh version 2.99.0'\n",
    );
    let ok_out = run_cli(
        empty.path(),
        &["doctor", "--json"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(ok_out.status.code(), Some(0));
    let doc_json: Value = serde_json::from_slice(&ok_out.stdout).unwrap();
    assert_eq!(doc_json["checks"][2]["status"], "PASS");

    // Missing gh -> FAIL + skipped (gh unavailable) + exit 1 (text & JSON)
    fs::remove_file(stub_dir.path().join("gh")).unwrap();
    let no_gh = run_cli(
        empty.path(),
        &["doctor"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(no_gh.status.code(), Some(1));
    let no_gh_txt = String::from_utf8_lossy(&no_gh.stdout);
    assert!(no_gh_txt.contains("FAIL: gh"));
    assert!(no_gh_txt.contains("WARN: gh auth status (skipped (gh unavailable))"));

    let no_gh_json_out = run_cli(
        empty.path(),
        &["doctor", "--json"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(no_gh_json_out.status.code(), Some(1));
    let no_gh_json: Value = serde_json::from_slice(&no_gh_json_out.stdout).unwrap();
    assert_eq!(no_gh_json["checks"][0]["status"], "PASS");
    assert_eq!(no_gh_json["checks"][1]["status"], "FAIL");
    assert_eq!(no_gh_json["checks"][2]["status"], "WARN");
    assert_eq!(
        no_gh_json["checks"][2]["detail"],
        "skipped (gh unavailable)"
    );

    // Non-zero gh --version exit -> FAIL + skipped (gh unavailable)
    write_stub(
        stub_dir.path(),
        "gh",
        "#!/bin/bash\necho 'gh crashed' >&2\nexit 2\n",
    );
    let fail_gh_json_out = run_cli(
        empty.path(),
        &["doctor", "--json"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(fail_gh_json_out.status.code(), Some(1));
    let fail_gh_json: Value = serde_json::from_slice(&fail_gh_json_out.stdout).unwrap();
    assert_eq!(fail_gh_json["checks"][1]["status"], "FAIL");
    assert_eq!(fail_gh_json["checks"][1]["detail"], "gh crashed");
    assert_eq!(
        fail_gh_json["checks"][2]["detail"],
        "skipped (gh unavailable)"
    );

    // Non-zero git --version exit with empty stderr -> FAIL with exited <code>
    write_stub(stub_dir.path(), "git", "#!/bin/bash\nexit 3\n");
    let fail_git_json_out = run_cli(
        empty.path(),
        &["doctor", "--json"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(fail_git_json_out.status.code(), Some(1));
    let fail_git_json: Value = serde_json::from_slice(&fail_git_json_out.stdout).unwrap();
    assert_eq!(fail_git_json["checks"][0]["status"], "FAIL");
    assert_eq!(fail_git_json["checks"][0]["detail"], "exited 3");

    // Missing git -> FAIL + exit 1
    fs::remove_file(stub_dir.path().join("git")).unwrap();
    let no_git = run_cli(
        empty.path(),
        &["doctor"],
        Some(stub_dir.path().to_str().unwrap()),
    );
    assert_eq!(no_git.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&no_git.stdout).contains("FAIL: git"));
}

#[cfg(unix)]
fn write_stub(dir: &Path, name: &str, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    fs::write(&p, content).unwrap();
    let mut perms = fs::metadata(&p).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&p, perms).unwrap();
}

#[test]
fn collect_git_brief_propagates_diff_stat_and_rev_list_failures() {
    use vcs_brief::cli::GitArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::git::{collect_git_brief, CmdOutput, GitRunner};

    struct MockGit {
        fail_match: &'static str,
        rev_list_stdout: &'static [u8],
    }

    impl GitRunner for MockGit {
        fn run(&self, _repo: Option<&Path>, args: &[&str]) -> Result<CmdOutput, AppError> {
            let joined = args.join(" ");
            if joined.contains(self.fail_match) {
                return Ok(CmdOutput {
                    status: 128,
                    stdout: Vec::new(),
                    stderr: format!("mock fail on {joined}"),
                });
            }
            let stdout = match args.first().copied() {
                Some("rev-parse") => b".\n.git\n.git\n".to_vec(),
                Some("status") => {
                    b"# branch.oid 1234567890abcdef\x00# branch.head master\x00".to_vec()
                }
                Some("diff") => Vec::new(),
                Some("log") => {
                    b"1234567890abcdef\x1finit\x1fDev\x1f2026-01-01T00:00:00Z\x1e".to_vec()
                }
                Some("rev-list") => self.rev_list_stdout.to_vec(),
                Some("symbolic-ref") => {
                    return Ok(CmdOutput {
                        status: 1,
                        stdout: Vec::new(),
                        stderr: String::new(),
                    });
                }
                _ => Vec::new(),
            };
            Ok(CmdOutput {
                status: 0,
                stdout,
                stderr: String::new(),
            })
        }
    }

    let tmp = TempDir::new().unwrap();
    let base_args = GitArgs {
        repo: Some(tmp.path().to_string_lossy().to_string()),
        commits: 5,
        base: None,
        max_bytes: 3600,
        json: true,
    };

    for fail_on in ["diff --cached", "diff --numstat", "rev-list --count"] {
        let runner = MockGit {
            fail_match: fail_on,
            rev_list_stdout: b"1\n",
        };
        let err = collect_git_brief(&base_args, &runner).unwrap_err();
        assert!(
            matches!(err, AppError::Runtime(_)),
            "expected Runtime for {fail_on}: {err}"
        );
    }

    // Non-numeric rev-list output and --commits 0 rev-list failure must also error
    let bad_parse = MockGit {
        fail_match: "__none__",
        rev_list_stdout: b"not-a-number\n",
    };
    assert!(matches!(
        collect_git_brief(&base_args, &bad_parse),
        Err(AppError::Runtime(_))
    ));

    let zero_commits_args = GitArgs {
        commits: 0,
        ..base_args
    };
    let fail_zero = MockGit {
        fail_match: "rev-list --count",
        rev_list_stdout: b"1\n",
    };
    assert!(matches!(
        collect_git_brief(&zero_commits_args, &fail_zero),
        Err(AppError::Runtime(_))
    ));
}

#[test]
fn git_cli_flags_repo_commits_base_and_max_bytes() {
    let (_tmp, work, _bare) = init_repo_with_origin();
    for i in 1..=4 {
        fs::write(work.join(format!("step_{i}.txt")), format!("line {i}\n")).unwrap();
        run_git(&work, &["add", &format!("step_{i}.txt")]);
        run_git(&work, &["commit", "-m", &format!("commit {i}")]);
    }

    // -C and --repo from an unrelated outside directory
    let outside = TempDir::new().unwrap();
    let expected_root =
        normalize_expected_path(&fs::canonicalize(&work).unwrap().to_string_lossy());

    for flag in ["-C", "--repo"] {
        let out = run_cli(
            outside.path(),
            &["git", flag, work.to_str().unwrap(), "--json"],
            None,
        );
        assert_eq!(out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["worktree_root"], expected_root);
        assert_eq!(j["commits"].as_array().unwrap().len(), 5);
        assert_eq!(j["omitted"]["commits"], 0);
        assert_eq!(j["truncated"], false);
    }

    // --commits 2 and --commits 0
    let c2_out = run_cli(&work, &["git", "--commits", "2", "--json"], None);
    assert_eq!(c2_out.status.code(), Some(0));
    let c2: Value = serde_json::from_slice(&c2_out.stdout).unwrap();
    assert_eq!(c2["commits"].as_array().unwrap().len(), 2);
    assert_eq!(c2["omitted"]["commits"], 3);
    assert_eq!(c2["truncated"], true);

    let c0_out = run_cli(&work, &["git", "--commits", "0", "--json"], None);
    assert_eq!(c0_out.status.code(), Some(0));
    let c0: Value = serde_json::from_slice(&c0_out.stdout).unwrap();
    assert_eq!(c0["commits"].as_array().unwrap().len(), 0);
    assert_eq!(c0["omitted"]["commits"], 5);
    assert_eq!(c0["truncated"], true);

    // --base valid override on default branch + plain-text branch-diff / commits truncation
    let base_ok = run_cli(
        &work,
        &["git", "--base", "HEAD~2", "--commits", "2", "--json"],
        None,
    );
    assert_eq!(base_ok.status.code(), Some(0));
    let bj: Value = serde_json::from_slice(&base_ok.stdout).unwrap();
    assert_eq!(bj["branch_diff"]["base"], "HEAD~2");
    assert_eq!(bj["branch_diff"]["files"], 2);

    let base_txt = run_cli(&work, &["git", "--base", "HEAD~2", "--commits", "2"], None);
    assert_eq!(base_txt.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&base_txt.stdout);
    assert!(txt.contains("branch-diff vs HEAD~2: 2 files"));
    assert!(txt.contains("commits:\n"));
    assert!(txt.contains("  [truncated: +3 more]\n"));

    // Invalid --base exits 1
    let bad_base = run_cli(&work, &["git", "--base", "refs/heads/does-not-exist"], None);
    assert_eq!(bad_base.status.code(), Some(1));

    // Non-zero --max-bytes caps plain-text output and marks truncation
    let capped = run_cli(
        &work,
        &["git", "--base", "HEAD~2", "--max-bytes", "180"],
        None,
    );
    assert_eq!(capped.status.code(), Some(0));
    assert!(capped.stdout.len() <= 180);
    let capped_txt = String::from_utf8_lossy(&capped.stdout);
    assert!(capped_txt.contains("[truncated: +"), "got:\n{capped_txt}");
}

#[test]
fn expected_root_normalization_strips_windows_unc_verbatim_prefix() {
    assert_eq!(
        normalize_expected_path(r"\\?\C:\Users\runneradmin\AppData\Local\Temp\repo"),
        "C:/Users/runneradmin/AppData/Local/Temp/repo"
    );
    assert_eq!(
        normalize_expected_path("/tmp/vcs-brief/repo"),
        "/tmp/vcs-brief/repo"
    );
}

#[test]
fn resolve_branch_diff_propagates_fatal_symbolic_ref_and_auto_diff_errors() {
    use vcs_brief::cli::GitArgs;
    use vcs_brief::error::AppError;
    use vcs_brief::git::{collect_git_brief, CmdOutput, GitRunner};

    struct BranchDiffMock {
        sym_status: i32,
        range_diff_status: i32,
    }

    impl GitRunner for BranchDiffMock {
        fn run(&self, _repo: Option<&Path>, args: &[&str]) -> Result<CmdOutput, AppError> {
            match args.first().copied() {
                Some("rev-parse") => Ok(CmdOutput {
                    status: 0,
                    stdout: b".\n.git\n.git\n".to_vec(),
                    stderr: String::new(),
                }),
                Some("status") => Ok(CmdOutput {
                    status: 0,
                    stdout: b"# branch.oid 1234567890abcdef\x00# branch.head feat/demo\x00"
                        .to_vec(),
                    stderr: String::new(),
                }),
                Some("diff") if args.last().is_some_and(|a| a.contains("...HEAD")) => {
                    Ok(CmdOutput {
                        status: self.range_diff_status,
                        stdout: Vec::new(),
                        stderr: "fatal: no merge base".to_string(),
                    })
                }
                Some("diff") => Ok(CmdOutput {
                    status: 0,
                    stdout: Vec::new(),
                    stderr: String::new(),
                }),
                Some("log") => Ok(CmdOutput {
                    status: 0,
                    stdout: b"1234567890abcdef\x1finit\x1fDev\x1f2026-01-01T00:00:00Z\x1e".to_vec(),
                    stderr: String::new(),
                }),
                Some("rev-list") => Ok(CmdOutput {
                    status: 0,
                    stdout: b"1\n".to_vec(),
                    stderr: String::new(),
                }),
                Some("symbolic-ref") => Ok(CmdOutput {
                    status: self.sym_status,
                    stdout: if self.sym_status == 0 {
                        b"origin/master\n".to_vec()
                    } else {
                        Vec::new()
                    },
                    stderr: if self.sym_status == 128 {
                        "fatal: bad refdb".to_string()
                    } else {
                        String::new()
                    },
                }),
                _ => Ok(CmdOutput {
                    status: 0,
                    stdout: Vec::new(),
                    stderr: String::new(),
                }),
            }
        }
    }

    let tmp = TempDir::new().unwrap();
    let args = GitArgs {
        repo: Some(tmp.path().to_string_lossy().to_string()),
        commits: 5,
        base: None,
        max_bytes: 3600,
        json: true,
    };

    // Status 1 on symbolic-ref -> missing origin/HEAD -> branch_diff is None
    let missing_origin = BranchDiffMock {
        sym_status: 1,
        range_diff_status: 0,
    };
    assert!(collect_git_brief(&args, &missing_origin)
        .unwrap()
        .branch_diff
        .is_none());

    // Fatal non-1 symbolic-ref exit -> Runtime error
    let fatal_sym = BranchDiffMock {
        sym_status: 128,
        range_diff_status: 0,
    };
    assert!(matches!(
        collect_git_brief(&args, &fatal_sym),
        Err(AppError::Runtime(_))
    ));

    // Non-zero git diff <base>...HEAD when base is auto-detected -> Runtime error
    let failed_auto_diff = BranchDiffMock {
        sym_status: 0,
        range_diff_status: 128,
    };
    assert!(matches!(
        collect_git_brief(&args, &failed_auto_diff),
        Err(AppError::Runtime(_))
    ));
}

#[test]
fn git_counts_diff_stat_renames_and_binary_files() {
    let (_tmp, work, _bare) = init_repo_with_origin();
    fs::write(work.join("old_name.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    fs::write(work.join("modify.txt"), "keep\nremove\n").unwrap();
    fs::write(work.join("both.txt"), "alpha\nbeta\n").unwrap();
    fs::write(work.join("bin.dat"), b"\x00\x01\x02\x03").unwrap();
    run_git(&work, &["add", "."]);
    run_git(&work, &["commit", "-m", "seed fixtures"]);
    run_git(&work, &["push", "origin", "master"]);

    // Feature branch commit with rename + binary so branch_diff covers numstat rename & binary
    run_git(&work, &["checkout", "-b", "feat/renames"]);
    run_git(&work, &["mv", "old_name.txt", "renamed_committed.txt"]);
    fs::write(
        work.join("renamed_committed.txt"),
        "one\ntwo\nthree\nfour\nfive\n",
    )
    .unwrap();
    fs::write(work.join("bin.dat"), b"\x00\xff\xfe\x00\x99").unwrap();
    run_git(&work, &["add", "."]);
    run_git(&work, &["commit", "-m", "commit rename and binary"]);

    // Working-tree dirty changes: staged rename, staged new file, unstaged mod, both MM, untracked
    run_git(
        &work,
        &["mv", "renamed_committed.txt", "staged_renamed.txt"],
    );
    fs::write(work.join("staged_new.txt"), "s1\ns2\n").unwrap();
    run_git(&work, &["add", "staged_new.txt"]);
    fs::write(work.join("bin.dat"), b"\x00\xaa\xbb").unwrap();
    run_git(&work, &["add", "bin.dat"]);

    fs::write(work.join("both.txt"), "alpha\nbeta\nstaged_line\n").unwrap();
    run_git(&work, &["add", "both.txt"]);
    fs::write(
        work.join("both.txt"),
        "alpha\nbeta\nstaged_line\nunstaged_line\n",
    )
    .unwrap();

    fs::write(work.join("modify.txt"), "keep\nchanged\nextra\n").unwrap();
    fs::write(work.join("untracked.txt"), "u\n").unwrap();

    let out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(out.status.code(), Some(0));
    let j: Value = serde_json::from_slice(&out.stdout).unwrap();

    // Staged: staged_renamed.txt (R.), staged_new.txt (A.), bin.dat (M.), both.txt (MM) -> 4
    // Unstaged: both.txt (MM), modify.txt (.M) -> 2
    // Untracked: untracked.txt (??) -> 1
    assert_eq!(j["counts"]["staged"], 4);
    assert_eq!(j["counts"]["unstaged"], 2);
    assert_eq!(j["counts"]["untracked"], 1);
    assert_eq!(j["counts"]["conflicted"], 0);

    let files = j["files"].as_array().unwrap();
    assert!(
        !files
            .iter()
            .any(|f| f["path"] == "renamed_committed.txt" || f["path"] == "old_name.txt"),
        "type-2 origPath leaked into files: {files:?}"
    );
    let xy_for = |name: &str| -> String {
        files
            .iter()
            .find(|f| f["path"] == name)
            .unwrap_or_else(|| panic!("missing {name} in {files:?}"))["xy"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(xy_for("staged_renamed.txt"), "R.");
    assert_eq!(xy_for("staged_new.txt"), "A.");
    assert_eq!(xy_for("bin.dat"), "M.");
    assert_eq!(xy_for("both.txt"), "MM");
    assert_eq!(xy_for("modify.txt"), ".M");
    assert_eq!(xy_for("untracked.txt"), "??");

    // diff_stat: staged has staged_renamed.txt (+0 -0), staged_new.txt (+2 -0), bin.dat (+0 -0), both.txt (+1 -0)
    assert_eq!(j["diff_stat"]["staged"]["files"], 4);
    assert_eq!(j["diff_stat"]["staged"]["insertions"], 3);
    assert_eq!(j["diff_stat"]["staged"]["deletions"], 0);
    // unstaged has both.txt (+1 -0) and modify.txt (+2 -1)
    assert_eq!(j["diff_stat"]["unstaged"]["files"], 2);
    assert_eq!(j["diff_stat"]["unstaged"]["insertions"], 3);
    assert_eq!(j["diff_stat"]["unstaged"]["deletions"], 1);

    // branch_diff against origin/master covers numstat rename & binary entries
    let bd_entries: Vec<&str> = j["branch_diff"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        bd_entries
            .iter()
            .any(|e| e.contains("old_name.txt -> renamed_committed.txt (+1 -0)")),
        "got branch_diff entries: {bd_entries:?}"
    );
    assert!(
        bd_entries.iter().any(|e| e == &"bin.dat (+0 -0)"),
        "got branch_diff entries: {bd_entries:?}"
    );
}

#[test]
fn git_upstream_divergence_large_branch_diff_and_revert_bisect_states() {
    let (tmp, work, bare) = init_repo_with_origin();

    // Advance origin/master from a second clone so work falls behind by 1
    let clone2 = tmp.path().join("clone2");
    run_git(
        tmp.path(),
        &["clone", bare.to_str().unwrap(), clone2.to_str().unwrap()],
    );
    fs::write(clone2.join("remote.txt"), "from remote\n").unwrap();
    run_git(&clone2, &["add", "remote.txt"]);
    run_git(&clone2, &["commit", "-m", "remote advance"]);
    run_git(&clone2, &["push", "origin", "master"]);

    // Make 2 local commits on master and fetch -> ahead=2, behind=1
    for i in 1..=2 {
        fs::write(work.join(format!("local_{i}.txt")), format!("local {i}\n")).unwrap();
        run_git(&work, &["add", &format!("local_{i}.txt")]);
        run_git(&work, &["commit", "-m", &format!("local {i}")]);
    }
    run_git(&work, &["fetch", "origin"]);

    let up_json_out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(up_json_out.status.code(), Some(0));
    let up_j: Value = serde_json::from_slice(&up_json_out.stdout).unwrap();
    assert_eq!(up_j["upstream"], "origin/master");
    assert_eq!(up_j["ahead"], 2);
    assert_eq!(up_j["behind"], 1);

    let up_txt_out = run_cli(&work, &["git"], None);
    assert_eq!(up_txt_out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&up_txt_out.stdout).contains("upstream: origin/master (+2 -1)"));

    // Feature branch off origin/master with 25 changed files -> MAX_BRANCH_DIFF_ENTRIES (20) cap
    run_git(
        &work,
        &["checkout", "-b", "feat/many-diff", "origin/master"],
    );
    for i in 0..25 {
        fs::write(work.join(format!("bd_{i:02}.txt")), format!("line {i}\n")).unwrap();
    }
    run_git(&work, &["add", "."]);
    run_git(&work, &["commit", "-m", "25 files"]);

    let big_bd_out = run_cli(&work, &["git", "--json"], None);
    assert_eq!(big_bd_out.status.code(), Some(0));
    let big_bd: Value = serde_json::from_slice(&big_bd_out.stdout).unwrap();
    assert_eq!(big_bd["branch_diff"]["files"], 25);
    assert_eq!(
        big_bd["branch_diff"]["entries"].as_array().unwrap().len(),
        20
    );
    assert_eq!(big_bd["branch_diff"]["truncated"], true);
    assert_eq!(big_bd["branch_diff"]["omitted"], 5);
    assert_eq!(big_bd["truncated"], true);

    // Revert conflict state (REVERT_HEAD)
    fs::write(work.join("conflict.txt"), "v1\n").unwrap();
    run_git(&work, &["add", "conflict.txt"]);
    run_git(&work, &["commit", "-m", "v1"]);
    fs::write(work.join("conflict.txt"), "v2\n").unwrap();
    run_git(&work, &["commit", "-am", "v2"]);
    let v1_sha = String::from_utf8_lossy(
        &Command::new("git")
            .args(["rev-parse", "HEAD~1"])
            .current_dir(&work)
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    fs::write(work.join("conflict.txt"), "v3\n").unwrap();
    run_git(&work, &["commit", "-am", "v3"]);
    let rev = Command::new("git")
        .args(["revert", &v1_sha])
        .current_dir(&work)
        .output()
        .unwrap();
    assert!(!rev.status.success());
    let rev_json: Value =
        serde_json::from_slice(&run_cli(&work, &["git", "--json"], None).stdout).unwrap();
    assert_eq!(rev_json["state"], "revert");
    run_git(&work, &["revert", "--abort"]);

    // Bisect state (BISECT_LOG)
    run_git(&work, &["bisect", "start", "HEAD", "HEAD~2"]);
    let bis_json: Value =
        serde_json::from_slice(&run_cli(&work, &["git", "--json"], None).stdout).unwrap();
    assert_eq!(bis_json["state"], "bisect");
    run_git(&work, &["bisect", "reset"]);
}

#[test]
fn git_plain_text_renders_all_states_and_section_overflows() {
    // 1. Unborn plain text
    let tmp_unborn = TempDir::new().unwrap();
    let unborn = tmp_unborn.path().join("unborn");
    fs::create_dir_all(&unborn).unwrap();
    run_git(&unborn, &["init", "-b", "master"]);
    let unborn_txt = String::from_utf8_lossy(&run_cli(&unborn, &["git"], None).stdout).to_string();
    assert!(unborn_txt.contains("branch: master (unborn) state=clean"));

    // 2. Detached plain text
    let (_tmp, work, _bare) = init_repo_with_origin();
    run_git(&work, &["checkout", "--detach", "HEAD"]);
    let det_txt = String::from_utf8_lossy(&run_cli(&work, &["git"], None).stdout).to_string();
    assert!(det_txt.contains("branch: DETACHED ("));

    // 3. Conflicted + diff-stat + UTF-8 filenames overflowing 3600 B and tight --max-bytes
    run_git(&work, &["checkout", "-b", "branch-a", "master"]);
    fs::write(work.join("README.md"), "from a\n").unwrap();
    run_git(&work, &["commit", "-am", "commit a"]);
    run_git(&work, &["checkout", "master"]);
    fs::write(work.join("README.md"), "from master\n").unwrap();
    run_git(&work, &["commit", "-am", "commit master"]);
    let _ = Command::new("git")
        .args(["merge", "branch-a"])
        .current_dir(&work)
        .output()
        .unwrap();

    // Add 35 files with long UTF-8 names so 3600 B buffer overflows across sections
    for i in 0..35 {
        fs::write(
            work.join(format!("中文长文件名_{i:02}_{}.txt", "模块".repeat(35))),
            "x",
        )
        .unwrap();
    }

    let overflow_3600 = run_cli(&work, &["git"], None);
    assert_eq!(overflow_3600.status.code(), Some(0));
    assert!(overflow_3600.stdout.len() <= 3600);
    let txt_3600 = String::from_utf8(overflow_3600.stdout).unwrap();
    assert!(txt_3600.contains("conflicted:\n  README.md"));
    assert!(txt_3600.contains("diff-stat:"));
    assert!(txt_3600.contains("[truncated: +"), "got:\n{txt_3600}");

    // Tight --max-bytes clipping multi-byte UTF-8 file paths produces valid UTF-8
    for budget in [150usize, 260, 420] {
        let out = run_cli(&work, &["git", "--max-bytes", &budget.to_string()], None);
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stdout.len() <= budget);
        let s = String::from_utf8(out.stdout).expect("stdout must be valid UTF-8");
        assert!(s.contains("[truncated: +"), "budget {budget} got:\n{s}");
    }
    run_git(&work, &["merge", "--abort"]);
}

#[test]
fn git_stale_origin_head_unrelated_history_signature_optional_locks_and_gone_upstream() {
    use std::collections::BTreeSet;

    // 1. Stale origin/HEAD pointing at a deleted remote branch returns branch_diff: null (exit 0)
    {
        let (_tmp, work, bare) = init_repo_with_origin();
        run_git(&work, &["checkout", "-b", "feat/stale-origin"]);
        fs::write(work.join("feat.txt"), "hello\n").unwrap();
        run_git(&work, &["add", "feat.txt"]);
        run_git(&work, &["commit", "-m", "feat commit"]);

        // Simulate deleted remote default branch while symbolic origin/HEAD still points to it
        let _ = bare;
        run_git(&work, &["update-ref", "-d", "refs/remotes/origin/master"]);

        let out = run_cli(&work, &["git", "--json"], None);
        assert_eq!(
            out.status.code(),
            Some(0),
            "stale origin/HEAD failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["branch"], "feat/stale-origin");
        assert!(
            j["branch_diff"].is_null(),
            "expected branch_diff: null when origin/HEAD target is missing, got: {j:?}"
        );
    }

    // 2. Orphan branch with unrelated history returns branch_diff: null while origin/HEAD is valid
    {
        let (_tmp, work, _bare) = init_repo_with_origin();
        run_git(&work, &["checkout", "--orphan", "orphan/unrelated"]);
        run_git(&work, &["rm", "-rf", "."]);
        fs::write(work.join("orphan.txt"), "unrelated\n").unwrap();
        run_git(&work, &["add", "orphan.txt"]);
        run_git(&work, &["commit", "-m", "orphan initial"]);

        let out = run_cli(&work, &["git", "--json"], None);
        assert_eq!(
            out.status.code(),
            Some(0),
            "orphan unrelated branch failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["branch"], "orphan/unrelated");
        assert!(
            j["branch_diff"].is_null(),
            "expected branch_diff: null on unrelated history, got: {j:?}"
        );
    }

    // 3. log.showSignature=true does not corrupt parsed commits & GIT_OPTIONAL_LOCKS=0 skips .git/index.lock
    {
        let (_tmp, work, _bare) = init_repo_with_origin();
        run_git(&work, &["config", "log.showSignature", "true"]);
        fs::write(work.join("README.md"), "modified after index\n").unwrap();
        let lock_path = work.join(".git/index.lock");
        fs::write(&lock_path, "held by concurrent writer\n").unwrap();

        let out = run_cli(&work, &["git", "--json"], None);
        assert_eq!(out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["commits"][0]["subject"], "initial commit");
        assert!(
            lock_path.exists(),
            "existing index.lock must remain untouched"
        );
    }

    // Verify SubprocessGitRunner exports GIT_OPTIONAL_LOCKS=0
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().unwrap();
        let log_file = dir.path().join("env.log");
        let fake_git = dir.path().join("git");
        fs::write(
            &fake_git,
            format!(
                "#!/bin/bash\nprintf 'GIT_OPTIONAL_LOCKS=%s\\n' \"${{GIT_OPTIONAL_LOCKS:-unset}}\" >> \"{}\"\n",
                log_file.display()
            ),
        )
        .unwrap();
        let mut perms = fs::metadata(&fake_git).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_git, perms).unwrap();

        let orig_path = std::env::var_os("PATH").unwrap_or_default();
        let patched_path = format!(
            "{}:{}",
            dir.path().to_string_lossy(),
            orig_path.to_string_lossy()
        );
        let out = Command::new(bin())
            .args(["git"])
            .current_dir(dir.path())
            .env("PATH", patched_path)
            .output()
            .unwrap();
        // Fake git prints empty stdout -> rev-parse exits 0 -> fails on missing lines, having run git once
        assert_ne!(out.status.code(), Some(0));
        let logged = fs::read_to_string(&log_file).unwrap();
        assert!(logged.contains("GIT_OPTIONAL_LOCKS=0"), "got:\n{logged}");
    }

    // 4. Gone upstream prints "(gone)" instead of "(+0 -0)" and preserves exact Spec AC-2 JSON keys
    {
        let (_tmp, work, _bare) = init_repo_with_origin();
        run_git(&work, &["checkout", "-b", "feat/gone-up"]);
        fs::write(work.join("g.txt"), "g\n").unwrap();
        run_git(&work, &["add", "g.txt"]);
        run_git(&work, &["commit", "-m", "gone branch"]);
        run_git(&work, &["push", "-u", "origin", "feat/gone-up"]);
        run_git(&work, &["push", "origin", "--delete", "feat/gone-up"]);
        run_git(&work, &["fetch", "--prune", "origin"]);

        let txt_out = run_cli(&work, &["git"], None);
        assert_eq!(txt_out.status.code(), Some(0));
        let txt = String::from_utf8_lossy(&txt_out.stdout);
        assert!(
            txt.contains("upstream: origin/feat/gone-up (gone)"),
            "expected (gone) indicator, got:\n{txt}"
        );
        assert!(
            !txt.contains("origin/feat/gone-up (+0 -0)"),
            "gone upstream must not look in-sync (+0 -0):\n{txt}"
        );

        let json_out = run_cli(&work, &["git", "--json"], None);
        assert_eq!(json_out.status.code(), Some(0));
        let j: Value = serde_json::from_slice(&json_out.stdout).unwrap();
        assert_eq!(j["upstream"], "origin/feat/gone-up");
        let keys: BTreeSet<&str> = j.as_object().unwrap().keys().map(String::as_str).collect();
        let expected: BTreeSet<&str> = [
            "worktree_root",
            "is_linked_worktree",
            "branch",
            "detached",
            "head",
            "upstream",
            "ahead",
            "behind",
            "state",
            "counts",
            "conflicted",
            "files",
            "diff_stat",
            "branch_diff",
            "commits",
            "truncated",
            "omitted",
        ]
        .into_iter()
        .collect();
        assert_eq!(keys, expected);
    }
}

#[test]
fn git_broken_pipe_exits_zero_and_scrubs_escape_bytes() {
    use std::process::Stdio;

    // 1. ANSI escape sequences in commit subject are scrubbed in plain text output
    let (_tmp, work, _bare) = init_repo_with_origin();
    run_git(
        &work,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "feat: \x1b[31mred\x1b[0m \x1b]0;title\x07clean",
        ],
    );
    let txt_out = run_cli(&work, &["git"], None);
    assert_eq!(txt_out.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&txt_out.stdout);
    assert!(!txt.contains('\x1b'), "escape sequence leaked:\n{txt}");
    assert!(!txt.contains('\x07'), "BEL leaked:\n{txt}");
    assert!(txt.contains("feat: red clean"), "got:\n{txt}");

    // 2. BrokenPipe when stdout reader closes early exits 0 without panicking
    let mut child = Command::new(bin())
        .args(["git"])
        .current_dir(&work)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let res = child.wait_with_output().unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "BrokenPipe should exit 0, stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let err_txt = String::from_utf8_lossy(&res.stderr);
    assert!(
        !err_txt.contains("panicked"),
        "unexpected panic:\n{err_txt}"
    );
}
