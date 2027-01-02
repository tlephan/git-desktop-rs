//! The Changes tab. Port of `app/src/ui/changes` (changes list, commit
//! message, no-changes blank slate, stash view) and `app/src/ui/stashing`.

use crate::app::{ListFocus, UiState};
use crate::dialogs::{Confirm, Dialog};
use crate::diff_view::{self, DiffEvent, DiffOptions};
use crate::highlight::Highlighter;
use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use crate::widgets;
use egui::{Key, Modifiers, Ui};
use gd_core::{AppStore, ChangesSelection};
use gd_models::*;
use std::collections::HashSet;
use std::path::PathBuf;

pub fn diff_options(prefs: &Preferences) -> DiffOptions {
    DiffOptions {
        mode: prefs.diff_mode,
        tab_size: prefs.tab_size,
        font_size: prefs.diff_font_size,
        syntax: prefs.syntax_highlighting,
        show_check_marks: prefs.show_diff_check_marks,
    }
}

fn include_state(f: &WorkingDirectoryFileChange) -> Option<bool> {
    match f.selection.selection_type() {
        DiffSelectionType::All => Some(true),
        DiffSelectionType::None => Some(false),
        DiffSelectionType::Partial => None,
    }
}

pub fn sidebar(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    egui::Panel::bottom(egui::Id::unique(("commit_form", id)))
        .resizable(false)
        .frame(egui::Frame::NONE.fill(p.sidebar).inner_margin(egui::Margin::same(8)))
        .show(ui, |ui| commit_form(ui, store, uis, id));
    let has_stash = store.repo_states.get(&id).map(|s| s.changes.stash_entry.is_some()).unwrap_or(false);
    if has_stash {
        egui::Panel::bottom(egui::Id::unique(("stash_row", id)))
            .resizable(false)
            .frame(egui::Frame::NONE.fill(p.sidebar))
            .show(ui, |ui| {
                let viewing = store.repo_states.get(&id).map(|s| s.changes.selection == ChangesSelection::Stash).unwrap_or(false);
                widgets::hline(ui);
                let resp = widgets::list_row(ui, 34.0, viewing, true, |ui, rect, fg| {
                    icons::show(ui, Icon::Stash, 16.0, if viewing { fg } else { p.text_secondary });
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new("Stashed changes").font(semibold(13.0)).color(fg));
                    icons::paint_centered(ui, Icon::ChevronRight, egui::pos2(rect.right() - 18.0, rect.center().y), 14.0, if viewing { fg } else { p.text_secondary });
                });
                if resp.clicked() {
                    uis.defer(move |s, _| {
                        if viewing {
                            s.hide_stash(id);
                        } else {
                            s.view_stash(id);
                        }
                    });
                }
            });
    }
    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.sidebar)).show(ui, |ui| file_list(ui, store, uis, id));
}

