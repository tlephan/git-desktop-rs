//! Branch and tag dialogs. Port of `app/src/ui/{create-branch, rename-branch,
//! delete-branch, multi-commit-operation/choose-branch, create-tag,
//! delete-tag, stash-changes, local-changes-overwritten}`.

use super::{enter_pressed, error_text, field, footer, warning_text, window, Dialog};
use crate::theme::Palette;
use crate::widgets;
use gd_core::AppStore;
use gd_models::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchStart {
    CurrentBranch,
    DefaultBranch,
    Commit { sha: String, summary: String },
    Branch(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoosePurpose {
    Merge,
    SquashMerge,
    Rebase,
    CherryPick(Vec<CommitOneLine>),
}

pub fn create_branch_dialog(store: &AppStore, id: u64, start: Option<BranchStart>) -> Dialog {
    let start = start.unwrap_or_else(|| {
        let st = store.repo_states.get(&id);
        let cur = st.and_then(|s| s.current_branch()).map(|b| b.name.clone());
        let def = st.and_then(|s| s.default_branch.clone()).map(|b| b.name);
        // Desktop defaults to the default branch when on it, else the current branch.
        if cur.is_some() && cur != def {
            BranchStart::CurrentBranch
        } else {
            BranchStart::DefaultBranch
        }
    });
    Dialog::CreateBranch { repo_id: id, name: String::new(), start }
}

/// Port of `create-branch/create-branch-dialog.tsx`.
pub fn create_branch(ctx: &egui::Context, store: &mut AppStore, id: u64, name: &mut String, start: &mut BranchStart) -> bool {
    let mut keep = true;
    let Some(st) = store.repo_states.get(&id) else { return false };
    let branches = st.branches.clone();
    let current = st.current_branch().cloned();
    let default = st.default_branch.clone();
    let unborn = matches!(st.tip, Tip::Unborn { .. });
    let p = Palette::current(ctx);
    let mut create: Option<(String, Option<String>)> = None;
    let open = window(ctx, "Create a branch", 440.0, |ui| {
        let resp = field(ui, "Name", name, "");
        if !resp.has_focus() && name.is_empty() {
            resp.request_focus();
        }
        let validation = if name.trim().is_empty() { None } else { Some(gd_git::refs::validate_new_branch_name(name, &branches)) };
        match &validation {
            Some(Err(e)) => error_text(ui, e),
            Some(Ok(sanitized)) if sanitized != name.trim() => warning_text(ui, &format!("Will be created as {sanitized}")),
            _ => {}
        }
        ui.add_space(6.0);
        match start.clone() {
            BranchStart::Commit { sha, summary } => {
                ui.label(format!("Your new branch will be based on commit \"{}\" ({}) from your repository.", summary, &sha[..sha.len().min(7)]));
            }
            BranchStart::Branch(b) => {
                ui.label(format!("Your new branch will be based on {b}."));
            }
            _ => {
                if unborn {
                    ui.label("Your new branch will be created on the unborn HEAD.");
                } else {
                    match (&current, &default) {
                        (Some(c), Some(d)) if c.name != d.name => {
                            ui.label("Create branch based on…");
                            ui.radio_value(start, BranchStart::DefaultBranch, format!("{} (the default branch)", d.name));
                            ui.radio_value(start, BranchStart::CurrentBranch, format!("{} (the currently checked out branch)", c.name));
                        }
                        (Some(c), _) => {
                            ui.label(format!("Your new branch will be based on your currently checked out branch ({}).", c.name));
                        }
                        (None, _) => {
                            ui.label("Your new branch will be based on the currently checked out commit.");
                        }
                    }
                }
            }
        }
        let _ = p;
        let ok = matches!(validation, Some(Ok(_)));
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Create branch", ok).clicked() || (ok && enter_pressed(ui)) {
                if let Some(Ok(n)) = &validation {
                    let start_point = match start {
                        BranchStart::CurrentBranch => None,
                        BranchStart::DefaultBranch => match (&current, &default) {
                            (Some(c), Some(d)) if c.name != d.name => Some(d.name.clone()),
                            _ => None,
                        },
                        BranchStart::Commit { sha, .. } => Some(sha.clone()),
                        BranchStart::Branch(b) => Some(b.clone()),
                    };
                    create = Some((n.clone(), start_point));
                }
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    if let Some((n, sp)) = create {
        store.create_branch(id, n, sp, true);
    }
    keep && open
}

pub fn rename_branch(ctx: &egui::Context, store: &mut AppStore, id: u64, branch: &Branch, name: &mut String) -> bool {
    let mut keep = true;
    let branches: Vec<Branch> = store.repo_states.get(&id).map(|s| s.branches.iter().filter(|b| b.name != branch.name).cloned().collect()).unwrap_or_default();
    let open = window(ctx, "Rename branch", 420.0, |ui| {
        field(ui, "Name", name, "");
        let validation = gd_git::refs::validate_new_branch_name(name, &branches);
        match &validation {
            Err(e) if !name.trim().is_empty() => error_text(ui, e),
            Ok(s) if s != name.trim() => warning_text(ui, &format!("Will be renamed to {s}")),
            _ => {}
        }
        if let Some(up) = &branch.upstream {
            warning_text(ui, &format!("This branch is tracking {up}. Renaming it won't change the branch name on the remote."));
        }
        let ok = validation.as_ref().map(|s| s != &branch.name).unwrap_or(false);
        footer(ui, |ui| {
            if widgets::primary_button(ui, format!("Rename {}", branch.name), ok).clicked() || (ok && enter_pressed(ui)) {
                if let Ok(n) = &validation {
                    store.rename_branch(id, branch.clone(), n.clone());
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

pub fn delete_branch(ctx: &egui::Context, store: &mut AppStore, id: u64, branch: &Branch, include_remote: &mut bool) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "Delete branch", 440.0, |ui| {
        ui.label(format!("Delete branch \"{}\"?", branch.name));
        ui.label("This action cannot be undone.");
        if branch.branch_type == BranchType::Local && branch.upstream.is_some() {
            ui.add_space(6.0);
            ui.checkbox(include_remote, "Yes, delete this branch on the remote");
        } else if branch.branch_type == BranchType::Remote {
            warning_text(ui, "This will delete the branch on the remote.");
        }
        footer(ui, |ui| {
            let btn = egui::Button::new(egui::RichText::new("Delete").color(egui::Color32::WHITE)).fill(p.error);
            if ui.add(btn).clicked() {
                store.delete_branch(id, branch.clone(), *include_remote);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn choose_branch(store: &mut AppStore, id: u64, purpose: ChoosePurpose) -> Dialog {
    let st = store.repo_states.get(&id);
    let cur = st.and_then(|s| s.current_branch()).map(|b| b.name.clone());
    let selected = match purpose {
        ChoosePurpose::CherryPick(_) => None,
        _ => st.and_then(|s| s.default_branch.clone()).map(|b| b.name).filter(|d| Some(d) != cur.as_ref()),
    };
    store.clear_branch_preview(id);
    Dialog::ChooseBranch { repo_id: id, purpose, filter: String::new(), selected }
}

/// Port of `multi-commit-operation/choose-branch/*` (merge, squash-merge,
/// rebase, cherry-pick target).
pub fn choose(ctx: &egui::Context, store: &mut AppStore, id: u64, purpose: &mut ChoosePurpose, filter: &mut String, selected: &mut Option<String>) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let Some(st) = store.repo_states.get(&id) else { return false };
    let Some(current) = st.current_branch().cloned() else {
        return false;
    };
    let is_cherry = matches!(purpose, ChoosePurpose::CherryPick(_));
    let mut branches: Vec<Branch> = if is_cherry {
        st.local_branches().cloned().collect()
    } else {
        st.local_branches().chain(st.remote_branches()).filter(|b| b.name != current.name && b.upstream.as_deref() != Some(b.name.as_str())).cloned().collect()
    };
    let lower = filter.to_lowercase();
    branches.retain(|b| lower.is_empty() || b.name.to_lowercase().contains(&lower));
    let preview = st.branch_preview.clone();
    let title = match purpose {
        ChoosePurpose::Merge => format!("Merge into {}", current.name),
        ChoosePurpose::SquashMerge => format!("Squash and merge into {}", current.name),
        ChoosePurpose::Rebase => format!("Rebase {}", current.name),
        ChoosePurpose::CherryPick(c) => format!("Cherry-pick {} commit{} to a branch", c.len(), if c.len() == 1 { "" } else { "s" }),
    };
    let mut want_preview: Option<String> = None;
    let mut action: Option<Box<dyn FnOnce(&mut AppStore)>> = None;
    let open = window(ctx, &title, 440.0, |ui| {
        widgets::search_input(ui, filter, "Filter branches", ui.available_width());
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).inner_margin(0.0).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(260.0).min_scrolled_height(260.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for b in &branches {
                    let is_sel = selected.as_deref() == Some(b.name.as_str());
                    let resp = widgets::list_row(ui, 30.0, is_sel, true, |ui, _, fg| {
                        crate::icons::show(ui, crate::icons::Icon::Branch, 16.0, if is_sel { fg } else { p.text_secondary });
                        ui.add_space(2.0);
                        let w = ui.available_width();
                        widgets::truncated_label(ui, b.name.clone(), egui::TextStyle::Body.resolve(ui.style()), fg, w);
                    });
                    if resp.clicked() {
                        *selected = Some(b.name.clone());
                    }
                }
            });
        });
        if let Some(sel) = selected.clone() {
            if !is_cherry {
                if preview.as_ref().map(|p| p.branch != sel).unwrap_or(true) {
                    want_preview = Some(sel.clone());
                }
                if let Some(pv) = preview.as_ref().filter(|p| p.branch == sel) {
                    let text = match purpose {
                        ChoosePurpose::Rebase => {
                            if pv.commits_in_branch == 0 {
                                (format!("{} is already up to date with {}", current.name, sel), false)
                            } else {
                                (format!("This will update {} by applying its {} commit{} on top of {}", current.name, pv.commits_in_head, if pv.commits_in_head == 1 { "" } else { "s" }, sel), false)
                            }
                        }
                        _ => match &pv.merge {
                            MergeTreeResult::Loading => ("Checking for conflicts…".to_string(), false),
                            MergeTreeResult::Conflicts { conflicted_files } => (format!("There will be {conflicted_files} conflicted file{} when merging {sel} into {}", if *conflicted_files == 1 { "" } else { "s" }, current.name), true),
                            _ if pv.commits_in_branch == 0 => (format!("This branch is up to date with {sel}"), false),
                            MergeTreeResult::Clean => (format!("This will merge {} commit{} from {sel} into {}", pv.commits_in_branch, if pv.commits_in_branch == 1 { "" } else { "s" }, current.name), false),
                            MergeTreeResult::Invalid => (String::new(), false),
                        },
                    };
                    ui.label(egui::RichText::new(text.0).color(if text.1 { p.status_conflicted } else { p.text_secondary }));
                }
            }
        }
        footer(ui, |ui| {
            let label = match (&*purpose, selected.as_deref()) {
                (ChoosePurpose::Merge, Some(s)) => format!("Merge {s} into {}", current.name),
                (ChoosePurpose::SquashMerge, Some(s)) => format!("Squash and merge {s} into {}", current.name),
                (ChoosePurpose::Rebase, Some(s)) => format!("Rebase {} onto {s}", current.name),
                (ChoosePurpose::CherryPick(c), Some(s)) => format!("Cherry-pick {} commit{} to {s}", c.len(), if c.len() == 1 { "" } else { "s" }),
                _ => "Choose a branch".to_string(),
            };
            let ok = selected.is_some() && !st.is_busy();
            if widgets::primary_button(ui, label, ok).clicked() {
                if let Some(sel) = selected.clone() {
                    let purpose = purpose.clone();
                    let target = st.branches.iter().find(|b| b.name == sel).cloned();
                    action = Some(Box::new(move |s: &mut AppStore| match purpose {
                        ChoosePurpose::Merge => s.merge_branch(id, sel, false),
                        ChoosePurpose::SquashMerge => s.merge_branch(id, sel, true),
                        ChoosePurpose::Rebase => s.rebase_onto(id, sel),
                        ChoosePurpose::CherryPick(commits) => {
                            if let Some(t) = target {
                                s.cherry_pick(id, commits, t);
                            }
                        }
                    }));
                }
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    if let Some(b) = want_preview {
        store.preview_branch(id, b);
    }
    if let Some(a) = action {
        a(store);
    }
    if !(keep && open) {
        store.clear_branch_preview(id);
    }
    keep && open
}

pub fn create_tag(ctx: &egui::Context, store: &mut AppStore, id: u64, sha: &str, name: &mut String) -> bool {
    let mut keep = true;
    let tags: Vec<String> = store.repo_states.get(&id).map(|s| s.tags.iter().map(|t| t.name.clone()).collect()).unwrap_or_default();
    let open = window(ctx, "Create a tag", 400.0, |ui| {
        field(ui, "Name", name, "v1.0.0");
        let sanitized = sanitized_ref_name(name);
        let error = if name.trim().is_empty() {
            None
        } else if sanitized.len() > 245 {
            Some("The tag name cannot be longer than 245 characters".to_string())
        } else if tags.contains(&sanitized) {
            Some(format!("A tag named {sanitized} already exists"))
        } else {
            None
        };
        if let Some(e) = &error {
            error_text(ui, e);
        } else if !name.trim().is_empty() && sanitized != name.trim() {
            warning_text(ui, &format!("Will be created as {sanitized}"));
        }
        ui.label(format!("The tag will point at commit {}.", &sha[..sha.len().min(7)]));
        let ok = error.is_none() && !sanitized.is_empty();
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Create tag", ok).clicked() || (ok && enter_pressed(ui)) {
                store.create_tag(id, sanitized.clone(), sha.to_string());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn delete_tag(ctx: &egui::Context, store: &mut AppStore, id: u64, name: &str) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "Delete tag", 380.0, |ui| {
        ui.label(format!("Are you sure you want to delete the tag {name}?"));
        footer(ui, |ui| {
            let btn = egui::Button::new(egui::RichText::new("Delete").color(egui::Color32::WHITE)).fill(p.error);
            if ui.add(btn).clicked() {
                store.delete_tag(id, name.to_string());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// Port of `stash-changes/stash-and-switch-branch-dialog.tsx`.
pub fn switch_branch(ctx: &egui::Context, store: &mut AppStore, id: u64, branch: &Branch, stash: &mut bool) -> bool {
    let mut keep = true;
    let st = store.repo_states.get(&id);
    let current = st.and_then(|s| s.current_branch()).map(|b| b.name.clone()).unwrap_or_default();
    let has_stash = st.map(|s| s.changes.stash_entry.is_some()).unwrap_or(false);
    let open = window(ctx, "Switch branch", 460.0, |ui| {
        ui.label("You have changes on this branch. What would you like to do with them?");
        ui.add_space(6.0);
        ui.radio_value(stash, true, format!("Leave my changes on {current}"));
        ui.label(egui::RichText::new("Your in-progress work will be stashed on this branch for you to return to later").small());
        ui.radio_value(stash, false, format!("Bring my changes to {}", branch.name));
        ui.label(egui::RichText::new("Your in-progress work will follow you to the new branch").small());
        if *stash && has_stash {
            warning_text(ui, "Your current stash will be overwritten by creating a new stash");
        }
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Switch branch", true).clicked() {
                let strategy = if *stash { UncommittedChangesStrategy::StashOnCurrentBranch } else { UncommittedChangesStrategy::MoveToNewBranch };
                store.checkout_branch(id, branch.clone(), strategy);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// Port of `local-changes-overwritten/local-changes-overwritten-dialog.tsx`.
pub fn local_changes_overwritten(ctx: &egui::Context, store: &mut AppStore, id: u64, branch: &Branch) -> bool {
    let mut keep = true;
    let has_stash = store.repo_states.get(&id).map(|s| s.changes.stash_entry.is_some()).unwrap_or(false);
    let open = window(ctx, "Error", 460.0, |ui| {
        ui.label("Unable to switch branches because your local changes would be overwritten by the checkout.");
        ui.label("You can stash your changes now and recover them afterwards.");
        if has_stash {
            warning_text(ui, "Your current stash will be overwritten by creating a new stash");
        }
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Stash changes and continue", true).clicked() {
                store.checkout_branch(id, branch.clone(), UncommittedChangesStrategy::StashOnCurrentBranch);
                keep = false;
            }
            if ui.button("Close").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}
