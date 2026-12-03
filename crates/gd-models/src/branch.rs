//! Port of `app/src/models/branch.ts`.

use serde::{Deserialize, Serialize};

/// The prefix Desktop uses for remotes it creates for forks.
pub const FORKED_REMOTE_PREFIX: &str = "github-desktop-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BranchType {
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AheadBehind {
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrackingBranch {
    pub ref_name: String,
    pub sha: String,
    pub upstream_ref: String,
    pub upstream_sha: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPoint {
    CurrentBranch,
    DefaultBranch,
    Head,
}

/// A branch as loaded from Git.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Branch {
    /// The short name of the branch, e.g. `main` or `origin/main`.
    pub name: String,
    /// The remote-prefixed upstream name, e.g. `origin/main`.
    pub upstream: Option<String>,
    /// The SHA of the tip commit.
    pub tip_sha: String,
    pub branch_type: BranchType,
    /// The full ref, e.g. `refs/heads/main`.
    pub ref_name: String,
}

impl Branch {
    pub fn new(
        name: impl Into<String>,
        upstream: Option<String>,
        tip_sha: impl Into<String>,
        branch_type: BranchType,
        ref_name: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            upstream,
            tip_sha: tip_sha.into(),
            branch_type,
            ref_name: ref_name.into(),
        }
    }

    /// The name of the remote of the upstream, e.g. `origin`.
    pub fn upstream_remote_name(&self) -> Option<&str> {
        let upstream = self.upstream.as_deref()?;
        let idx = upstream.find('/')?;
        Some(&upstream[..idx])
    }

    /// The name of the remote for a remote branch.
    pub fn remote_name(&self) -> Option<&str> {
        if self.branch_type == BranchType::Local {
            return None;
        }
        let rest = self.ref_name.strip_prefix("refs/remotes/")?;
        let idx = rest.find('/')?;
        Some(&rest[..idx])
    }

    /// The upstream branch name without the remote prefix.
    pub fn upstream_without_remote(&self) -> Option<&str> {
        self.upstream.as_deref().map(remove_remote_prefix)
    }

    /// The name of the branch without the remote prefix (for remote branches).
    pub fn name_without_remote(&self) -> &str {
        match self.branch_type {
            BranchType::Local => &self.name,
            BranchType::Remote => {
                let without = remove_remote_prefix(&self.name);
                if without.is_empty() {
                    &self.name
                } else {
                    without
                }
            }
        }
    }

    pub fn is_desktop_fork_remote_branch(&self) -> bool {
        self.branch_type == BranchType::Remote && self.name.starts_with(FORKED_REMOTE_PREFIX)
    }
}

/// Remove the remote prefix from a branch name, e.g. `origin/main` -> `main`.
pub fn remove_remote_prefix(name: &str) -> &str {
    match name.find('/') {
        Some(idx) => &name[idx + 1..],
        None => name,
    }
}

/// Port of `lib/sanitize-ref-name.ts`: replace characters that git doesn't
/// allow in ref names with `-`.
pub fn sanitized_ref_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_dash = false;
    for c in name.trim().chars() {
        let bad = c.is_whitespace()
            || c.is_control()
            || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '"' | '\'' | '<' | '>' | '|' | '!' | '@' | '{' | '}' | '#' | '$' | '%' | '&' | '(' | ')' | '`' | ',' | ';' | '=' | '+');
        if bad {
            if !prev_dash {
                out.push('-');
            }
            prev_dash = true;
        } else {
            out.push(c);
            prev_dash = c == '-';
        }
    }
    // Collapse `..`, strip leading `-`/`.`, trailing `.lock`, `.`, `/`.
    while out.contains("..") {
        out = out.replace("..", ".");
    }
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    let mut s = out.trim_start_matches(['-', '.', '/']).to_string();
    loop {
        let before = s.len();
        if let Some(stripped) = s.strip_suffix(".lock") {
            s = stripped.to_string();
        }
        s = s.trim_end_matches(['.', '/']).to_string();
        if s.len() == before {
            break;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_ref_names() {
        assert_eq!(sanitized_ref_name("my new branch"), "my-new-branch");
        assert_eq!(sanitized_ref_name("feature/foo..bar"), "feature/foo.bar");
        assert_eq!(sanitized_ref_name("-weird~name^"), "weird-name-");
        assert_eq!(sanitized_ref_name("x.lock"), "x");
    }

    #[test]
    fn remote_name() {
        let b = Branch::new(
            "origin/feature/x",
            None,
            "abc",
            BranchType::Remote,
            "refs/remotes/origin/feature/x",
        );
        assert_eq!(b.remote_name(), Some("origin"));
        assert_eq!(b.name_without_remote(), "feature/x");
    }
}
