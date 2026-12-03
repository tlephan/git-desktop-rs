//! Modal dialogs. Port of `app/src/ui/app.tsx#renderPopup` and the dialogs
//! under `app/src/ui/*` (one popup at a time, stacked).

pub mod branch;
pub mod misc;
pub mod repo;
pub mod worktree;

use crate::app::UiState;
use crate::highlight::Highlighter;
use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use crate::widgets;
use egui::{Color32, Ui};
use gd_core::{AppStore, DeferredCheckout, RetryAction};
use gd_models::*;
use std::path::PathBuf;

pub use branch::{BranchStart, ChoosePurpose};

/// A confirmation prompt. Port of the various `Confirm*` dialogs.
#[derive(Clone)]
pub enum Confirm {
    DiscardFiles { repo_id: u64, files: Vec<WorkingDirectoryFileChange>, all: bool },
    DiscardLines { repo_id: u64, path: String, diff: TextDiff, selection: DiffSelection },
    DiscardStash { repo_id: u64 },
    OverwriteStash { repo_id: u64 },
    UndoCommit { repo_id: u64, commit: Commit },
    CheckoutCommit { repo_id: u64, sha: String },
    ResetToCommit { repo_id: u64, sha: String, summary: String },
    ForcePush { repo_id: u64 },
    AbortOperation { repo_id: u64 },
}

pub enum Dialog {
    Error { title: String, message: String },
    About,
    Welcome { name: String, email: String, loaded: bool },
    Preferences(Box<misc::PreferencesDialog>),
    Auth { repo_id: Option<u64>, host: String, username: String, password: String, retry: RetryAction },
    Confirm(Confirm),
    PushNeedsPull { repo_id: u64 },
    Conflicts { repo_id: u64 },
    Squash { repo_id: u64, commits: Vec<Commit>, summary: String, description: String },
    Clone { url: String, path: String, path_edited: bool },
    Create(Box<repo::CreateRepoDialog>),
    Add { path: String },
    NotARepository { path: PathBuf },
    Unsafe { path: String },
    RemoveRepository { repo_id: u64, trash: bool },
    Alias { repo_id: u64, alias: String },
    Group { repo_id: u64, group: String },
    RepoSettings(Box<repo::RepoSettingsDialog>),
    CreateBranch { repo_id: u64, name: String, start: BranchStart },
    RenameBranch { repo_id: u64, branch: Branch, name: String },
    DeleteBranch { repo_id: u64, branch: Branch, include_remote: bool },
    ChooseBranch { repo_id: u64, purpose: ChoosePurpose, filter: String, selected: Option<String> },
    CreateTag { repo_id: u64, sha: String, name: String },
    DeleteTag { repo_id: u64, name: String },
    SwitchBranch { repo_id: u64, branch: Branch, stash: bool },
    LocalChangesOverwritten { repo_id: u64, branch: Branch },
    AddWorktree(Box<worktree::AddWorktreeDialog>),
    DeleteWorktree { repo_id: u64, path: PathBuf, missing: bool, checkout: Option<DeferredCheckout>, dont_ask: bool },
    DeleteWorktreeFailed { repo_id: u64, path: PathBuf, error: String, checkout: Option<DeferredCheckout> },
    RenameWorktree { repo_id: u64, path: PathBuf, name: String },
}

/// Show the top-most dialog over a dimmed, input-blocking backdrop.
pub fn show(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, _hl: &mut Highlighter) {
    if uis.dialogs.is_empty() {
        return;
    }
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("modal_blocker")).order(egui::Order::Middle).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(110));
    });
    let Some(mut d) = uis.dialogs.pop() else { return };
    let base = uis.dialogs.len();
    let keep = render(ctx, store, uis, &mut d);
    if keep {
        uis.dialogs.insert(base.min(uis.dialogs.len()), d);
    }
}

