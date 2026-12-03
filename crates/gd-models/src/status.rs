//! Port of `app/src/models/status.ts`.

use crate::diff::{DiffSelection, DiffSelectionType};
use serde::{Deserialize, Serialize};

/// The status entry code as reported by Git.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitStatusEntry {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    Unchanged,
    Untracked,
    Ignored,
    UpdatedButUnmerged,
}

impl GitStatusEntry {
    pub fn from_char(c: char) -> Option<Self> {
        Some(match c {
            'M' => Self::Modified,
            'A' => Self::Added,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            'C' => Self::Copied,
            '.' => Self::Unchanged,
            '?' => Self::Untracked,
            '!' => Self::Ignored,
            'U' => Self::UpdatedButUnmerged,
            _ => return None,
        })
    }
}

/// The enum representation of a Git file change in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppFileStatusKind {
    New,
    Modified,
    Deleted,
    Copied,
    Renamed,
    Conflicted,
    Untracked,
}

impl AppFileStatusKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::New => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Copied => "Copied",
            Self::Renamed => "Renamed",
            Self::Conflicted => "Conflicted",
            Self::Untracked => "Untracked",
        }
    }
}

/// The status of a submodule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SubmoduleStatus {
    /// Whether or not the submodule is pointing to a different commit.
    pub commit_changed: bool,
    /// Whether the submodule contains modified changes not yet committed.
    pub modified_changes: bool,
    /// Whether the submodule contains untracked changes not yet committed.
    pub untracked_changes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnmergedEntrySummary {
    AddedByUs,
    DeletedByUs,
    AddedByThem,
    DeletedByThem,
    BothDeleted,
    BothAdded,
    BothModified,
}

impl UnmergedEntrySummary {
    pub fn describe(self) -> &'static str {
        match self {
            Self::AddedByUs => "added by us",
            Self::DeletedByUs => "deleted by us",
            Self::AddedByThem => "added by them",
            Self::DeletedByThem => "deleted by them",
            Self::BothDeleted => "both deleted",
            Self::BothAdded => "both added",
            Self::BothModified => "both modified",
        }
    }
}

/// An unmerged index entry: what happened on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnmergedEntry {
    pub action: UnmergedEntrySummary,
    pub us: GitStatusEntry,
    pub them: GitStatusEntry,
    pub submodule_status: Option<SubmoduleStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrdinaryType {
    Added,
    Modified,
    Deleted,
}

/// The union of possible entries from `git status`.
#[derive(Debug, Clone, PartialEq)]
pub enum FileEntry {
    Ordinary {
        kind: OrdinaryType,
        index: Option<GitStatusEntry>,
        working_tree: Option<GitStatusEntry>,
        submodule_status: Option<SubmoduleStatus>,
    },
    Renamed {
        index: Option<GitStatusEntry>,
        working_tree: Option<GitStatusEntry>,
        submodule_status: Option<SubmoduleStatus>,
        rename_or_copy_score: Option<u32>,
    },
    Copied {
        index: Option<GitStatusEntry>,
        working_tree: Option<GitStatusEntry>,
        submodule_status: Option<SubmoduleStatus>,
    },
    Conflicted(UnmergedEntry),
    Untracked {
        submodule_status: Option<SubmoduleStatus>,
    },
}

/// Details about a conflicted file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConflictInfo {
    pub entry: UnmergedEntry,
    /// `Some(n)` when the file is a text conflict whose markers can be
    /// inspected (`ConflictsWithMarkers` in Desktop), `None` when the user must
    /// resolve it manually by picking a side (`ManualConflict`).
    pub conflict_marker_count: Option<usize>,
}

/// The union of potential states associated with a file change.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppFileStatus {
    pub kind: AppFileStatusKind,
    /// Present for copied/renamed files.
    pub old_path: Option<String>,
    /// Only meaningful for copied/renamed files.
    pub rename_includes_modifications: bool,
    pub submodule_status: Option<SubmoduleStatus>,
    /// Present for conflicted files.
    pub conflict: Option<ConflictInfo>,
}

impl AppFileStatus {
    pub fn plain(kind: AppFileStatusKind, submodule_status: Option<SubmoduleStatus>) -> Self {
        Self {
            kind,
            old_path: None,
            rename_includes_modifications: false,
            submodule_status,
            conflict: None,
        }
    }

    pub fn copied_or_renamed(
        kind: AppFileStatusKind,
        old_path: String,
        rename_includes_modifications: bool,
        submodule_status: Option<SubmoduleStatus>,
    ) -> Self {
        Self {
            kind,
            old_path: Some(old_path),
            rename_includes_modifications,
            submodule_status,
            conflict: None,
        }
    }

    pub fn conflicted(entry: UnmergedEntry, conflict_marker_count: Option<usize>) -> Self {
        Self {
            kind: AppFileStatusKind::Conflicted,
            old_path: None,
            rename_includes_modifications: false,
            submodule_status: entry.submodule_status,
            conflict: Some(ConflictInfo {
                entry,
                conflict_marker_count,
            }),
        }
    }

    pub fn is_conflicted(&self) -> bool {
        self.kind == AppFileStatusKind::Conflicted
    }

    /// `ConflictsWithMarkers` in Desktop.
    pub fn is_conflict_with_markers(&self) -> bool {
        self.conflict
            .as_ref()
            .map(|c| c.conflict_marker_count.is_some())
            .unwrap_or(false)
    }

