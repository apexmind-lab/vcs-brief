use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn release_workflows_define_expected_tags_targets_and_assets() {
    let wf_dir = repo_root().join(".github/workflows");

    let linux = fs::read_to_string(wf_dir.join("publish-linux-vcs-brief.yml")).unwrap();
    assert!(linux.contains("\"linux-*\""));
    assert!(linux.contains("x86_64-unknown-linux-musl"));
    assert!(linux.contains("vcs-brief-x86_64-unknown-linux-musl"));
    assert!(linux.contains("gh release create \"$TAG\" \"$ASSET_PATH\""));
    assert!(linux.contains("--latest\n") || linux.contains("--latest "));
    assert!(!linux.contains("--latest=false"));

    let windows = fs::read_to_string(wf_dir.join("publish-windows-vcs-brief.yml")).unwrap();
    assert!(windows.contains("\"windows-*\""));
    assert!(windows.contains("x86_64-pc-windows-msvc"));
    assert!(windows.contains("vcs-brief-x86_64-pc-windows-msvc.exe"));
    assert!(windows.contains("--latest=false"));

    let macos = fs::read_to_string(wf_dir.join("publish-macos-vcs-brief.yml")).unwrap();
    assert!(macos.contains("\"macos-*\""));
    assert!(macos.contains("aarch64-apple-darwin"));
    assert!(macos.contains("x86_64-apple-darwin"));
    assert!(macos.contains("vcs-brief-aarch64-apple-darwin"));
    assert!(macos.contains("vcs-brief-x86_64-apple-darwin"));
    assert!(macos.contains("--latest=false"));

    let ci = fs::read_to_string(wf_dir.join("ci.yml")).unwrap();
    assert!(ci.contains("cargo fmt --check"));
    assert!(ci.contains("cargo clippy --all-targets -- -D warnings"));
    assert!(ci.contains("cargo test"));
    assert!(ci.contains("cargo build --release --locked"));
}
