/// Strip ANSI/VT escape sequences (CSI, OSC, DCS, SOS, PM, APC, nF/charset, 2-byte ESC)
/// and resolve `\r` progress overwrites while preserving lines ending in a trailing `\r`.
pub fn clean_log(raw: &str) -> String {
    let stripped = strip_ansi(raw);
    resolve_carriage_returns(&stripped)
}

/// Strip terminal escape sequences and control characters from single-line plain-text git output.
pub fn sanitize_terminal_text(input: &str) -> String {
    let stripped = strip_ansi(input);
    let mut out = String::with_capacity(stripped.len());
    for ch in stripped.chars() {
        match ch {
            '\r' | '\n' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    let consume_csi = |i: &mut usize| {
        while *i < bytes.len() && !(0x40..=0x7E).contains(&bytes[*i]) {
            *i += 1;
        }
        if *i < bytes.len() {
            *i += 1;
        }
    };

    let consume_string_seq = |i: &mut usize| {
        while *i < bytes.len() {
            if bytes[*i] == 0x07 {
                *i += 1;
                break;
            }
            if bytes[*i] == 0x1B && *i + 1 < bytes.len() && bytes[*i + 1] == b'\\' {
                *i += 2;
                break;
            }
            if bytes[*i] == 0xC2 && *i + 1 < bytes.len() && bytes[*i + 1] == 0x9C {
                *i += 2;
                break;
            }
            *i += 1;
        }
    };

    while i < bytes.len() {
        if bytes[i] == 0x1B {
            if i + 1 >= bytes.len() {
                break;
            }
            match bytes[i + 1] {
                // CSI: ESC [ ... (0x40..=0x7E)
                b'[' => {
                    i += 2;
                    consume_csi(&mut i);
                }
                // OSC / DCS / SOS / PM / APC: ESC (]|P|X|^|_) ... (BEL, ESC \, or C1 ST)
                b']' | b'P' | b'X' | b'^' | b'_' => {
                    i += 2;
                    consume_string_seq(&mut i);
                }
                // nF / charset designation sequences: ESC (0x20..=0x2F)+ (0x30..=0x7E)
                0x20..=0x2F => {
                    i += 2;
                    while i < bytes.len() && (0x20..=0x2F).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() && (0x30..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                }
                // Other 2-byte ESC sequence (0x30..=0x7E); otherwise drop bare ESC
                // so multi-byte UTF-8 and C0 controls stay on char boundaries.
                0x30..=0x7E => {
                    i += 2;
                }
                _ => {
                    i += 1;
                }
            }
            continue;
        }

        let ch = input[i..].chars().next().unwrap_or('\0');
        match ch {
            '\u{009B}' => {
                i += ch.len_utf8();
                consume_csi(&mut i);
            }
            '\u{0090}' | '\u{0098}' | '\u{009D}' | '\u{009E}' | '\u{009F}' => {
                i += ch.len_utf8();
                consume_string_seq(&mut i);
            }
            _ => {
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    out
}

fn resolve_carriage_returns(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n");
    let mut lines = Vec::new();
    for raw_line in normalized.split('\n') {
        let trimmed = raw_line.trim_end_matches('\r');
        lines.push(trimmed.rsplit('\r').next().unwrap_or(trimmed));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{clean_log, resolve_carriage_returns, sanitize_terminal_text, strip_ansi};

    #[test]
    fn strips_csi_osc_and_cr_progress() {
        let raw = "\x1b[31merror\x1b[0m: build\r\nstep 1\rstep 2\rstep 3\n\x1b]8;;https://example.com\x07link\x1b]8;;\x07\n";
        assert_eq!(clean_log(raw), "error: build\nstep 3\nlink\n");
    }

    #[test]
    fn preserves_utf8_while_stripping_osc_st() {
        let raw = "\x1b]0;标题\x1b\\ok: 测试\n";
        assert_eq!(clean_log(raw), "ok: 测试\n");
    }

    #[test]
    fn handles_esc_before_multibyte_utf8_and_replacement_char() {
        assert_eq!(clean_log("a\x1béb"), "aéb");
        assert_eq!(clean_log("a\x1b测试b"), "a测试b");
        assert_eq!(clean_log("a\x1b🦀b"), "a🦀b");
        assert_eq!(clean_log("a\x1b\u{FFFD}b"), "a\u{FFFD}b");

        let lossy = String::from_utf8_lossy(b"err: \x1b\xffdone");
        assert_eq!(clean_log(&lossy), "err: \u{FFFD}done");

        assert_eq!(clean_log("a\x1b\nb"), "a\nb");
        assert_eq!(clean_log("a\x1b\x1b[31mb\x1b[0m"), "ab");
    }

    #[test]
    fn strip_ansi_handles_truncated_and_two_byte_esc_sequences() {
        assert_eq!(strip_ansi("\x1b"), "");
        assert_eq!(strip_ansi("ok\x1b"), "ok");
        assert_eq!(strip_ansi("prefix\x1b["), "prefix");
        assert_eq!(strip_ansi("prefix\x1b[38;5;"), "prefix");
        assert_eq!(strip_ansi("prefix\x1b]"), "prefix");
        assert_eq!(strip_ansi("prefix\x1b]0;title"), "prefix");
        assert_eq!(strip_ansi("prefix\x1b]0;title\x1b"), "prefix");
        assert_eq!(strip_ansi("\x1bM\x1b7a\x1b8\x1b=\x1b>\x1bc"), "a");
        assert_eq!(
            strip_ansi("\x1b(B\x1b#8\x1bPfoo\x1b\\ok\x1b_bar\u{009C}!"),
            "ok!"
        );
        assert_eq!(
            strip_ansi("a\u{009B}31mred\u{009D}title\u{009C}end"),
            "aredend"
        );
    }

    #[test]
    fn resolve_carriage_returns_preserves_trailing_cr_and_resolves_overwrites() {
        assert_eq!(resolve_carriage_returns("progress 50%\r"), "progress 50%");
        assert_eq!(
            resolve_carriage_returns("done\nprogress 50%\r"),
            "done\nprogress 50%"
        );
        assert_eq!(
            resolve_carriage_returns("step 1\rstep 2\r\r\nnext"),
            "step 2\nnext"
        );
        assert_eq!(resolve_carriage_returns("\r\r"), "");
        assert_eq!(
            sanitize_terminal_text("bad\x1b]0;title\x07\tsub\n"),
            "bad sub "
        );
    }
}
