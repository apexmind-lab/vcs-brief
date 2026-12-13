use std::fs;
use std::path::PathBuf;
use std::process::Command;

const VARIANT_OPENCODE: &str = "<!-- variant:opencode -->";
const VARIANT_DEFAULT: &str = "<!-- variant:claude,antigravity,muse,grok,cursor,agents,codex -->";
const VARIANT_CLOSE: &str = "<!-- /variant -->";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_vcs-brief")
}

fn parse_variant_blocks<'a>(
    body: &'a str,
    expected_open_tags: &[&str],
) -> Result<Vec<(&'a str, &'a str)>, String> {
    let mut blocks = Vec::new();
    let mut cursor = body;
    while !cursor.trim().is_empty() {
        let trimmed = cursor.trim_start();
        if !trimmed.starts_with("<!-- variant:") {
            return Err(format!(
                "unexpected content outside variant blocks: {}",
                trimmed.lines().next().unwrap_or("")
            ));
        }
        let open_end = trimmed
            .find("-->")
            .ok_or_else(|| "unterminated variant opening tag".to_string())?
            + "-->".len();
        let open_tag = &trimmed[..open_end];
        let after_open = &trimmed[open_end..];
        let close_idx = after_open
            .find(VARIANT_CLOSE)
            .ok_or_else(|| format!("missing closing {VARIANT_CLOSE} for {open_tag}"))?;
        let inner = &after_open[..close_idx];
        if inner.contains("<!-- variant:") {
            return Err(format!(
                "nested or unclosed variant before {VARIANT_CLOSE} in {open_tag}"
            ));
        }
        let trimmed_inner = inner.trim();
        if trimmed_inner.is_empty() {
            return Err(format!("empty variant block for {open_tag}"));
        }
        blocks.push((open_tag, trimmed_inner));
        cursor = &after_open[close_idx + VARIANT_CLOSE.len()..];
    }

    if blocks.len() != expected_open_tags.len() {
        return Err(format!(
            "expected {} variant blocks, found {}",
            expected_open_tags.len(),
            blocks.len()
        ));
    }
    for expected in expected_open_tags {
        if !blocks.iter().any(|(tag, _)| tag == expected) {
            return Err(format!("missing variant block {expected}"));
        }
    }
    Ok(blocks)
}

