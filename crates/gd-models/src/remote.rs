//! Port of `app/src/models/remote.ts` and `models/fetch.ts`.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Remote {
    pub name: String,
    pub url: String,
}

/// Why a fetch was initiated; background fetches are quieter on failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchType {
    BackgroundTask,
    UserInitiatedTask,
}

/// A tag in the repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tag {
    pub name: String,
    pub sha: String,
}

/// A worktree of a repository (port of `models/worktree.ts`). The first
/// entry `git worktree list` reports is the main worktree; the rest are
/// linked worktrees.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Worktree {
    /// Absolute path, with the platform's separators.
    pub path: String,
    pub head: Option<String>,
    /// Short branch name (without `refs/heads/`), `None` when detached.
    pub branch: Option<String>,
    pub is_main: bool,
    pub is_bare: bool,
    pub is_detached: bool,
    pub is_locked: bool,
    /// The worktree's folder is gone; git keeps its metadata until pruned.
    pub is_prunable: bool,
}

impl Worktree {
    /// The display name: the folder name. Port of `getWorktreeDisplayName`.
    pub fn display_name(&self) -> String {
        std::path::Path::new(&self.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.clone())
    }

    /// Branch name, or the short HEAD SHA when detached. Port of
    /// `getWorktreeDescription`.
    pub fn description(&self) -> String {
        match (&self.branch, &self.head) {
            (Some(b), _) => b.clone(),
            (None, Some(h)) => h[..h.len().min(7)].to_string(),
            (None, None) => String::new(),
        }
    }

    pub fn is_at(&self, path: &std::path::Path) -> bool {
        crate::paths_equal(std::path::Path::new(&self.path), path)
    }
}

/// A submodule entry (port of `models/submodule.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SubmoduleEntry {
    pub sha: String,
    pub path: String,
    pub describe: String,
}
