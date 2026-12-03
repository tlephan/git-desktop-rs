//! Worktree dialogs. Port of `app/src/ui/worktrees/{add-worktree-dialog,
//! delete-worktree-dialog, delete-worktree-failed-dialog,
//! rename-worktree-dialog}.tsx`.

use super::{enter_pressed, error_text, field, footer, warning_text, window, Dialog};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use crate::widgets;
use gd_core::{AppStore, DeferredCheckout};
use gd_models::*;
use std::path::{Path, PathBuf};

/// State of the "Add worktree" dialog.
#[derive(Debug, Clone)]
pub struct AddWorktreeDialog {
    pub repo_id: u64,
    pub name: String,
    pub parent: String,
    pub branch: String,
}

pub fn add_worktree_dialog(store: &AppStore, repo_id: u64, branch: Option<String>) -> Dialog {
    // Default to a sibling folder of the main worktree, like Desktop's
    // repository path picker.
    let main = store
        .state(repo_id)
        .and_then(|s| s.worktrees.iter().find(|w| w.is_main))
        .map(|w| PathBuf::from(&w.path))
        .or_else(|| store.repository(repo_id).map(|r| r.main_worktree_path.clone().unwrap_or_else(|| r.path.clone())));
    let parent = main.as_deref().and_then(Path::parent).map(|p| p.display().to_string()).unwrap_or_default();
    let name = branch.as_deref().map(|b| b.rsplit('/').next().unwrap_or(b).to_string()).unwrap_or_default();
    Dialog::AddWorktree(Box::new(AddWorktreeDialog {
        repo_id,
        name,
        parent,
        branch: branch.unwrap_or_default(),
    }))
}

/// What creating the worktree will do with the branch.
enum BranchPlan {
    Existing(String),
    Remote { local: String, remote: String },
    New(String),
}

pub fn add_worktree(ctx: &egui::Context, store: &mut AppStore, d: &mut AddWorktreeDialog) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let Some(st) = store.state(d.repo_id) else { return false };
    let branches = st.branches.clone();
    let worktrees = st.worktrees.clone();
    let open = window(ctx, "Add worktree", 480.0, |ui| {
        field(ui, "Worktree name", &mut d.name, "worktree name");
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Local path").font(crate::theme::semibold(12.5)).color(p.text));
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icons::button(ui, Icon::Folder, "Choose…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_directory(&d.parent).pick_folder() {
                    d.parent = dir.display().to_string();
                }
            }
            ui.add(egui::TextEdit::singleline(&mut d.parent).hint_text("worktree path").desired_width(ui.available_width()).margin(egui::Margin::symmetric(8, 5)));
        });
        ui.add_space(4.0);
        let placeholder = sanitized_ref_name(d.name.trim());
        field(ui, "Branch", &mut d.branch, if placeholder.is_empty() { "branch name" } else { placeholder.as_str() });

        let name = d.name.trim();
        let name_ok = is_valid_folder_name(name);
        let full_path = (name_ok && !d.parent.trim().is_empty()).then(|| PathBuf::from(d.parent.trim()).join(name));
        let effective = if d.branch.trim().is_empty() { placeholder.clone() } else { d.branch.trim().to_string() };
        let plan = match branches.iter().find(|b| b.name == effective) {
            Some(b) if b.branch_type == BranchType::Remote => {
                // A local branch already tracking it (or with its name) is
                // checked out as is; `-b <name>` would fail on it.
                let local = b.name_without_remote();
                match branches.iter().find(|l| l.branch_type == BranchType::Local && (l.upstream.as_deref() == Some(b.name.as_str()) || l.name == local)) {
                    Some(l) => Some(BranchPlan::Existing(l.name.clone())),
                    None => Some(BranchPlan::Remote { local: local.to_string(), remote: b.name.clone() }),
                }
            }
            Some(b) => Some(BranchPlan::Existing(b.name.clone())),
            None if effective.is_empty() => None,
            None => Some(BranchPlan::New(effective.clone())),
        };
        let mut problem: Option<String> = None;
        if !name.is_empty() && !name_ok {
            problem = Some("Enter a folder name without path separators or reserved characters.".into());
        }
        if let Some(fp) = &full_path {
            if fp.exists() && fp.read_dir().map(|mut r| r.next().is_some()).unwrap_or(true) {
                problem = Some(format!("{} already exists and is not empty.", fp.display()));
            }
        }
        match &plan {
            Some(BranchPlan::Existing(b)) => {
                if let Some(w) = worktrees.iter().find(|w| w.branch.as_deref() == Some(b.as_str())) {
                    problem.get_or_insert(format!("{b} is already checked out in the worktree {}.", w.display_name()));
                } else {
                    widgets::muted_line(ui, &format!("Will check out existing branch {b}."));
                }
            }
            Some(BranchPlan::Remote { remote, .. }) => widgets::muted_line(ui, &format!("Will check out remote branch {remote}.")),
            Some(BranchPlan::New(b)) => match gd_git::refs::validate_new_branch_name(b, &branches) {
                Ok(s) if &s != b => warning_text(ui, &format!("Will be created as {s}")),
                Ok(_) => widgets::muted_line(ui, &format!("A new branch {b} will be created.")),
                Err(e) => {
                    problem.get_or_insert(e);
                }
            },
            None => {}
        }
        if let Some(fp) = &full_path {
            widgets::muted_line(ui, &format!("Worktree will be created at {}.", fp.display()));
        }
        if let Some(e) = &problem {
            error_text(ui, e);
        }
        let ok = full_path.is_some() && plan.is_some() && problem.is_none();
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Create worktree", ok).clicked() || (ok && enter_pressed(ui)) {
                if let (Some(fp), Some(plan)) = (full_path.clone(), plan) {
                    let (commitish, new_branch) = match plan {
                        BranchPlan::Existing(b) => (Some(b), None),
                        BranchPlan::Remote { local, remote } => (Some(remote), Some(local)),
                        BranchPlan::New(b) => (None, Some(gd_git::refs::validate_new_branch_name(&b, &branches).unwrap_or(b))),
                    };
                    store.add_worktree(d.repo_id, fp, commitish, new_branch);
                }
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// A worktree folder name must be a single path component: no separators
/// (which would escape or replace the parent folder), no characters Windows
/// rejects, and not `.`/`..`.
fn is_valid_folder_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) && name != "." && name != ".."
}