fn render(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, d: &mut Dialog) -> bool {
    match d {
        Dialog::Error { title, message } => misc::error(ctx, title, message),
        Dialog::About => misc::about(ctx, store),
        Dialog::Welcome { name, email, loaded } => misc::welcome(ctx, store, name, email, loaded),
        Dialog::Preferences(p) => misc::preferences(ctx, store, p),
        Dialog::Auth { repo_id, host, username, password, retry } => misc::auth(ctx, store, *repo_id, host, username, password, retry),
        Dialog::Confirm(c) => misc::confirm(ctx, store, c),
        Dialog::PushNeedsPull { repo_id } => misc::push_needs_pull(ctx, store, *repo_id),
        Dialog::Conflicts { repo_id } => misc::conflicts(ctx, store, uis, *repo_id),
        Dialog::Squash { repo_id, commits, summary, description } => misc::squash(ctx, store, *repo_id, commits, summary, description),
        Dialog::Clone { url, path, path_edited } => repo::clone(ctx, store, url, path, path_edited),
        Dialog::Create(c) => repo::create(ctx, store, c),
        Dialog::Add { path } => repo::add(ctx, store, uis, path),
        Dialog::NotARepository { path } => repo::not_a_repository(ctx, store, uis, path),
        Dialog::Unsafe { path } => repo::unsafe_repo(ctx, store, path),
        Dialog::RemoveRepository { repo_id, trash } => repo::remove(ctx, store, *repo_id, trash),
        Dialog::Alias { repo_id, alias } => repo::alias(ctx, store, *repo_id, alias),
        Dialog::Group { repo_id, group } => repo::group(ctx, store, *repo_id, group),
        Dialog::RepoSettings(s) => repo::settings(ctx, store, s),
        Dialog::CreateBranch { repo_id, name, start } => branch::create_branch(ctx, store, *repo_id, name, start),
        Dialog::RenameBranch { repo_id, branch, name } => branch::rename_branch(ctx, store, *repo_id, branch, name),
        Dialog::DeleteBranch { repo_id, branch, include_remote } => branch::delete_branch(ctx, store, *repo_id, branch, include_remote),
        Dialog::ChooseBranch { repo_id, purpose, filter, selected } => branch::choose(ctx, store, *repo_id, purpose, filter, selected),
        Dialog::CreateTag { repo_id, sha, name } => branch::create_tag(ctx, store, *repo_id, sha, name),
        Dialog::DeleteTag { repo_id, name } => branch::delete_tag(ctx, store, *repo_id, name),
        Dialog::SwitchBranch { repo_id, branch, stash } => branch::switch_branch(ctx, store, *repo_id, branch, stash),
        Dialog::LocalChangesOverwritten { repo_id, branch } => branch::local_changes_overwritten(ctx, store, *repo_id, branch),
        Dialog::AddWorktree(d) => worktree::add_worktree(ctx, store, d),
        Dialog::DeleteWorktree { repo_id, path, missing, checkout, dont_ask } => worktree::delete_worktree(ctx, store, *repo_id, path, *missing, checkout, dont_ask),
        Dialog::DeleteWorktreeFailed { repo_id, path, error, checkout } => worktree::delete_worktree_failed(ctx, store, *repo_id, path, error, checkout),
        Dialog::RenameWorktree { repo_id, path, name } => worktree::rename_worktree(ctx, store, *repo_id, path, name),
    }
}

/// A centered modal window with a custom title bar. Returns `false` if the
/// user closed it.
pub(crate) fn window(ctx: &egui::Context, title: &str, width: f32, add_contents: impl FnOnce(&mut Ui)) -> bool {
    let p = Palette::current(ctx);
    // Only the top-most dialog is rendered each frame, so Escape belongs to
    // it; treat it like the close button so the dialog's close logic runs.
    let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    egui::Window::new(title)
        .id(egui::Id::unique(("dialog", title)))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -20.0])
        .order(egui::Order::Foreground)
        .frame(egui::Frame::window(&ctx.global_style()).inner_margin(0.0))
        .show(ctx, |ui| {
            ui.set_width(width + 40.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            egui::Frame::NONE.inner_margin(egui::Margin { left: 20, right: 12, top: 12, bottom: 10 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(title).font(semibold(16.0)).color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::icon_button(ui, Icon::X, "Close").clicked() {
                            open = false;
                        }
                    });
                });
            });
            widgets::hline(ui);
            egui::Frame::NONE.inner_margin(egui::Margin { left: 20, right: 20, top: 14, bottom: 16 }).show(ui, |ui| {
                ui.set_width(width);
                add_contents(ui);
            });
        });
    open
}

/// Right-aligned footer. The closure adds buttons right-to-left (primary first).
pub(crate) fn footer(ui: &mut Ui, add_buttons: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    widgets::hline(ui);
    ui.add_space(10.0);
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().button_padding = egui::vec2(14.0, 6.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.set_min_height(32.0);
        add_buttons(ui);
    });
}

/// A labelled single-line text field.
pub(crate) fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str) -> egui::Response {
    let p = Palette::current(ui.ctx());
    ui.label(egui::RichText::new(label).font(semibold(12.5)).color(p.text));
    widgets::text_input(ui, value, hint)
}

pub(crate) fn error_text(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        icons::show(ui, Icon::Alert, 14.0, p.error);
        ui.label(egui::RichText::new(text).color(p.error));
    });
}

pub(crate) fn warning_text(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        icons::show(ui, Icon::Alert, 14.0, p.warning_text);
        ui.label(egui::RichText::new(text).color(p.warning_text));
    });
}

/// The vertical rule between a dialog's tab list and its content, spanning
/// the height laid out so far (a `ui.separator()` would grow the window to
/// the full screen height).
pub(crate) fn nav_divider(ui: &mut Ui, x: f32) {
    let p = Palette::current(ui.ctx());
    let r = ui.min_rect();
    ui.painter().vline(x, r.y_range(), egui::Stroke::new(1.0f32, p.border_muted));
}

/// Was Enter pressed to submit the dialog? Only when nothing or a text field
/// has keyboard focus: with a button focused (Tab to Cancel, "Choose…"),
/// Enter activates that button and must not also submit.
pub(crate) fn enter_pressed(ui: &Ui) -> bool {
    if !ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
        return false;
    }
    match ui.ctx().memory(|m| m.focused()) {
        None => true,
        Some(id) => egui::TextEdit::load_state(ui.ctx(), id).is_some(),
    }
}
