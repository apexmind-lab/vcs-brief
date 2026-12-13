use std::fs;
use std::path::Path;
use std::process::Command;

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
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn e2e_full_cli_journey_git_pr_doctor() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "master"]);
    fs::write(repo.join("lib.rs"), "pub fn ok() {}\n").unwrap();
    run_git(&repo, &["add", "lib.rs"]);
    run_git(&repo, &["commit", "-m", "init"]);

    let wt = repo.join(".work/feat-e2e");
    run_git(
        &repo,
        &["worktree", "add", "-b", "feat/e2e", wt.to_str().unwrap()],
    );
    fs::write(wt.join("lib.rs"), "pub fn ok() -> bool { true }\n").unwrap();

    // 1. vcs-brief git in linked worktree
    let git_out = Command::new(bin())
        .args(["git"])
        .current_dir(&wt)
        .output()
        .unwrap();
    assert_eq!(git_out.status.code(), Some(0));
    assert!(git_out.stdout.len() <= 3600);
    let git_txt = String::from_utf8_lossy(&git_out.stdout);
    assert!(git_txt.contains("feat/e2e"));
    assert!(git_txt.contains("[linked-worktree]"));

    // 2. vcs-brief doctor with real git + stub gh (unix shell stub)
    #[cfg(unix)]
    {
        use serde_json::Value;
        use std::os::unix::fs::PermissionsExt;

        let stub = TempDir::new().unwrap();
        let real_git = Command::new("which").arg("git").output().unwrap();
        let real_git_path = String::from_utf8_lossy(&real_git.stdout).trim().to_string();
        std::os::unix::fs::symlink(&real_git_path, stub.path().join("git")).unwrap();
        let gh = stub.path().join("gh");
        fs::write(
            &gh,
            r#"#!/bin/bash
case "${1:-}/${2:-}" in
  --version/) echo "gh version 2.99.0" ;;
  auth/status) echo "Logged in"; exit 0 ;;
  pr/view) echo '{"number":7,"url":"https://github.com/acme/e2e/pull/7"}' ;;
  api/graphql) echo '{"data":{"repository":{"pullRequest":{"number":7,"url":"https://github.com/acme/e2e/pull/7","title":"E2E PR","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","baseRefName":"master","headRefName":"feat/e2e","reviewDecision":null,"reviews":{"nodes":[]},"reviewThreads":{"nodes":[]},"comments":{"nodes":[]},"commits":{"nodes":[]}}}}}' ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        let mut perms = fs::metadata(&gh).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&gh, perms).unwrap();

        let doc = Command::new(bin())
            .args(["doctor"])
            .current_dir(&wt)
            .env("PATH", stub.path())
            .output()
            .unwrap();
        assert_eq!(doc.status.code(), Some(0));

        let pr = Command::new(bin())
            .args(["pr", "--json"])
            .current_dir(&wt)
            .env("PATH", stub.path())
            .output()
            .unwrap();
        assert_eq!(pr.status.code(), Some(0));
        let pr_j: Value = serde_json::from_slice(&pr.stdout).unwrap();
        assert_eq!(pr_j["number"], 7);
        assert_eq!(pr_j["repo"], "acme/e2e");
    }
}