fn file_list(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let Some(workdir) = st.repo.as_ref().map(|r| r.workdir.clone()) else { return };
    let files = &st.changes.working_directory.files;
    let busy = st.is_busy() || st.changes.is_committing;

    // Header: include-all checkbox + count.
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let all = st.changes.working_directory.include_all;
            let resp = widgets::tri_checkbox(ui, all, !files.is_empty() && !busy);
            if resp.clicked() {
                let include = all != Some(true);
                uis.defer(move |s, _| s.set_all_included(id, include));
            }
            let n = files.len();
            ui.label(
                egui::RichText::new(match n {
                    0 => "0 changed files".to_string(),
                    1 => "1 changed file".to_string(),
                    n => format!("{n} changed files"),
                })
                .font(semibold(12.5))
                .color(p.text_secondary),
            );
        });
    });
    widgets::hline(ui);

    if files.is_empty() {
        widgets::placeholder(ui, Icon::Check, "No changes");
        return;
    }

    // Filter.
    let mut filter = st.changes.filter_text.clone();
    if files.len() > 8 || !filter.is_empty() {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            if widgets::search_input(ui, &mut filter, "Filter changed files", ui.available_width()).changed() {
                let f = filter.clone();
                uis.defer(move |s, _| {
                    if let Some(st) = s.state_mut(id) {
                        st.changes.filter_text = f;
                    }
                });
            }
        });
    }
    let lower = filter.to_lowercase();
    let visible: Vec<usize> = (0..files.len()).filter(|i| lower.is_empty() || files[*i].path().to_lowercase().contains(&lower)).collect();
    let selected: Vec<String> = st.changes.selected_file_ids.clone();
    // Rows check membership every frame; a set keeps that O(1) per row even
    // after "select all" on a huge change list.
    let selected_set: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let in_stash = st.changes.selection == ChangesSelection::Stash;
    let focused = uis.list_focus == ListFocus::Changes;

    // Keyboard navigation (Up/Down, Space toggles inclusion).
    // Dialogs are non-modal windows: Space/arrows must not act on the list
    // behind one.
    if focused && uis.dialogs.is_empty() && uis.foldout.is_none() && ui.ctx().memory(|m| m.focused().is_none()) && !visible.is_empty() {
        let pos = selected.first().and_then(|s| visible.iter().position(|i| files[*i].id() == s));
        let mv = ui.input(|i| if i.key_pressed(Key::ArrowDown) { 1 } else if i.key_pressed(Key::ArrowUp) { -1 } else { 0 });
        if mv != 0 {
            let next = match pos {
                Some(p) => (p as i64 + mv).clamp(0, visible.len() as i64 - 1) as usize,
                None => 0,
            };
            let fid = files[visible[next]].id().to_string();
            uis.changes_anchor = Some(next);
            uis.defer(move |s, _| s.select_changed_files(id, vec![fid]));
        }
        if ui.input(|i| i.key_pressed(Key::Space)) {
            for f in files.iter().filter(|f| selected_set.contains(f.id())) {
                let include = include_state(f) != Some(true);
                let fid = f.id().to_string();
                uis.defer(move |s, _| s.set_file_included(id, &fid, include));
            }
        }
    }

    let row_h = 30.0;
    crate::widgets::show_rows(ui, egui::ScrollArea::vertical().auto_shrink([false; 2]), row_h, visible.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for vi in range {
            let f = &files[visible[vi]];
            let is_sel = !in_stash && selected_set.contains(f.id());
            let mut checkbox_clicked = false;
            let resp = widgets::list_row(ui, row_h, is_sel, focused, |ui, _rect, fg| {
                let cb = widgets::tri_checkbox(ui, include_state(f), !busy);
                if cb.clicked() {
                    checkbox_clicked = true;
                }
                ui.add_space(4.0);
                let weak = if is_sel && focused { fg.gamma_multiply(0.75) } else { p.text_secondary };
                widgets::path_label(ui, f.path(), widgets::STATUS_BADGE_RESERVE, fg, weak);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::status_badge_in_row(ui, f.status(), fg);
                });
            });
            if checkbox_clicked {
                let include = include_state(f) != Some(true);
                let fid = f.id().to_string();
                uis.defer(move |s, _| s.set_file_included(id, &fid, include));
                continue;
            }
            if resp.clicked() {
                uis.list_focus = ListFocus::Changes;
                let mods = ui.input(|i| i.modifiers);
                let fid = f.id().to_string();
                let new_sel: Vec<String> = if mods.command {
                    let mut s = selected.clone();
                    if let Some(i) = s.iter().position(|x| *x == fid) {
                        s.remove(i);
                    } else {
                        s.push(fid);
                    }
                    uis.changes_anchor = Some(vi);
                    s
                } else if mods.shift {
                    // Only trust the anchor (an index into the list as it was
                    // shown) if it still points at a selected file.
                    let anchor = uis.changes_anchor.filter(|&a| visible.get(a).is_some_and(|&fi| selected_set.contains(files[fi].id()))).unwrap_or(vi);
                    let (a, b) = (anchor.min(vi), anchor.max(vi));
                    (a..=b).map(|i| files[visible[i]].id().to_string()).collect()
                } else {
                    uis.changes_anchor = Some(vi);
                    vec![fid]
                };
                uis.defer(move |s, _| s.select_changed_files(id, new_sel));
            }
            if resp.double_clicked() {
                let path = workdir.join(f.path());
                uis.defer(move |s, _| s.open_in_editor(path));
            }
            // Right-clicking an unselected file selects it (Desktop behavior).
            if resp.secondary_clicked() && !is_sel {
                let fid = f.id().to_string();
                uis.defer(move |s, _| s.select_changed_files(id, vec![fid]));
            }
            let targets = || -> Vec<WorkingDirectoryFileChange> {
                if is_sel && selected.len() > 1 {
                    files.iter().filter(|x| selected_set.contains(x.id())).cloned().collect()
                } else {
                    vec![f.clone()]
                }
            };
            file_context_menu(&resp, uis, id, &workdir, f, targets);
        }
    });
}