fn validate_skill_pack_contract(content: &str) -> Result<(), String> {
    let normalized = content.replace("\r\n", "\n");
    let after_start = normalized
        .strip_prefix("---\n")
        .ok_or_else(|| "frontmatter must start with ---".to_string())?;
    let (fm, body) = after_start
        .split_once("\n---\n")
        .ok_or_else(|| "frontmatter closing --- and body must exist".to_string())?;

    if !fm.lines().any(|l| l.trim() == "name: vcs-brief") {
        return Err("frontmatter must specify `name: vcs-brief`".to_string());
    }

    let desc_en = fm
        .lines()
        .find_map(|l| l.strip_prefix("description:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "description required".to_string())?;
    let desc_cn = fm
        .lines()
        .find_map(|l| l.strip_prefix("description@opencode:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "description@opencode required".to_string())?;

    if desc_en.contains(": ") {
        return Err("description must not contain ': '".to_string());
    }
    if desc_cn.contains(": ") {
        return Err("description@opencode must not contain ': '".to_string());
    }

    if body.contains("--max-bytes") {
        return Err("SKILL.md must not duplicate CLI flag tables".to_string());
    }
    if body.contains("\"worktree_root\"") {
        return Err("SKILL.md must not duplicate JSON schemas".to_string());
    }

    let blocks = parse_variant_blocks(body, &[VARIANT_OPENCODE, VARIANT_DEFAULT])?;
    for (tag, block) in blocks {
        let heading = if tag == VARIANT_OPENCODE {
            "## 成功路径"
        } else {
            "## Success Path"
        };
        for needle in [
            "# vcs-brief",
            heading,
            "vcs-brief --help",
            "vcs-brief git --help",
            "vcs-brief pr --help",
            "vcs-brief doctor --help",
        ] {
            if !block.contains(needle) {
                return Err(format!("variant {tag} missing required pointer `{needle}`"));
            }
        }
        let without_subcommand_helps = block
            .replace("vcs-brief git --help", "")
            .replace("vcs-brief pr --help", "")
            .replace("vcs-brief doctor --help", "");
        for cmd in ["vcs-brief git", "vcs-brief pr", "vcs-brief doctor"] {
            if !without_subcommand_helps.contains(cmd) {
                return Err(format!(
                    "variant {tag} missing command usage pointer `{cmd}`"
                ));
            }
        }
    }

    Ok(())
}

#[test]
fn skill_pack_contract_rejects_unclosed_or_incomplete_variants() {
    let valid = fs::read_to_string(repo_root().join("skills/vcs-brief/SKILL.md")).unwrap();
    validate_skill_pack_contract(&valid).expect("repo SKILL.md should pass contract");

    let (before_en, _) = valid
        .split_once(VARIANT_DEFAULT)
        .expect("default variant tag must exist");

    let missing_closing_en = format!("{before_en}{VARIANT_DEFAULT}\n# vcs-brief\n");
    assert!(
        validate_skill_pack_contract(&missing_closing_en).is_err(),
        "missing closing tag on English variant must fail"
    );

    let missing_closing_cn = valid.replacen(VARIANT_CLOSE, "", 1);
    assert!(
        validate_skill_pack_contract(&missing_closing_cn).is_err(),
        "missing closing tag on opencode variant must fail"
    );

    let empty_en = format!("{before_en}{VARIANT_DEFAULT}\n{VARIANT_CLOSE}\n");
    assert!(
        validate_skill_pack_contract(&empty_en).is_err(),
        "empty English variant block must fail"
    );

    let incomplete_en = format!(
        "{before_en}{VARIANT_DEFAULT}\n# vcs-brief\n\n## Success Path\n\n1. Run `vcs-brief git` (see `vcs-brief git --help`).\n{VARIANT_CLOSE}\n"
    );
    assert!(
        validate_skill_pack_contract(&incomplete_en).is_err(),
        "incomplete English variant block missing pr/doctor/root help must fail"
    );
}

#[test]
fn skill_pack_matches_bilingual_and_tool_manual_contracts() {
    let skill_path = repo_root().join("skills/vcs-brief/SKILL.md");
    let content = fs::read_to_string(&skill_path).unwrap();

    validate_skill_pack_contract(&content).unwrap_or_else(|err| panic!("{err}"));

    // README install and verify instructions
    let readme = fs::read_to_string(repo_root().join("README.md")).unwrap();
    assert!(readme.contains("al install https://github.com/apexmind-lab/vcs-brief.git"));
    assert!(readme.contains("gh release list --repo apexmind-lab/vcs-brief"));
    assert!(readme.contains("gh release download"));
    for asset in [
        "vcs-brief-x86_64-unknown-linux-musl",
        "vcs-brief-aarch64-apple-darwin",
        "vcs-brief-x86_64-apple-darwin",
        "vcs-brief-x86_64-pc-windows-msvc.exe",
    ] {
        assert!(readme.contains(asset), "README missing asset {asset}");
    }
    assert!(readme.contains("cargo install --path . --root ~/.local"));
    assert!(readme.contains("vcs-brief doctor"));

    // --help parity across subcommands
    for args in [
        vec!["--help"],
        vec!["git", "--help"],
        vec!["pr", "--help"],
        vec!["doctor", "--help"],
    ] {
        let out = Command::new(bin()).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "failed for {:?}", args);
        let help_txt = String::from_utf8_lossy(&out.stdout);
        assert!(help_txt.contains("Usage:"), "missing Usage in {:?}", args);
    }

    // Smoke-check al install rendering compatibility if `al` is available on PATH
    assert!(!al_cli_available(bin()));
    assert!(!al_cli_available("vcs-brief-nonexistent-al-binary"));
    if al_cli_available("al") {
        let tmp = tempfile::TempDir::new().unwrap();
        let dest = tmp.path().join("dest");
        let al_home = tmp.path().join("al_home");
        fs::create_dir_all(&dest).unwrap();
        let out = Command::new("al")
            .env("AL_HOME", &al_home)
            .args([
                "install",
                repo_root().to_str().unwrap(),
                "--to",
                dest.to_str().unwrap(),
                "--host",
                "claude,opencode",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "al install smoke failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        for (rel_path, expected_desc, expected_heading) in [
            (
                ".claude/skills/vcs-brief/SKILL.md",
                "When orienting a git working tree",
                "## Success Path",
            ),
            (
                ".config/opencode/skills/vcs-brief/SKILL.md",
                "需要一次性查看 git 工作区定向",
                "## 成功路径",
            ),
        ] {
            let rendered = dest.join(rel_path);
            assert!(
                rendered.is_file(),
                "rendered SKILL.md missing at {:?}",
                rendered
            );
            let rendered_txt = fs::read_to_string(&rendered).unwrap();
            assert!(!rendered_txt.contains("<!-- variant:"));
            assert!(!rendered_txt.contains("<!-- /variant -->"));
            assert!(rendered_txt.contains(expected_desc));
            assert!(rendered_txt.contains(expected_heading));
            for needle in [
                "vcs-brief --help",
                "vcs-brief git",
                "vcs-brief pr",
                "vcs-brief doctor",
            ] {
                assert!(
                    rendered_txt.contains(needle),
                    "rendered {:?} missing `{needle}`",
                    rendered
                );
            }
        }
        eprintln!("al install smoke executed for claude and opencode");
    }
}

fn al_cli_available(bin_name: &str) -> bool {
    Command::new(bin_name)
        .arg("--help")
        .output()
        .is_ok_and(|o| {
            let stdout = String::from_utf8_lossy(&o.stdout);
            o.status.success() && stdout.contains("install")
        })
}
