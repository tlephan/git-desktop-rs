//! Per-repository state. Port of `IRepositoryState`, `IChangesState`,
//! `ICompareState` and friends from `lib/app-state.ts`.

use gd_git::log::ChangesetData;
use gd_git::Repo;
use gd_models::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

/// The two main tabs of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepositorySection {
    #[default]
    Changes,
    History,
}

/// Load state of a repository handle.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RepoLoadState {
    #[default]
    Loading,
    Ready,
    /// The folder is gone or isn't a repository anymore.
    Missing,
    /// Owned by another user; not in `safe.directory`.
    Unsafe(String),
    Error(String),
}

/// What the Changes list is showing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChangesSelection {
    #[default]
    WorkingDirectory,
    /// The stash entry for the current branch is being viewed.
    Stash,
}

/// A loaded diff plus the identity of what it's for, so stale results can be
/// discarded.
#[derive(Debug, Clone)]
pub struct LoadedDiff {
    /// File id (working directory) or `<sha>:<path>` (history).
    pub key: String,
    /// Shared: the UI clones the loaded diff every frame, and a deep copy
    /// of a large diff (text plus every line) costs megabytes per frame.
    pub diff: Arc<Diff>,
}

/// State of the Changes tab.
#[derive(Debug, Clone, Default)]
pub struct ChangesState {
    pub working_directory: WorkingDirectoryStatus,
    /// Ids of the selected files in the changes list.
    pub selected_file_ids: Vec<String>,
    pub selection: ChangesSelection,
    pub diff: Option<LoadedDiff>,
    pub diff_loading: bool,
    pub commit_summary: String,
    pub commit_description: String,
    pub co_authors: Vec<GitAuthor>,
    pub show_co_authors: bool,
    pub amend: bool,
    pub conflict_state: Option<ConflictState>,
    pub manual_resolutions: HashMap<String, ManualConflictResolution>,
    pub filter_text: String,
    /// Stash entry made by the app for the current branch.
    pub stash_entry: Option<StashEntry>,
    pub stash_files: Vec<CommittedFileChange>,
    pub selected_stash_file: Option<String>,
    pub is_committing: bool,
}

impl ChangesState {
    pub fn selected_file(&self) -> Option<&WorkingDirectoryFileChange> {
        if self.selected_file_ids.len() != 1 {
            return None;
        }
        self.working_directory.find_file_with_id(&self.selected_file_ids[0])
    }

    pub fn included_files(&self) -> Vec<WorkingDirectoryFileChange> {
        self.working_directory
            .files
            .iter()
            .filter(|f| f.selection.selection_type() != DiffSelectionType::None)
            .cloned()
            .collect()
    }
}

/// State of the History tab.
#[derive(Debug, Clone, Default)]
pub struct HistoryState {
    pub commits: Vec<Commit>,
    pub loading: bool,
    /// A first-page reload was requested while a load was in flight; it runs
    /// when that load finishes.
    pub reload_requested: bool,
    pub has_more: bool,
    /// Selected commit SHAs, newest first, contiguous in the list.
    pub selected_shas: Vec<String>,
    /// Shared for the same reason as [`LoadedDiff::diff`].
    pub changeset: Option<Arc<ChangesetData>>,
    pub changeset_loading: bool,
    pub selected_file: Option<String>,
    pub diff: Option<LoadedDiff>,
    pub diff_loading: bool,
    pub filter_text: String,
    /// Results of a commit search (when `filter_text` is non-empty).
    pub search_results: Option<Vec<Commit>>,
    /// Comparing against another branch (Desktop's compare view).
    pub compare: Option<CompareState>,
    /// Bumped whenever the compare view is requested or cleared, so a compare
    /// result that arrives late doesn't bring back a closed/outdated view.
    pub compare_request: u64,
}

/// Port of `ICompareState` (simplified): commits ahead/behind another branch.
#[derive(Debug, Clone)]
pub struct CompareState {
    pub branch: Branch,
    pub ahead: Vec<Commit>,
    pub behind: Vec<Commit>,
    pub show_behind: bool,
    pub merge_preview: MergeTreeResult,
}

/// Result of previewing a merge/rebase with another branch (shown in the
/// merge and rebase dialogs). Port of the `mergeStatus` / rebase preview.
#[derive(Debug, Clone)]
pub struct BranchPreview {
    pub branch: String,
    pub merge: MergeTreeResult,
    /// Commits reachable from `branch` but not HEAD.
    pub commits_in_branch: usize,
    /// Commits reachable from HEAD but not `branch`.
    pub commits_in_head: usize,
}

/// An operation in flight, used to disable UI and show progress.
#[derive(Debug, Clone)]
pub struct OperationInProgress {
    pub kind: ProgressKind,
    pub progress: Option<Progress>,
}

/// Everything the app knows about a repository.
#[derive(Debug, Clone, Default)]
pub struct RepositoryState {
    pub repo: Option<Repo>,
    pub load_state: RepoLoadState,
    pub section: RepositorySection,
    pub tip: Tip,
    pub branches: Vec<Branch>,
    pub recent_branches: Vec<String>,
    pub default_branch: Option<Branch>,
    pub remotes: Vec<Remote>,
    pub remote: Option<Remote>,
    pub ahead_behind: Option<AheadBehind>,
    pub upstream: Option<String>,
    pub tags: Vec<Tag>,
    pub worktrees: Vec<Worktree>,
    pub changes: ChangesState,
    pub history: HistoryState,
    pub operation: Option<OperationInProgress>,
    pub last_fetched: Option<SystemTime>,
    pub status_loaded: bool,
    pub status_refresh_pending: bool,
    pub status_refresh_requested_again: bool,
    pub uses_lfs: bool,
    /// Commits made locally that haven't been pushed (for the "undo" banner).
    pub last_commit_undoable: Option<Commit>,
    /// Preview for the merge/rebase dialogs.
    pub branch_preview: Option<BranchPreview>,
}

impl RepositoryState {
    pub fn local_branches(&self) -> impl Iterator<Item = &Branch> {
        self.branches.iter().filter(|b| b.branch_type == BranchType::Local)
    }

    pub fn remote_branches(&self) -> impl Iterator<Item = &Branch> {
        self.branches.iter().filter(|b| b.branch_type == BranchType::Remote && !b.name.ends_with("/HEAD"))
    }

    pub fn current_branch(&self) -> Option<&Branch> {
        self.tip.branch()
    }

    pub fn is_busy(&self) -> bool {
        self.operation.is_some()
    }

    /// Remote branches that don't have a corresponding local branch.
    pub fn remote_only_branches(&self) -> Vec<&Branch> {
        self.remote_branches()
            .filter(|rb| {
                !self
                    .local_branches()
                    .any(|lb| lb.upstream.as_deref() == Some(rb.name.as_str()) || lb.name == rb.name_without_remote())
            })
            .collect()
    }

    pub fn has_conflicts(&self) -> bool {
        self.changes.working_directory.conflicted_files().next().is_some()
    }
}
