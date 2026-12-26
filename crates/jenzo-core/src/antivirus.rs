//! Post-download antivirus scan hook.

use crate::settings::{Antivirus, AntivirusKind};
use std::path::{Path, PathBuf};
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "result", rename_all = "lowercase")]
pub enum ScanResult {
    Clean,
    Infected {
        detail: String,
    },
    /// Scanner missing or crashed — the file is left untouched.
    Error {
        detail: String,
    },
    Skipped,
}

/// Locate the scanner for the configured kind.
fn scanner(cfg: &Antivirus) -> Option<(PathBuf, Vec<String>)> {
    let kind = match cfg.kind {
        AntivirusKind::Auto if cfg!(windows) => AntivirusKind::Defender,
        AntivirusKind::Auto => AntivirusKind::ClamAv,
        k => k,
    };
    match kind {
        AntivirusKind::Defender => defender_path().map(|p| {
            (
                p,
                [
                    "-Scan",
                    "-ScanType",
                    "3",
                    "-File",
                    "{file}",
                    "-DisableRemediation",
                ]
                .map(String::from)
                .to_vec(),
            )
        }),
        AntivirusKind::ClamAv => find_in_path(if cfg!(windows) {
            "clamscan.exe"
        } else {
            "clamscan"
        })
        .map(|p| (p, ["--no-summary", "{file}"].map(String::from).to_vec())),
        AntivirusKind::Custom => (!cfg.command.trim().is_empty())
            .then(|| (PathBuf::from(cfg.command.trim()), split_args(&cfg.args))),
        AntivirusKind::Auto => None,
    }
}

fn defender_path() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    // The platform folder holds the most recent engine; fall back to the classic location.
    let platform = Path::new(r"C:\ProgramData\Microsoft\Windows Defender\Platform");
    let newest = std::fs::read_dir(platform)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("MpCmdRun.exe"))
        .filter(|p| p.exists())
        .max();
    newest.or_else(|| {
        Some(PathBuf::from(
            r"C:\Program Files\Windows Defender\MpCmdRun.exe",
        ))
        .filter(|p| p.exists())
    })
}

fn find_in_path(exe: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(exe))
            .find(|p| p.is_file())
    })
}

/// Split a command-line argument string, honoring double quotes.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has_token = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                has_token = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has_token {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

pub fn should_scan(cfg: &Antivirus, file: &Path) -> bool {
    if !cfg.enabled {
        return false;
    }
    if cfg.extensions.is_empty() {
        return true;
    }
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    cfg.extensions
        .iter()
        .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
}

pub fn validate(cfg: &Antivirus) -> anyhow::Result<()> {
    if cfg.enabled && matches!(cfg.kind, AntivirusKind::Custom) {
        anyhow::ensure!(
            !cfg.command.trim().is_empty() && !cfg.command.contains(['\0', '\n', '\r']),
            "Choose a scanner executable"
        );
        anyhow::ensure!(
            !cfg.args.contains(['\0', '\n', '\r'])
                && cfg.args.matches('"').count().is_multiple_of(2),
            "Invalid scanner arguments"
        );
        anyhow::ensure!(
            split_args(&cfg.args).iter().any(|s| s.contains("{file}")),
            "Scanner arguments must include {{file}}"
        );
    }
    Ok(())
}

pub async fn scan(cfg: &Antivirus, file: &Path) -> ScanResult {
    if !should_scan(cfg, file) {
        return ScanResult::Skipped;
    }
    if let Err(e) = validate(cfg) {
        return ScanResult::Error {
            detail: e.to_string(),
        };
    }
    let Some((exe, args)) = scanner(cfg) else {
        return ScanResult::Error {
            detail: "No antivirus scanner found".into(),
        };
    };
    let file_str = file.to_string_lossy();
    let args: Vec<String> = args
        .into_iter()
        .map(|a| a.replace("{file}", &file_str))
        .collect();
    let mut cmd = Command::new(&exe);
    cmd.args(&args)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    match tokio::time::timeout(std::time::Duration::from_secs(120), cmd.status()).await {
        Err(_) => ScanResult::Error {
            detail: "Scanner timed out after 120 seconds".into(),
        },
        Ok(Err(e)) => ScanResult::Error {
            detail: e.to_string(),
        },
        Ok(Ok(status)) => {
            let detail = format!("Scanner returned {status}");
            match status.code() {
                Some(0) => ScanResult::Clean,
                Some(1) if !is_defender(&exe) => ScanResult::Infected { detail },
                Some(2) if is_defender(&exe) => ScanResult::Infected { detail },
                _ => ScanResult::Error { detail },
            }
        }
    }
}

fn is_defender(exe: &Path) -> bool {
    exe.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("MpCmdRun.exe"))
}

/// Disable direct execution without overwriting an existing path or crossing a filesystem.
pub(crate) fn quarantine(path: &Path) -> std::io::Result<PathBuf> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::other("Not a regular file"));
    }
    let target = path.with_file_name(format!("{}.jdm-quarantine", uuid::Uuid::new_v4()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(path, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_split_with_quotes() {
        assert_eq!(
            split_args(r#"--scan "{file}" -x"#),
            vec!["--scan", "{file}", "-x"]
        );
        assert_eq!(split_args(r#""a b" """#), vec!["a b", ""]);
    }

    #[test]
    fn validate_scanner_args() {
        let mut cfg = Antivirus {
            enabled: true,
            kind: AntivirusKind::Custom,
            command: "scanner".into(),
            ..Default::default()
        };
        for bad in ["--help", "\"{file}", "{file}\n"] {
            cfg.args = bad.into();
            assert!(validate(&cfg).is_err());
        }
        cfg.args = "--scan \"{file}\"".into();
        assert!(validate(&cfg).is_ok());
    }

    #[test]
    fn quarantine_retains_bytes_with_inert_extension() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("test.bin");
        std::fs::write(&file, b"fixture").unwrap();
        let target = quarantine(&file).unwrap();
        assert!(!file.exists());
        assert_eq!(std::fs::read(target).unwrap(), b"fixture");
    }

    #[test]
    fn extension_filter() {
        let cfg = Antivirus {
            enabled: true,
            extensions: vec!["exe".into(), ".msi".into()],
            ..Default::default()
        };
        assert!(should_scan(&cfg, Path::new("x/setup.EXE")));
        assert!(should_scan(&cfg, Path::new("x/setup.msi")));
        assert!(!should_scan(&cfg, Path::new("x/movie.mp4")));
    }
}