/// `targets` builds the files the menu acts on; it runs only while the menu
/// is open, not for every selected row each frame.
fn file_context_menu(resp: &egui::Response, uis: &mut UiState, id: u64, workdir: &std::path::Path, f: &WorkingDirectoryFileChange, targets: impl FnOnce() -> Vec<WorkingDirectoryFileChange>) {
    let path = f.path().to_string();
    let abs = workdir.join(&path);
    resp.context_menu(|ui| {
        let targets = targets();
        let n = targets.len();
        let label = if n > 1 { format!("Discard {n} selected changes…") } else { "Discard changes…".to_string() };
        if ui.button(label).clicked() {
            let t = targets.clone();
            uis.defer(move |s, u| {
                if s.preferences.confirm_discard_changes {
                    u.open(Dialog::Confirm(Confirm::DiscardFiles { repo_id: id, files: t, all: false }));
                } else {
                    s.discard_changes(id, t);
                }
            });
            ui.close();
        }
        if n > 1 {
            if ui.button("Include selected files").clicked() {
                let ids: Vec<String> = targets.iter().map(|t| t.id().to_string()).collect();
                uis.defer(move |s, _| ids.iter().for_each(|fid| s.set_file_included(id, fid, true)));
                ui.close();
            }
            if ui.button("Exclude selected files").clicked() {
                let ids: Vec<String> = targets.iter().map(|t| t.id().to_string()).collect();
                uis.defer(move |s, _| ids.iter().for_each(|fid| s.set_file_included(id, fid, false)));
                ui.close();
            }
        }
        ui.separator();
        let untracked = matches!(f.status().kind, AppFileStatusKind::Untracked | AppFileStatusKind::New);
        if ui.button(if n > 1 { "Ignore selected files (add to .gitignore)" } else { "Ignore file (add to .gitignore)" }).clicked() {
            let paths: Vec<String> = targets.iter().map(|t| t.path().to_string()).collect();
            uis.defer(move |s, _| paths.into_iter().for_each(|p| s.ignore_path(id, p)));
            ui.close();
        }
        if let Some(parent) = std::path::Path::new(&path).parent().filter(|p| !p.as_os_str().is_empty()) {
            if untracked && ui.button(format!("Ignore folder {}/", parent.display())).clicked() {
                let p = format!("{}/", parent.to_string_lossy().replace('\\', "/"));
                uis.defer(move |s, _| s.ignore_path(id, p));
                ui.close();
            }
        }
        if let Some(ext) = std::path::Path::new(&path).extension().map(|e| e.to_string_lossy().to_string()) {
            if ui.button(format!("Ignore all .{ext} files (add to .gitignore)")).clicked() {
                uis.defer(move |s, _| s.ignore_extension(id, ext));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Copy file path").clicked() {
            ui.ctx().copy_text(abs.display().to_string());
            ui.close();
        }
        if ui.button("Copy relative file path").clicked() {
            ui.ctx().copy_text(path.clone());
            ui.close();
        }
        ui.separator();
        let deleted = f.status().kind == AppFileStatusKind::Deleted;
        if ui.add_enabled(!deleted, egui::Button::new(format!("Show in {}", gd_core::integrations::file_manager_name()))).clicked() {
            let a = abs.clone();
            uis.defer(move |s, _| s.show_in_folder(a));
            ui.close();
        }
        if ui.add_enabled(!deleted, egui::Button::new("Open in external editor")).clicked() {
            let a = abs.clone();
            uis.defer(move |s, _| s.open_in_editor(a));
            ui.close();
        }
        if ui.add_enabled(!deleted, egui::Button::new("Open with default program")).clicked() {
            let a = abs.clone();
            uis.defer(move |s, _| s.open_with_default_app(a));
            ui.close();
        }
    });
}

fn commit_form(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let identity = store.global_identity.clone();
    let show_len_warning = store.preferences.show_commit_length_warning;
    let Some(st) = store.repo_states.get_mut(&id) else { return };
    let branch_name = st.current_branch().map(|b| b.name.clone());
    let included = st.changes.working_directory.files.iter().filter(|f| f.selection.selection_type() != DiffSelectionType::None).count();
    let conflict = st.changes.conflict_state.clone();
    let unresolved = st
        .changes
        .working_directory
        .conflicted_files()
        .filter(|f| {
            let markers = f.status().conflict.as_ref().and_then(|c| c.conflict_marker_count).unwrap_or(0);
            // A chosen ours/theirs version resolves the file (applied on
            // continue), with or without conflict markers.
            let manual = st.changes.manual_resolutions.contains_key(f.path());
            !manual && (f.status().is_manual_conflict() || markers > 0)
        })
        .count();
    let busy = st.is_busy();
    let undoable = st.last_commit_undoable.clone();

    if let Some(c) = undoable.clone() {
        let undo_ts = c.author.timestamp;
        let undo_summary = c.summary.clone();
        egui::Frame::NONE.inner_margin(egui::Margin { left: 2, right: 0, top: 0, bottom: 8 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                icons::show(ui, Icon::Commit, 16.0, p.text_secondary);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::button_enabled(ui, !busy, Icon::Undo, "Undo").clicked() {
                        uis.defer(move |s, u| {
                            if s.preferences.confirm_undo_commit {
                                u.open(Dialog::Confirm(Confirm::UndoCommit { repo_id: id, commit: c }));
                            } else {
                                s.undo_commit(id, c);
                            }
                        });
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(egui::RichText::new(format!("Committed {}", widgets::relative_time(undo_ts))).size(11.5).color(p.text_secondary));
                        ui.add(egui::Label::new(egui::RichText::new(&undo_summary).size(12.5).color(p.text)).truncate()).on_hover_text(&undo_summary);
                    });
                });
            });
        });
        widgets::hline(ui);
        ui.add_space(8.0);
    }

    if st.changes.amend {
        widgets::banner(ui, "You're amending the last commit.", |ui| {
            if ui.small_button("Cancel").clicked() {
                uis.defer(move |s, _| s.cancel_amend(id));
            }
        });
        ui.add_space(4.0);
    }

    let mut commit_now = false;
    ui.horizontal(|ui| {
        widgets::avatar(ui, identity.name.as_deref().unwrap_or("?"), identity.email.as_deref().unwrap_or(""), 26.0)
            .on_hover_text(format!("Committing as {} <{}>", identity.name.as_deref().unwrap_or("(no name)"), identity.email.as_deref().unwrap_or("(no email)")));
        let resp = widgets::text_input(ui, &mut st.changes.commit_summary, "Summary (required)");
        if uis.focus_summary {
            resp.request_focus();
            uis.focus_summary = false;
        }
        if resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            commit_now = true;
        }
    });
    let len = st.changes.commit_summary.chars().count();
    if show_len_warning && len > 50 {
        ui.label(egui::RichText::new(format!("Great commit summaries contain fewer than 50 characters ({len})")).small().color(p.warning_text));
    }
    ui.add_space(2.0);
    let desc = ui.add(egui::TextEdit::multiline(&mut st.changes.commit_description).hint_text("Description").desired_rows(4).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
    if desc.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
        commit_now = true;
    }

    // Co-authors (free-form "Name <email>"; Desktop resolves GitHub users,
    // which needs an account, so we take the trailer text directly).
    ui.horizontal(|ui| {
        let tip = if st.changes.show_co_authors { "Hide co-authors" } else { "Add co-authors" };
        let resp = icons::icon_button(ui, Icon::PersonAdd, tip);
        if st.changes.show_co_authors {
            ui.painter().rect_stroke(resp.rect, 5.0, egui::Stroke::new(1.0f32, p.accent), egui::StrokeKind::Inside);
        }
        if resp.clicked() {
            st.changes.show_co_authors = !st.changes.show_co_authors;
        }
        if conflict.is_none() && !st.changes.amend {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::icon_button(ui, Icon::Pencil, "Amend last commit").clicked() {
                    uis.defer(move |s, _| s.start_amend(id));
                }
            });
        }
    });
    if st.changes.show_co_authors {
        let mut remove = None;
        for (i, a) in st.changes.co_authors.iter().enumerate() {
            ui.horizontal(|ui| {
                widgets::avatar(ui, &a.name, &a.email, 18.0);
                ui.label(egui::RichText::new(format!("{} <{}>", a.name, a.email)).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::X, "Remove co-author").clicked() {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            st.changes.co_authors.remove(i);
        }
        ui.horizontal(|ui| {
            let resp = ui.add(egui::TextEdit::singleline(&mut uis.co_author_input).hint_text("Name <email@example.com>").desired_width(ui.available_width() - 34.0).margin(egui::Margin::symmetric(8, 4)));
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if icons::icon_button(ui, Icon::Plus, "Add co-author").clicked() || enter {
                if let Some(a) = GitAuthor::parse(uis.co_author_input.trim()) {
                    st.changes.co_authors.push(a);
                    uis.co_author_input.clear();
                }
            }
        });
    }

    ui.add_space(6.0);
    let has_summary = !st.changes.commit_summary.trim().is_empty();
    let label = match (&conflict, st.changes.amend) {
        (Some(ConflictState::Merge { .. }), _) => "Commit merge".to_string(),
        (_, true) => "Amend last commit".to_string(),
        _ => match &branch_name {
            Some(b) => format!("Commit to {b}"),
            None => "Commit".to_string(),
        },
    };
    let can_commit = has_summary && (included > 0 || st.changes.amend) && !st.changes.is_committing && !busy && unresolved == 0 && !matches!(conflict, Some(ConflictState::Rebase { .. }) | Some(ConflictState::CherryPick { .. }));
    let label = if st.changes.is_committing { "Committing…".to_string() } else { label };
    let btn = egui::Button::new(egui::RichText::new(label).font(semibold(13.0)).color(egui::Color32::WHITE))
        .fill(p.accent)
        .stroke(egui::Stroke::NONE)
        .min_size(egui::vec2(ui.available_width(), 32.0));
    let commit_shortcut = widgets::shortcut_label("Ctrl+Enter");
    let hover = if !has_summary {
        "Enter a commit summary"
    } else if included == 0 && !st.changes.amend {
        "Select one or more files to commit"
    } else if unresolved > 0 {
        "Resolve all conflicts before committing"
    } else {
        &commit_shortcut
    };
    if ui.add_enabled(can_commit, btn).on_hover_text(hover).on_disabled_hover_text(hover).clicked() || (commit_now && can_commit) {
        uis.defer(move |s, _| s.commit(id));
    }
}

/// The main area of the Changes tab.
pub fn content(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, hl: &mut Highlighter, id: u64) {
    let Some(st) = store.repo_states.get(&id) else { return };
    if let Some(conflict) = st.changes.conflict_state.clone() {
        let n = st.changes.working_directory.conflicted_files().count();
        let text = if n > 0 {
            format!("Resolve {n} conflicted file{} to continue the {}.", if n == 1 { "" } else { "s" }, conflict.kind_label())
        } else {
            format!("All conflicts resolved. Continue the {}.", conflict.kind_label())
        };
        widgets::banner(ui, &text, |ui| {
            if ui.button("View conflicts").clicked() {
                uis.open(Dialog::Conflicts { repo_id: id });
            }
            if ui.button(format!("Abort {}", conflict.kind_label())).clicked() {
                uis.open(Dialog::Confirm(Confirm::AbortOperation { repo_id: id }));
            }
        });
    }
    if st.changes.selection == ChangesSelection::Stash {
        stash_view(ui, store, uis, hl, id);
        return;
    }
    let files = &st.changes.working_directory.files;
    if files.is_empty() {
        no_changes(ui, store, uis, id);
        return;
    }
    if st.changes.selected_file_ids.len() > 1 {
        widgets::placeholder(ui, Icon::FileDiff, &format!("{} files selected", st.changes.selected_file_ids.len()));
        return;
    }
    let Some(file) = st.changes.selected_file().cloned() else {
        widgets::placeholder(ui, Icon::FileDiff, "No file selected");
        return;
    };
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone()).unwrap_or_default();
    let loaded = st.changes.diff.clone();
    let loading = st.changes.diff_loading;
    let abs = workdir.join(file.path());
    let deleted = file.status().kind == AppFileStatusKind::Deleted;
    if diff_view::diff_header(ui, file.path(), Some(file.status()), &mut store.preferences, false, |ui| {
        if !deleted && icons::icon_button(ui, Icon::Code, "Open in external editor").clicked() {
            let a = abs.clone();
            uis.defer(move |s, _| s.open_in_editor(a));
        }
    }) {
        let fid = file.id().to_string();
        uis.defer(move |s, _| {
            s.save_preferences();
            s.select_changed_files(id, vec![fid]);
        });
    }
    let opts = diff_options(&store.preferences);
    match loaded {
        Some(d) if d.key.rsplit_once('#').map(|x| x.0).unwrap_or(&d.key) == file.id() => {
            let ev = diff_view::show_diff(ui, &d.key, file.path(), &d.diff, Some(&file.selection), &opts, hl, &mut uis.changes_diff);
            match ev {
                Some(DiffEvent::Select(sel)) => {
                    let fid = file.id().to_string();
                    uis.defer(move |s, _| s.set_file_selection(id, &fid, sel));
                }
                Some(DiffEvent::Discard(sel)) => {
                    if let Some(text) = d.diff.as_text().cloned() {
                        let path = file.path().to_string();
                        uis.defer(move |s, u| {
                            if s.preferences.confirm_discard_changes {
                                u.open(Dialog::Confirm(Confirm::DiscardLines { repo_id: id, path, diff: text, selection: sel }));
                            } else {
                                s.discard_lines(id, path, text, sel);
                            }
                        });
                    }
                }
                Some(DiffEvent::OpenFile) => uis.defer(move |s, _| s.open_with_default_app(abs)),
                Some(DiffEvent::OpenSubmodule(path)) => {
                    let p = workdir.join(path);
                    uis.defer(move |s, _| s.add_repositories(vec![p]));
                }
                None => {}
            }
        }
        _ => {
            if loading {
                widgets::loading(ui, "Loading diff…");
            }
        }
    }
}

/// Port of `no-changes.tsx`: suggestions when the working directory is clean.
fn no_changes(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone()).unwrap_or_default();
    let remote = st.remote.as_ref().map(|r| r.name.clone());
    let ab = st.ahead_behind.unwrap_or_default();
    let has_upstream = st.current_branch().map(|b| b.upstream.is_some()).unwrap_or(false);
    let on_branch = st.current_branch().is_some();
    let has_stash = st.changes.stash_entry.is_some();
    let busy = st.is_busy();
    let editor = store.preferences.external_editor.clone().or_else(|| store.editors.first().map(|e| e.name.clone()));
    let web = store.remote_web_url(id);
    let fm = gd_core::integrations::file_manager_name();

    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            widgets::empty_header(ui, Icon::Check, p.success, "No local changes", "There are no uncommitted changes in this repository. Here are some suggestions for what to do next.");
        });
        ui.add_space(28.0);
        let card_w = (ui.available_width() - 64.0).clamp(320.0, 640.0);
        let card = |ui: &mut Ui, icon: Icon, title: &str, desc: &str, button: &str, primary: bool, enabled: bool| -> bool {
            let mut clicked = false;
            widgets::suggestion_card(ui, icon, title, desc, card_w, |ui| {
                clicked = if primary { widgets::primary_button(ui, button, enabled).clicked() } else { ui.add_enabled(enabled, egui::Button::new(button)).clicked() };
            });
            clicked
        };
        if let Some(remote) = &remote {
            if on_branch && !has_upstream {
                if card(ui, Icon::CloudUpload, "Publish your branch", &format!("The current branch hasn't been published to {remote} yet."), "Publish branch", true, !busy) {
                    uis.defer(move |s, _| s.push(id, false));
                }
            } else if ab.behind > 0 {
                if card(ui, Icon::ArrowDown, &format!("Pull {} commit{} from {remote}", ab.behind, if ab.behind == 1 { "" } else { "s" }), "The current branch is behind its upstream branch.", &format!("Pull {remote}"), true, !busy) {
                    uis.defer(move |s, _| s.pull(id));
                }
            } else if ab.ahead > 0 {
                if card(ui, Icon::ArrowUp, &format!("Push {} commit{} to {remote}", ab.ahead, if ab.ahead == 1 { "" } else { "s" }), "You have local commits that haven't been pushed.", &format!("Push {remote}"), true, !busy) {
                    uis.defer(move |s, _| s.push(id, false));
                }
            }
        }
        if has_stash && card(ui, Icon::Stash, "You have stashed changes", "Restore or discard the changes you stashed on this branch.", "View stash", false, true) {
            uis.defer(move |s, _| s.view_stash(id));
        }
        let editor_label = editor.clone().map(|e| format!("Open in {e}")).unwrap_or_else(|| "Open in editor".into());
        if card(ui, Icon::Code, "Open the repository in your external editor", "Select your editor in Options › Integrations", &editor_label, false, true) {
            let w = workdir.clone();
            uis.defer(move |s, _| s.open_in_editor(w));
        }
        if card(ui, Icon::Folder, &format!("View the files of your repository in {fm}"), "Ctrl+Shift+F", &format!("Show in {fm}"), false, true) {
            let w = workdir.clone();
            uis.defer(move |s, _| s.open_folder(w));
        }
        if let Some(url) = web {
            if card(ui, Icon::LinkExternal, "Open the repository page in your browser", &url, "View on remote", false, true) {
                uis.defer(move |s, _| s.open_url(url));
            }
        }
    });
}

