//! Port of `app/src/models/repository.ts` (local repositories only).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Per-repository workflow preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowPreferences {
    /// When set, Desktop pushes/pulls the current branch from this remote
    /// instead of the branch's upstream remote.
    #[serde(default)]
    pub preferred_remote: Option<String>,
}

/// A local repository tracked by the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub id: u64,
    /// Absolute path to the working directory.
    pub path: PathBuf,
    /// A user-defined alias shown instead of the folder name.
    #[serde(default)]
    pub alias: Option<String>,
    /// Whether the repository could not be found on disk on last refresh.
    #[serde(default)]
    pub missing: bool,
    #[serde(default)]
    pub workflow_preferences: WorkflowPreferences,
    /// User-chosen group name for the repository list. When unset the list
    /// groups by remote host/owner.
    #[serde(default)]
    pub group: Option<String>,
    /// Last time the repository was selected (ms since epoch); used to sort
    /// the "Recent" group.
    #[serde(default)]
    pub last_opened: Option<i64>,
    /// When the record points at a linked worktree: the repository's main
    /// worktree. Keeps the repository's name stable across worktree switches.
    #[serde(default)]
    pub main_worktree_path: Option<PathBuf>,
}

impl Repository {
    pub fn new(id: u64, path: impl Into<PathBuf>) -> Self {
        Self {
            id,
            path: path.into(),
            alias: None,
            missing: false,
            workflow_preferences: WorkflowPreferences::default(),
            group: None,
            last_opened: None,
            main_worktree_path: None,
        }
    }

    /// The folder name of the repository (of its main worktree when the
    /// record currently points at a linked worktree).
    pub fn name(&self) -> String {
        self.main_worktree_path
            .as_deref()
            .unwrap_or(&self.path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    /// The name shown in the UI (alias, falling back to the folder name).
    pub fn display_name(&self) -> String {
        self.alias.clone().unwrap_or_else(|| self.name())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Information parsed out of a remote URL. Port of `lib/remote-parsing.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRemote {
    pub hostname: String,
    pub owner: Option<String>,
    pub name: Option<String>,
    pub protocol: RemoteProtocol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteProtocol {
    Https,
    Ssh,
    Git,
    File,
}

impl ParsedRemote {
    /// A browsable web URL for this remote, if one can be inferred.
    pub fn web_url(&self) -> Option<String> {
        match (self.protocol, &self.owner, &self.name) {
            (RemoteProtocol::File, _, _) => None,
            (_, Some(owner), Some(name)) => Some(format!("https://{}/{}/{}", self.hostname, owner, name)),
            _ => None,
        }
    }
}

/// Parse a remote URL in any of the common git forms.
pub fn parse_remote(url: &str) -> Option<ParsedRemote> {
    let url = url.trim();
    let strip_git = |s: &str| s.strip_suffix(".git").unwrap_or(s).to_string();

    let split_path = |path: &str| -> (Option<String>, Option<String>) {
        let path = path.trim_matches('/');
        let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() < 2 {
            return (None, parts.pop().map(strip_git));
        }
        let name = strip_git(parts.pop().unwrap());
        let owner = parts.join("/");
        (Some(owner), Some(name))
    };

    for (prefix, protocol) in [
        ("https://", RemoteProtocol::Https),
        ("http://", RemoteProtocol::Https),
        ("git://", RemoteProtocol::Git),
        ("ssh://", RemoteProtocol::Ssh),
    ] {
        if let Some(rest) = url.strip_prefix(prefix) {
            let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = host.rsplit('@').next().unwrap_or(host);
            let host = host.split(':').next().unwrap_or(host).to_string();
            let (owner, name) = split_path(path);
            return Some(ParsedRemote {
                hostname: host,
                owner,
                name,
                protocol,
            });
        }
    }

    if let Some(rest) = url.strip_prefix("file://") {
        return Some(ParsedRemote {
            hostname: String::new(),
            owner: None,
            name: Path::new(rest).file_name().map(|n| strip_git(&n.to_string_lossy())),
            protocol: RemoteProtocol::File,
        });
    }

    // scp-like syntax: user@host:owner/name.git
    if let Some((host_part, path)) = url.split_once(':') {
        if !host_part.contains('/') && host_part.len() > 1 {
            let host = host_part.rsplit('@').next().unwrap_or(host_part).to_string();
            let (owner, name) = split_path(path);
            return Some(ParsedRemote {
                hostname: host,
                owner,
                name,
                protocol: RemoteProtocol::Ssh,
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https() {
        let r = parse_remote("https://github.com/desktop/desktop.git").unwrap();
        assert_eq!(r.hostname, "github.com");
        assert_eq!(r.owner.as_deref(), Some("desktop"));
        assert_eq!(r.name.as_deref(), Some("desktop"));
        assert_eq!(r.web_url().unwrap(), "https://github.com/desktop/desktop");
    }

    #[test]
    fn parses_scp_ssh() {
        let r = parse_remote("git@gitlab.com:group/sub/project.git").unwrap();
        assert_eq!(r.hostname, "gitlab.com");
        assert_eq!(r.owner.as_deref(), Some("group/sub"));
        assert_eq!(r.name.as_deref(), Some("project"));
        assert_eq!(r.protocol, RemoteProtocol::Ssh);
    }

    #[test]
    fn parses_ssh_url_with_port() {
        let r = parse_remote("ssh://git@example.com:2222/o/n").unwrap();
        assert_eq!(r.hostname, "example.com");
        assert_eq!(r.name.as_deref(), Some("n"));
    }
}