fn folder_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Ask before deleting (or, when its folder is gone, removing) a worktree.
/// Returns the dialog to show, or performs the deletion directly when the
/// user turned the prompt off. Port of `_requestDeleteWorktree`.
pub fn request_delete(store: &mut AppStore, repo_id: u64, path: PathBuf, checkout: Option<DeferredCheckout>) -> Option<Dialog> {
    let missing = store.state(repo_id).and_then(|s| s.worktrees.iter().find(|w| w.is_at(&path))).map(|w| w.is_prunable).unwrap_or(false);
    if store.preferences.confirm_worktree_removal || missing {
        Some(Dialog::DeleteWorktree {
            repo_id,
            path,
            missing,
            checkout,
            dont_ask: false,
        })
    } else {
        store.delete_worktree(repo_id, path, false, checkout);
        None
    }
}

pub fn delete_worktree(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, path: &Path, missing: bool, checkout: &Option<DeferredCheckout>, dont_ask: &mut bool) -> bool {
    let mut keep = true;
    let name = folder_name(path);
    let title = if missing { "Remove missing worktree" } else { "Delete worktree" };
    let open = window(ctx, title, 440.0, |ui| {
        if missing {
            ui.add(egui::Label::new(format!("The folder for the worktree {name} no longer exists. Remove it from this repository?")).wrap());
        } else {
            ui.add(egui::Label::new(format!("Are you sure you want to delete the worktree {name}?")).wrap());
            widgets::muted_line(ui, &path.display().to_string());
            ui.add_space(6.0);
            ui.checkbox(dont_ask, "Do not show this message again");
        }
        if let Some(c) = checkout {
            ui.add_space(4.0);
            widgets::muted_line(ui, &format!("{} will be checked out afterwards.", c.branch.name));
        }
        footer(ui, |ui| {
            if widgets::danger_button(ui, if missing { "Remove" } else { "Delete" }).clicked() {
                if !missing && *dont_ask {
                    store.preferences.confirm_worktree_removal = false;
                    store.save_preferences();
                }
                store.delete_worktree(repo_id, path.to_path_buf(), false, checkout.clone());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn delete_worktree_failed(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, path: &Path, error: &str, checkout: &Option<DeferredCheckout>) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let name = folder_name(path);
    let open = window(ctx, "Delete worktree failed", 460.0, |ui| {
        ui.label(format!("Deleting the worktree {name} failed."));
        ui.add_space(4.0);
        egui::Frame::NONE.fill(p.surface).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(error.trim()).monospace().size(11.5).color(p.text_secondary)).wrap());
        });
        ui.add_space(4.0);
        ui.label(format!("Would you like to forcefully delete the worktree {name}? Uncommitted changes in it will be lost."));
        footer(ui, |ui| {
            if widgets::danger_button(ui, "Forcefully delete").clicked() {
                store.delete_worktree(repo_id, path.to_path_buf(), true, checkout.clone());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn rename_worktree(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, path: &Path, name: &mut String) -> bool {
    let mut keep = true;
    let current = folder_name(path);
    let open = window(ctx, "Rename worktree", 420.0, |ui| {
        field(ui, "Name", name, &current);
        let trimmed = name.trim();
        let invalid = !is_valid_folder_name(trimmed);
        let target = path.parent().map(|p| p.join(trimmed));
        let exists = !invalid && trimmed != current && target.as_ref().map(|t| t.exists()).unwrap_or(false);
        if !trimmed.is_empty() && invalid {
            error_text(ui, "Enter a folder name without path separators or reserved characters.");
        } else if exists {
            error_text(ui, &format!("A folder named {trimmed} already exists next to this worktree."));
        }
        let ok = !invalid && !exists && trimmed != current;
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Rename", ok).clicked() || (ok && enter_pressed(ui)) {
                store.rename_worktree(repo_id, path.to_path_buf(), trimmed.to_string());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}