    /// `ManualConflict` in Desktop.
    pub fn is_manual_conflict(&self) -> bool {
        self.conflict
            .as_ref()
            .map(|c| c.conflict_marker_count.is_none())
            .unwrap_or(false)
    }
}

/// Encapsulates the changes to a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileChange {
    pub id: String,
    pub path: String,
    pub status: AppFileStatus,
}

impl FileChange {
    pub fn new(path: impl Into<String>, status: AppFileStatus) -> Self {
        let path = path.into();
        let id = match (&status.kind, &status.old_path) {
            (AppFileStatusKind::Renamed | AppFileStatusKind::Copied, Some(old)) => {
                format!("{:?}+{}+{}", status.kind, path, old)
            }
            _ => format!("{:?}+{}", status.kind, path),
        };
        Self { id, path, status }
    }

    pub fn is_deleted(&self) -> bool {
        self.status.kind == AppFileStatusKind::Deleted
    }
    pub fn is_new(&self) -> bool {
        self.status.kind == AppFileStatusKind::New
    }
    pub fn is_modified(&self) -> bool {
        self.status.kind == AppFileStatusKind::Modified
    }
    pub fn is_untracked(&self) -> bool {
        self.status.kind == AppFileStatusKind::Untracked
    }
}

/// A change in the working directory together with which of its lines are
/// selected for the next commit.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingDirectoryFileChange {
    pub change: FileChange,
    pub selection: DiffSelection,
}

impl WorkingDirectoryFileChange {
    pub fn new(path: impl Into<String>, status: AppFileStatus, selection: DiffSelection) -> Self {
        Self {
            change: FileChange::new(path, status),
            selection,
        }
    }

    pub fn id(&self) -> &str {
        &self.change.id
    }
    pub fn path(&self) -> &str {
        &self.change.path
    }
    pub fn status(&self) -> &AppFileStatus {
        &self.change.status
    }

    pub fn with_include_all(&self, include: bool) -> Self {
        let selection = if include {
            self.selection.with_select_all()
        } else {
            self.selection.with_select_none()
        };
        self.with_selection(selection)
    }

    pub fn with_selection(&self, selection: DiffSelection) -> Self {
        Self {
            change: self.change.clone(),
            selection,
        }
    }

    pub fn is_included_in_commit(&self) -> bool {
        self.selection.selection_type() == DiffSelectionType::All
    }

    pub fn is_excluded_from_commit(&self) -> bool {
        self.selection.selection_type() == DiffSelectionType::None
    }
}

/// A file changed by a commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommittedFileChange {
    pub change: FileChange,
    /// The 'after' commit-ish of this change.
    pub commitish: String,
    /// The 'before' commit-ish of this change.
    pub parent_commitish: String,
}

impl CommittedFileChange {
    pub fn new(
        path: impl Into<String>,
        status: AppFileStatus,
        commitish: impl Into<String>,
        parent_commitish: impl Into<String>,
    ) -> Self {
        Self {
            change: FileChange::new(path, status),
            commitish: commitish.into(),
            parent_commitish: parent_commitish.into(),
        }
    }
    pub fn path(&self) -> &str {
        &self.change.path
    }
    pub fn status(&self) -> &AppFileStatus {
        &self.change.status
    }
}

/// The state of the working directory for a repository.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingDirectoryStatus {
    pub files: Vec<WorkingDirectoryFileChange>,
    /// `Some(true)` all files included, `Some(false)` none, `None` mixed.
    pub include_all: Option<bool>,
}

impl Default for WorkingDirectoryStatus {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            include_all: Some(true),
        }
    }
}

impl WorkingDirectoryStatus {
    pub fn from_files(files: Vec<WorkingDirectoryFileChange>) -> Self {
        let include_all = include_all_state(&files);
        Self { files, include_all }
    }

    pub fn with_include_all_files(&self, include_all: bool) -> Self {
        let files = self
            .files
            .iter()
            .map(|f| f.with_include_all(include_all))
            .collect();
        Self {
            files,
            include_all: Some(include_all),
        }
    }

    pub fn find_file_with_id(&self, id: &str) -> Option<&WorkingDirectoryFileChange> {
        self.files.iter().find(|f| f.id() == id)
    }

    pub fn find_file_index_by_id(&self, id: &str) -> Option<usize> {
        self.files.iter().position(|f| f.id() == id)
    }

    pub fn conflicted_files(&self) -> impl Iterator<Item = &WorkingDirectoryFileChange> {
        self.files.iter().filter(|f| f.status().is_conflicted())
    }

    /// Recompute `include_all` after files were changed in place.
    pub fn refresh_include_all(&mut self) {
        self.include_all = include_all_state(&self.files);
    }
}

fn include_all_state(files: &[WorkingDirectoryFileChange]) -> Option<bool> {
    if files.is_empty() {
        return Some(true);
    }
    let all_selected = files
        .iter()
        .all(|f| f.selection.selection_type() == DiffSelectionType::All);
    let none_selected = files
        .iter()
        .all(|f| f.selection.selection_type() == DiffSelectionType::None);
    if all_selected {
        Some(true)
    } else if none_selected {
        Some(false)
    } else {
        None
    }
}
