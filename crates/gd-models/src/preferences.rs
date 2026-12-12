//! Port of `app/src/models/preferences.ts` and the persisted settings that
//! Desktop keeps in localStorage.

use crate::multi_commit::UncommittedChangesStrategy;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ApplicationTheme {
    Light,
    Dark,
    #[default]
    System,
}

impl ApplicationTheme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DiffMode {
    #[default]
    Unified,
    SideBySide,
}

/// Which files are shown in the changes list when filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum RepositoryListGrouping {
    #[default]
    ByRemoteHost,
    ByGroupName,
    None,
}

/// All user-configurable preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    // --- Appearance
    pub theme: ApplicationTheme,
    /// Additional UI zoom factor.
    pub zoom_factor: f32,
    pub diff_font_size: f32,
    /// Number of spaces per tab in diffs.
    pub tab_size: usize,

    // --- Diff
    pub diff_mode: DiffMode,
    pub hide_whitespace_in_changes_diff: bool,
    pub hide_whitespace_in_history_diff: bool,
    pub show_diff_check_marks: bool,
    pub syntax_highlighting: bool,

    // --- Prompts (confirmations)
    pub confirm_repository_removal: bool,
    pub confirm_discard_changes: bool,
    pub confirm_discard_changes_permanently: bool,
    pub confirm_discard_stash: bool,
    pub confirm_check_out_commit: bool,
    pub confirm_force_push: bool,
    pub confirm_undo_commit: bool,
    pub confirm_worktree_removal: bool,
    pub uncommitted_changes_strategy: UncommittedChangesStrategy,

    // --- Advanced
    /// Fetch in the background every N minutes (0 = disabled).
    pub background_fetch_interval_minutes: u64,
    /// Whether to show a commit length warning beyond 72 chars of summary.
    pub show_commit_length_warning: bool,
    /// Prefer committing via the system's GPG-signing config etc.
    pub use_external_credential_helper: bool,
    /// Commit with `--signoff`.
    pub sign_off_commits: bool,

    // --- Integrations
    /// The chosen external editor (name from editor detection) or a custom command.
    pub external_editor: Option<String>,
    pub custom_editor_command: Option<String>,
    /// The chosen shell.
    pub shell: Option<String>,
    pub custom_shell_command: Option<String>,

    // --- Repositories list
    pub repository_list_grouping: RepositoryListGrouping,
    /// Show the worktree dropdown even when the repository has a single
    /// worktree (otherwise it only appears once there are linked worktrees).
    pub always_show_worktree_list: bool,

    // --- Updates
    /// Check github.com for a newer release at launch and once a day. Off
    /// until the user turns it on: the app makes no network request of its
    /// own unless asked to.
    pub check_for_updates: bool,
    /// A release the user chose to skip: its update banner isn't shown again.
    pub skipped_update_version: Option<String>,

    // --- Layout
    pub sidebar_width: f32,
    pub commit_summary_width: f32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ApplicationTheme::System,
            zoom_factor: 1.0,
            diff_font_size: 12.0,
            tab_size: 8,
            diff_mode: DiffMode::Unified,
            hide_whitespace_in_changes_diff: false,
            hide_whitespace_in_history_diff: false,
            show_diff_check_marks: true,
            syntax_highlighting: true,
            confirm_repository_removal: true,
            confirm_discard_changes: true,
            confirm_discard_changes_permanently: true,
            confirm_discard_stash: true,
            confirm_check_out_commit: true,
            confirm_force_push: true,
            confirm_undo_commit: true,
            confirm_worktree_removal: true,
            uncommitted_changes_strategy: UncommittedChangesStrategy::AskForConfirmation,
            background_fetch_interval_minutes: 60,
            show_commit_length_warning: false,
            use_external_credential_helper: true,
            sign_off_commits: false,
            external_editor: None,
            custom_editor_command: None,
            shell: None,
            custom_shell_command: None,
            repository_list_grouping: RepositoryListGrouping::ByRemoteHost,
            always_show_worktree_list: false,
            check_for_updates: false,
            skipped_update_version: None,
            sidebar_width: 280.0,
            commit_summary_width: 280.0,
        }
    }
}
