//! Port of `app/src/models/multi-commit-operation.ts`, `rebase.ts`, `merge.ts`
//! and `cherry-pick.ts`.

use crate::commit::CommitOneLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MultiCommitOperationKind {
    Rebase,
    CherryPick,
    Squash,
    Merge,
    Reorder,
}

impl MultiCommitOperationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rebase => "Rebase",
            Self::CherryPick => "Cherry-pick",
            Self::Squash => "Squash",
            Self::Merge => "Merge",
            Self::Reorder => "Reorder",
        }
    }
}

/// Information read from `.git/rebase-merge` during a rebase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseInternalState {
    pub target_branch: String,
    pub base_branch_tip: String,
    pub original_branch_tip: String,
}

/// The kind of result computed ahead of an operation (merge preview etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComputedAction {
    Loading,
    Conflicts,
    Clean,
    Invalid,
}

/// Port of `MergeTreeResult`: what would happen if a branch was merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeTreeResult {
    Loading,
    Clean,
    Conflicts { conflicted_files: usize },
    Invalid,
}

/// Port of `RebasePreview`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebasePreview {
    Loading,
    Clean {
        commits_ahead: Vec<CommitOneLine>,
        commits_behind: Vec<CommitOneLine>,
    },
    Conflicts,
    Invalid,
}

/// The result of a rebase / cherry-pick / merge invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationResult {
    /// The operation completed without conflicts.
    CompletedWithoutError,
    /// Conflicts were encountered; the user must resolve them and continue.
    ConflictsEncountered,
    /// The working directory has uncommitted changes that would be overwritten.
    OutstandingFilesNotStaged,
    /// The operation was aborted.
    Aborted,
    /// Git reported an error.
    Error,
    /// Merge: nothing to merge / already up to date.
    AlreadyUpToDate,
}

/// What the user chose to do with a manual conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ManualConflictResolution {
    Ours,
    Theirs,
}

/// The repository is in the middle of a multi-step operation that has
/// conflicts. Port of `MultiCommitOperationConflictState` / `MergeConflictState`
/// / `RebaseConflictState` / `CherryPickConflictState` from `lib/app-state.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictState {
    Merge {
        /// The branch that HEAD points at.
        current_branch: String,
        current_tip: String,
        /// The branch being merged in (from MERGE_MSG), if known.
        their_branch: Option<String>,
    },
    Rebase {
        target_branch: String,
        original_branch_tip: String,
        base_branch_tip: String,
    },
    CherryPick {
        target_branch: Option<String>,
    },
    Revert,
}

impl ConflictState {
    pub fn kind_label(&self) -> &'static str {
        match self {
            ConflictState::Merge { .. } => "merge",
            ConflictState::Rebase { .. } => "rebase",
            ConflictState::CherryPick { .. } => "cherry-pick",
            ConflictState::Revert => "revert",
        }
    }
}

/// Strategy for uncommitted changes when switching branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default)]
pub enum UncommittedChangesStrategy {
    #[default]
    AskForConfirmation,
    StashOnCurrentBranch,
    MoveToNewBranch,
}
