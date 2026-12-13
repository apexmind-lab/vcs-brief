use vcs_brief::ansi::{clean_log, sanitize_terminal_text};

#[test]
fn clean_log_handles_esc_before_multibyte_utf8_and_lossy_bytes() {
    assert_eq!(clean_log("prefix\x1bé-ok"), "prefixé-ok");
    assert_eq!(clean_log("prefix\x1b测试-ok"), "prefix测试-ok");
    assert_eq!(clean_log("prefix\x1b🦀-ok"), "prefix🦀-ok");
    assert_eq!(clean_log("prefix\x1b\u{FFFD}-ok"), "prefix\u{FFFD}-ok");

    // Mirrors `fetch_failed_check_logs` applying `String::from_utf8_lossy` to raw stdout.
    let lossy = String::from_utf8_lossy(b"\x1b[31merr\x1b[0m: \x1b\xff\xfeend\n");
    assert_eq!(clean_log(&lossy), "err: \u{FFFD}\u{FFFD}end\n");
}

#[test]
fn clean_log_handles_truncated_sequences_two_byte_esc_dcs_nf_c1_and_trailing_cr() {
    assert_eq!(clean_log("trailing\x1b"), "trailing");
    assert_eq!(clean_log("unterminated\x1b[31;1"), "unterminated");
    assert_eq!(
        clean_log("unterminated\x1b]8;;https://example.com"),
        "unterminated"
    );
    assert_eq!(clean_log("\x1bMline1\n\x1b7kept\x1b8\x1bc"), "line1\nkept");
    assert_eq!(
        clean_log("\x1b(B\x1bP1$q\x1b\\\x1b_apc\u{009C}ok\u{009B}31m!"),
        "ok!"
    );
    assert_eq!(clean_log("keep\nprogress 50%\r"), "keep\nprogress 50%");
    assert_eq!(clean_log("step 1\rstep 2\r\r\nnext"), "step 2\nnext");
    assert_eq!(
        sanitize_terminal_text("fix\x1b[31m:\x1b[0m\tbug\x07\nend"),
        "fix: bug end"
    );
}
