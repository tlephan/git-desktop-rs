//! Port of `app/src/models/progress.ts`.

/// The kind of a long-running operation reporting progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgressKind {
    Clone,
    Fetch,
    Pull,
    Push,
    Checkout,
    Revert,
    Rebase,
    CherryPick,
    Merge,
    Squash,
    Reorder,
    Generic,
}

/// Progress of a long-running operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub kind: ProgressKind,
    /// A short title, e.g. "Pushing to origin".
    pub title: String,
    /// The overall progress, 0.0 – 1.0.
    pub value: f32,
    /// An optional description, typically the raw git progress line.
    pub description: Option<String>,
}

impl Progress {
    pub fn new(kind: ProgressKind, title: impl Into<String>, value: f32) -> Self {
        Self {
            kind,
            title: title.into(),
            value: value.clamp(0.0, 1.0),
            description: None,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// Progress of a multi-commit operation (rebase, cherry-pick, squash, reorder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiCommitOperationProgress {
    pub value: u32,
    pub current_commit_summary: Option<String>,
    pub position: usize,
    pub total_commit_count: usize,
}
