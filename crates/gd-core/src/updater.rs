//! Update check. Desktop's `main-process/squirrel-updater.ts` and
//! `ui/lib/update-store.ts` check for, download and install updates; this
//! only checks and tells the user. Downloading and installing are not ported.
//!
//! The release workflow (`.github/workflows/build.yml`) attaches a small
//! `latest.json` manifest to every GitHub Release. The check downloads the
//! one of the latest release and compares its version with this build's.
//! The request is a plain HTTPS GET with the app version in the User-Agent:
//! nothing about the user or their repositories is sent.
//!
//! The download runs the system `curl` (Windows 10 1803 and later ship it),
//! the way git operations run the `git` CLI. curl uses the operating
//! system's certificate store and proxy environment variables, so it works
//! behind TLS-inspecting corporate proxies, and the app needs no TLS stack.

use serde::Deserialize;
use std::process::{Command, Stdio};

/// The manifest of the latest release. GitHub redirects this to the asset of
/// whichever release is marked latest, without using its rate-limited API.
pub const MANIFEST_URL: &str = "https://github.com/tlephan/git-desktop-rs/releases/latest/download/latest.json";

/// The releases page. A manifest's release link must point below it.
pub const RELEASES_URL: &str = "https://github.com/tlephan/git-desktop-rs/releases";

/// Overrides [`MANIFEST_URL`] (an `https://` URL), to test the check against
/// another manifest.
pub const MANIFEST_URL_ENV: &str = "GIT_DESKTOP_UPDATE_URL";

/// How often the automatic check runs while the app stays open.
pub const CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Release notes longer than this are cut.
const MAX_NOTES: usize = 4000;

/// A newer release than the running build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// The release's version, without a leading `v`.
    pub version: String,
    /// The release page.
    pub url: String,
    /// Release notes as plain text; may be empty.
    pub notes: String,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    notes: String,
}

/// This build's version.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_version(v: &str) -> Option<semver::Version> {
    let v = v.trim();
    semver::Version::parse(v.strip_prefix('v').unwrap_or(v)).ok()
}

/// Whether `candidate` is a later version than `current` (semver order, so
/// `0.3.0` is later than `0.3.0-beta`). Unparsable versions are never later.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// Parse and sanitise a manifest. The release link falls back to the
/// releases page unless it points below it, so a tampered manifest can't
/// send the user to another site.
pub fn parse_manifest(text: &str) -> Result<UpdateInfo, String> {
    let m: Manifest = serde_json::from_str(text).map_err(|e| format!("The update information could not be read: {e}"))?;
    let version = parse_version(&m.version).ok_or_else(|| format!("The update information has an invalid version: {:?}", m.version))?.to_string();
    let url = if m.url.starts_with(&format!("{RELEASES_URL}/")) && !m.url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        m.url
    } else {
        RELEASES_URL.to_string()
    };
    let notes: String = m.notes.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_NOTES).collect();
    Ok(UpdateInfo { version, url, notes })
}

fn manifest_url() -> String {
    match std::env::var(MANIFEST_URL_ENV) {
        Ok(u) if u.starts_with("https://") => u,
        _ => MANIFEST_URL.to_string(),
    }
}

/// The curl to run. On Windows the one in System32, so a `curl.exe` in the
/// working directory or early on PATH isn't picked up.
fn curl_program() -> std::path::PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            let p = std::path::Path::new(&root).join("System32").join("curl.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    "curl".into()
}

/// Download the manifest text.
fn fetch_manifest() -> Result<String, String> {
    let mut cmd = Command::new(curl_program());
    // `-q` must come first: it stops curl from reading a ~/.curlrc.
    cmd.args(["-q", "--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "5", "--connect-timeout", "10", "--max-time", "30", "--max-filesize", "65536", "--user-agent"])
        .arg(format!("git-desktop-rs/{}", current_version()))
        .arg(manifest_url())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "curl was not found. Install curl to check for updates, or see the releases page.".to_string()
        } else {
            format!("Could not run curl: {e}")
        }
    })?;
    if out.status.success() {
        return String::from_utf8(out.stdout).map_err(|_| "The update information is not valid text.".to_string());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(match out.status.code() {
        // DNS, connection and timeout failures.
        Some(5 | 6 | 7 | 28 | 35) => format!("Could not reach github.com. Check your network connection or proxy settings.\n\n{stderr}"),
        // HTTP error, most likely 404: the latest release has no manifest.
        Some(22) => format!("No update information was found for the latest release.\n\n{stderr}"),
        _ => format!("The update check failed.\n\n{stderr}"),
    })
}

/// Check for a release newer than this build. Blocking: run it off the UI
/// thread.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let info = parse_manifest(&fetch_manifest()?)?;
    Ok(is_newer(&info.version, current_version()).then_some(info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.4.0", "0.3.0-beta"));
        assert!(is_newer("0.3.0", "0.3.0-beta"));
        assert!(is_newer("v0.3.1", "0.3.0"));
        assert!(is_newer("0.3.0-beta.2", "0.3.0-beta.1"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0-beta"));
        assert!(!is_newer("garbage", "0.3.0"));
        assert!(!is_newer("1.0.0", "garbage"));
    }

    #[test]
    fn parses_manifest() {
        let info = parse_manifest(r#"{"version":"v0.4.0","url":"https://github.com/tlephan/git-desktop-rs/releases/tag/v0.4.0","notes":" Fixes \u0007things\n","pub_date":"2026-12-12T00:00:00Z"}"#).unwrap();
        assert_eq!(info.version, "0.4.0");
        assert_eq!(info.url, "https://github.com/tlephan/git-desktop-rs/releases/tag/v0.4.0");
        assert_eq!(info.notes, "Fixes things");
    }

    #[test]
    fn manifest_url_must_stay_on_releases_page() {
        for url in ["https://evil.example/releases/tag/v1.0.0", "https://github.com/tlephan/git-desktop-rs/releases.evil.example", "https://github.com/tlephan/git-desktop-rs/releases/tag/v1 x", ""] {
            let json = serde_json::json!({ "version": "1.0.0", "url": url }).to_string();
            assert_eq!(parse_manifest(&json).unwrap().url, RELEASES_URL, "{url}");
        }
    }

    #[test]
    fn rejects_bad_manifests() {
        assert!(parse_manifest("not json").is_err());
        assert!(parse_manifest(r#"{"url":"x"}"#).is_err());
        assert!(parse_manifest(r#"{"version":"latest"}"#).is_err());
    }

    #[test]
    fn notes_are_capped() {
        let json = serde_json::json!({ "version": "1.0.0", "notes": "a".repeat(10_000) }).to_string();
        assert_eq!(parse_manifest(&json).unwrap().notes.len(), MAX_NOTES);
    }
}