/// Port of `stashing/stash-diff-viewer.tsx`.
fn stash_view(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, hl: &mut Highlighter, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let has_changes = !st.changes.working_directory.files.is_empty();
    let branch = st.changes.stash_entry.as_ref().map(|e| e.branch_name.clone()).unwrap_or_default();
    egui::Frame::NONE.fill(p.surface).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            icons::show(ui, Icon::Stash, 18.0, p.text_secondary);
            ui.label(egui::RichText::new("Stashed changes on ").size(14.0).color(p.text_secondary));
            ui.label(egui::RichText::new(&branch).font(semibold(14.0)).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::button(ui, Icon::Trash, "Discard").clicked() {
                    uis.defer(move |s, u| {
                        if s.preferences.confirm_discard_stash {
                            u.open(Dialog::Confirm(Confirm::DiscardStash { repo_id: id }));
                        } else {
                            s.drop_stash(id);
                        }
                    });
                }
                let restore = widgets::primary_button(ui, "Restore", !has_changes);
                if restore.on_disabled_hover_text("Restoring a stash is only possible without uncommitted changes. Commit or discard them first.").clicked() {
                    uis.defer(move |s, _| s.pop_stash(id));
                }
            });
        });
        if has_changes {
            ui.label(egui::RichText::new("Unable to restore stash when changes are present on your branch.").small().color(p.warning_text));
        }
    });
    widgets::hline(ui);
    let files = st.changes.stash_files.clone();
    let selected = st.changes.selected_stash_file.clone();
    let loaded = st.changes.diff.clone();
    egui::Panel::left(egui::Id::unique(("stash_files", id))).resizable(true).default_size(240.0).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for f in &files {
                let is_sel = selected.as_deref() == Some(f.path());
                let resp = widgets::list_row(ui, 30.0, is_sel, true, |ui, _rect, fg| {
                    widgets::path_label(ui, f.path(), widgets::STATUS_BADGE_RESERVE, fg, if is_sel { fg } else { p.text_secondary });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::status_badge_in_row(ui, f.status(), fg);
                    });
                });
                if resp.clicked() {
                    let file = f.clone();
                    uis.defer(move |s, _| s.select_stash_file(id, file));
                }
            }
        });
    });
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        if let (Some(d), Some(path)) = (loaded, selected) {
            let opts = diff_options(&store.preferences);
            if let Some(DiffEvent::OpenSubmodule(sub)) = diff_view::show_diff(ui, &d.key, &path, &d.diff, None, &opts, hl, &mut uis.stash_diff) {
                let root: PathBuf = store.repo_states.get(&id).and_then(|s| s.repo.as_ref()).map(|r| r.workdir.clone()).unwrap_or_default();
                uis.defer(move |s, _| s.add_repositories(vec![root.join(sub)]));
            }
        }
    });
}
