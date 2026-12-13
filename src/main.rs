use std::io::Write;
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use vcs_brief::cli::{Cli, Commands};
use vcs_brief::doctor::run_doctor;
use vcs_brief::error::AppError;
use vcs_brief::format::{format_doctor_text, format_git_text, format_pr_text};
use vcs_brief::gh::{collect_pr_brief, SubprocessGhRunner};
use vcs_brief::git::{collect_git_brief, SubprocessGitRunner};

fn write_stdout(text: &str) -> Result<(), AppError> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(AppError::Runtime(format!("stdout write failed: {err}"))),
    }
}

fn run() -> Result<i32, AppError> {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(err) => {
            let code = if err.use_stderr() { 2 } else { 0 };
            if err.use_stderr() {
                let _ = err.print();
            } else {
                write_stdout(&err.render().to_string())?;
            }
            return Ok(code);
        }
    };

    let Some(command) = cli.command else {
        let mut cmd = Cli::command();
        let help = cmd.render_help().to_string();
        write_stdout(&format!("{help}\n"))?;
        return Ok(0);
    };

    match command {
        Commands::Git(args) => {
            let runner = SubprocessGitRunner;
            let brief = collect_git_brief(&args, &runner)?;
            if args.json {
                let json = serde_json::to_string_pretty(&brief)
                    .map_err(|err| AppError::Runtime(format!("json encode failed: {err}")))?;
                write_stdout(&format!("{json}\n"))?;
            } else {
                write_stdout(&format_git_text(&brief, args.max_bytes))?;
            }
            Ok(0)
        }
        Commands::Pr(args) => {
            let runner = SubprocessGhRunner;
            let brief = collect_pr_brief(&args, &runner)?;
            if args.json {
                let json = serde_json::to_string_pretty(&brief)
                    .map_err(|err| AppError::Runtime(format!("json encode failed: {err}")))?;
                write_stdout(&format!("{json}\n"))?;
            } else {
                write_stdout(&format_pr_text(&brief, args.max_bytes))?;
            }
            Ok(0)
        }
        Commands::Doctor(args) => {
            let report = run_doctor()?;
            if args.json {
                let json = serde_json::to_string_pretty(&report)
                    .map_err(|err| AppError::Runtime(format!("json encode failed: {err}")))?;
                write_stdout(&format!("{json}\n"))?;
            } else {
                write_stdout(&format_doctor_text(&report))?;
            }
            Ok(if report.has_failures() { 1 } else { 0 })
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(err.exit_code() as u8)
        }
    }
}
