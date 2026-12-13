use std::process::Command;

use serde::Serialize;

use crate::error::AppError;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum CheckStatus {
    Pass,
    Fail,
    Warn,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DoctorCheckEntry {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DoctorReport {
    pub version: String,
    pub checks: Vec<DoctorCheckEntry>,
}

impl DoctorReport {
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| c.status == CheckStatus::Fail)
    }
}

pub fn run_doctor() -> Result<DoctorReport, AppError> {
    let mut checks = Vec::new();
    checks.push(check_binary("git", &["--version"]));
    let gh_check = check_binary("gh", &["--version"]);
    let gh_ok = gh_check.status == CheckStatus::Pass;
    checks.push(gh_check);

    if gh_ok {
        checks.push(check_gh_auth());
    } else {
        checks.push(DoctorCheckEntry {
            name: "gh auth status".to_string(),
            status: CheckStatus::Warn,
            detail: "skipped (gh unavailable)".to_string(),
        });
    }

    Ok(DoctorReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        checks,
    })
}

fn check_binary(bin: &str, args: &[&str]) -> DoctorCheckEntry {
    match Command::new(bin).args(args).output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let detail = stdout.lines().next().unwrap_or("ok").trim().to_string();
            DoctorCheckEntry {
                name: bin.to_string(),
                status: CheckStatus::Pass,
                detail,
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            DoctorCheckEntry {
                name: bin.to_string(),
                status: CheckStatus::Fail,
                detail: if stderr.is_empty() {
                    format!("exited {}", out.status.code().unwrap_or(1))
                } else {
                    stderr
                },
            }
        }
        Err(err) => DoctorCheckEntry {
            name: bin.to_string(),
            status: CheckStatus::Fail,
            detail: format!("not found ({err})"),
        },
    }
}

fn check_gh_auth() -> DoctorCheckEntry {
    match Command::new("gh").args(["auth", "status"]).output() {
        Ok(out) if out.status.success() => DoctorCheckEntry {
            name: "gh auth status".to_string(),
            status: CheckStatus::Pass,
            detail: "authenticated".to_string(),
        },
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first = stderr
                .lines()
                .chain(stdout.lines())
                .find(|l| !l.trim().is_empty())
                .unwrap_or("not authenticated")
                .trim()
                .to_string();
            DoctorCheckEntry {
                name: "gh auth status".to_string(),
                status: CheckStatus::Warn,
                detail: first,
            }
        }
        Err(err) => DoctorCheckEntry {
            name: "gh auth status".to_string(),
            status: CheckStatus::Warn,
            detail: format!("failed to run gh auth status ({err})"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_report_has_failures_distinguishes_warn_from_fail() {
        let warn_report = DoctorReport {
            version: "0.1.0".to_string(),
            checks: vec![
                DoctorCheckEntry {
                    name: "git".to_string(),
                    status: CheckStatus::Pass,
                    detail: "git 2.47".to_string(),
                },
                DoctorCheckEntry {
                    name: "gh auth status".to_string(),
                    status: CheckStatus::Warn,
                    detail: "skipped (gh unavailable)".to_string(),
                },
            ],
        };
        assert!(!warn_report.has_failures());

        let fail_report = DoctorReport {
            version: "0.1.0".to_string(),
            checks: vec![DoctorCheckEntry {
                name: "gh".to_string(),
                status: CheckStatus::Fail,
                detail: "exited 2".to_string(),
            }],
        };
        assert!(fail_report.has_failures());
    }

    #[test]
    fn check_binary_reports_missing_binary_as_fail() {
        let entry = check_binary("vcs-brief-missing-binary-check-9999", &["--version"]);
        assert_eq!(entry.status, CheckStatus::Fail);
        assert!(entry.detail.contains("not found"));
    }

    #[cfg(unix)]
    #[test]
    fn check_binary_reports_nonzero_exit_with_and_without_stderr() {
        let with_err = check_binary("sh", &["-c", "echo 'broken binary' >&2; exit 3"]);
        assert_eq!(with_err.status, CheckStatus::Fail);
        assert_eq!(with_err.detail, "broken binary");

        let no_err = check_binary("sh", &["-c", "exit 7"]);
        assert_eq!(no_err.status, CheckStatus::Fail);
        assert_eq!(no_err.detail, "exited 7");
    }
}
