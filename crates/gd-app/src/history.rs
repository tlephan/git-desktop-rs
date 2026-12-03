//! The History tab. Port of `app/src/ui/history` (commit list, compare
//! sidebar, commit summary, changed files) and the commit context menu.

use crate::app::{ListFocus, UiState};
use crate::changes::diff_options;
use crate::dialogs::{self, Confirm, Dialog};
use crate::diff_view::{self, DiffEvent};
use crate::highlight::Highlighter;
use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use crate::widgets;
use egui::{Key, Ui};
use gd_core::AppStore;
use gd_models::*;
use std::collections::{HashMap, HashSet};

/// Which commit list the sidebar shows.
fn current_list(st: &gd_core::RepositoryState) -> (&[Commit], bool) {
    if let Some(c) = &st.history.compare {
        return (if c.show_behind { &c.behind } else { &c.ahead }, false);
    }
    if let Some(r) = &st.history.search_results {
        return (r, false);
    }
    (&st.history.commits, true)
}

pub fn sidebar(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let current_branch = st.current_branch().cloned();

    // Compare bar.
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
        if let Some(c) = &st.history.compare {
            ui.horizontal(|ui| {
                icons::show(ui, Icon::Branch, 16.0, p.text_secondary);
                ui.label(egui::RichText::new("Comparing with").color(p.text_secondary));
                ui.label(egui::RichText::new(&c.branch.name).font(semibold(13.0)).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::X, "Stop comparing").clicked() {
                        uis.defer(move |s, _| s.compare_with_branch(id, None));
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (behind, ahead) = (c.behind.len(), c.ahead.len());
                let show_behind = c.show_behind;
                let w = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                if segment(ui, show_behind, Icon::ArrowDown, &format!("Behind {behind}"), w).clicked() {
                    uis.defer(move |s, _| {
                        if let Some(c) = s.state_mut(id).and_then(|st| st.history.compare.as_mut()) {
                            c.show_behind = true;
                        }
                    });
                }
                if segment(ui, !show_behind, Icon::ArrowUp, &format!("Ahead {ahead}"), w).clicked() {
                    uis.defer(move |s, _| {
                        if let Some(c) = s.state_mut(id).and_then(|st| st.history.compare.as_mut()) {
                            c.show_behind = false;
                        }
                    });
                }
            });
        } else {
            let resp = widgets::search_input(ui, &mut uis.compare_filter, "Select branch to compare…", ui.available_width());
            // Grab focus when the picker opens, but never take it from another
            // field (a dialog or foldout drawn later in the frame would lose
            // every keystroke to this one).
            let nothing_focused = ui.ctx().memory(|m| m.focused().is_none());
            if uis.show_compare_list && nothing_focused && uis.dialogs.is_empty() && uis.foldout.is_none() && uis.compare_filter.is_empty() {
                resp.request_focus();
            }
            if resp.gained_focus() {
                uis.show_compare_list = true;
            }
        }
    });

    // Branch picker for compare.
    if st.history.compare.is_none() && uis.show_compare_list {
        let filter = uis.compare_filter.to_lowercase();
        let branches: Vec<Branch> = st
            .local_branches()
            .chain(st.remote_only_branches())
            .filter(|b| current_branch.as_ref().map(|c| c.name != b.name).unwrap_or(true))
            .filter(|b| filter.is_empty() || b.name.to_lowercase().contains(&filter))
            .cloned()
            .collect();
        widgets::hline(ui);
        egui::ScrollArea::vertical().max_height(ui.available_height() - 40.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for b in branches {
                let resp = widgets::list_row(ui, 30.0, false, false, |ui, _, fg| {
                    icons::show(ui, Icon::Branch, 16.0, p.text_secondary);
                    ui.add_space(2.0);
                    let w = ui.available_width();
                    widgets::truncated_label(ui, b.name.clone(), egui::TextStyle::Body.resolve(ui.style()), fg, w);
                });
                if resp.clicked() {
                    uis.show_compare_list = false;
                    uis.compare_filter.clear();
                    uis.defer(move |s, _| s.compare_with_branch(id, Some(b)));
                }
            }
        });
        widgets::hline(ui);
        egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
            if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(ui.available_width(), 28.0))).clicked() {
                uis.show_compare_list = false;
                uis.compare_filter.clear();
            }
        });
        return;
    }

    // Commit search.
    if st.history.compare.is_none() {
        let mut q = st.history.filter_text.clone();
        egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 8 }).show(ui, |ui| {
            if widgets::search_input(ui, &mut q, "Filter commits (message, author, SHA)", ui.available_width()).changed() {
                uis.defer(move |s, _| s.search_history(id, q));
            }
        });
    }
    widgets::hline(ui);

    // Merge bar for compare mode.
    if let (Some(c), Some(cur)) = (&st.history.compare, &current_branch) {
        if c.show_behind && !c.behind.is_empty() {
            let name = c.branch.name.clone();
            let preview = match &c.merge_preview {
                MergeTreeResult::Clean => format!("This will merge {} commit{} from {} into {}", c.behind.len(), if c.behind.len() == 1 { "" } else { "s" }, name, cur.name),
                MergeTreeResult::Conflicts { conflicted_files } => format!("There will be {conflicted_files} conflicted file{} when merging {name} into {}", if *conflicted_files == 1 { "" } else { "s" }, cur.name),
                MergeTreeResult::Loading => "Checking for conflicts…".into(),
                MergeTreeResult::Invalid => String::new(),
            };
            let conflicts = matches!(c.merge_preview, MergeTreeResult::Conflicts { .. });
            egui::Panel::bottom(egui::Id::unique(("compare_merge", id))).frame(egui::Frame::NONE.fill(p.sidebar).inner_margin(8.0)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    icons::show(ui, if conflicts { Icon::Alert } else { Icon::Merge }, 14.0, if conflicts { p.status_conflicted } else { p.text_secondary });
                    ui.label(egui::RichText::new(preview).size(12.0).color(if conflicts { p.status_conflicted } else { p.text_secondary }));
                });
                ui.add_space(4.0);
                let btn = egui::Button::new(egui::RichText::new(format!("Merge into {}", cur.name)).font(semibold(13.0)).color(egui::Color32::WHITE))
                    .fill(p.accent)
                    .stroke(egui::Stroke::NONE)
                    .min_size(egui::vec2(ui.available_width(), 30.0));
                if ui.add_enabled(!st.is_busy(), btn).clicked() {
                    uis.defer(move |s, _| {
                        s.merge_branch(id, name, false);
                        s.compare_with_branch(id, None);
                    });
                }
            });
        }
    }

    let (commits, is_main) = current_list(st);
    let selected = st.history.selected_shas.clone();
    // Rows check membership every frame; a set keeps that O(1) per row even
    // with a large multi-selection.
    let selected_set: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let ahead = if is_main && st.current_branch().map(|b| b.upstream.is_some()).unwrap_or(false) { st.ahead_behind.map(|a| a.ahead).unwrap_or(0) } else { 0 };
    let unpublished = is_main && st.current_branch().map(|b| b.upstream.is_none()).unwrap_or(false) && st.remote.is_some();
    let has_more = is_main && st.history.has_more;
    let loading = st.history.loading;
    let focused = uis.list_focus == ListFocus::History;
    let web = store.remote_web_url(id);
    let busy = st.is_busy();

    if commits.is_empty() {
        if loading {
            widgets::loading(ui, "Loading history…");
        } else {
            widgets::placeholder(ui, Icon::History, "No commits");
        }
        return;
    }

    // Keyboard navigation.
    // Dialogs are non-modal windows: keys must not move the list behind one.
    if focused && uis.dialogs.is_empty() && uis.foldout.is_none() && ui.ctx().memory(|m| m.focused().is_none()) {
        let pos = selected.first().and_then(|s| commits.iter().position(|c| &c.sha == s));
        let mv = ui.input(|i| if i.key_pressed(Key::ArrowDown) { 1 } else if i.key_pressed(Key::ArrowUp) { -1 } else { 0 });
        if mv != 0 {
            let next = match pos {
                Some(p) => (p as i64 + mv).clamp(0, commits.len() as i64 - 1) as usize,
                None => 0,
            };
            let sha = commits[next].sha.clone();
            uis.history_anchor = Some(next);
            uis.defer(move |s, _| s.select_commits(id, vec![sha]));
        }
    }

    let row_h = 52.0;
    let mut want_more = false;
    crate::widgets::show_rows(ui, egui::ScrollArea::vertical().auto_shrink([false; 2]), row_h, commits.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if range.end + 20 >= commits.len() && has_more && !loading {
            want_more = true;
        }
        for i in range {
            let c = &commits[i];
            let is_sel = selected_set.contains(c.sha.as_str());
            let is_unpushed = i < ahead || unpublished;
            let resp = widgets::list_row(ui, row_h, is_sel, focused, |ui, rect, fg| {
                let weak = if is_sel && focused { fg.gamma_multiply(0.8) } else { p.text_secondary };
                let painter = ui.painter().clone();
                let x = rect.left() + 10.0;
                let right_pad = if is_unpushed { 30.0 } else { 10.0 };
                let x = x + 2.0;
                let mut tag_w = 0.0;
                for t in c.tags.iter().take(2) {
                    let g = painter.layout_no_wrap(t.clone(), egui::FontId::proportional(10.5), p.accent);
                    tag_w += g.size().x + 30.0;
                }
                let max_w = rect.width() - 20.0 - right_pad - tag_w;
                let summary = painter.layout(c.summary.clone(), semibold(13.0), fg, f32::INFINITY);
                let summary = if summary.size().x > max_w {
                    let mut job = egui::text::LayoutJob::simple_singleline(c.summary.clone(), semibold(13.0), fg);
                    job.wrap = egui::text::TextWrapping { max_width: max_w.max(20.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                    ui.fonts_mut(|f| f.layout_job(job))
                } else {
                    summary
                };
                let sw = summary.size().x;
                painter.galley(egui::pos2(x, rect.top() + 9.0), summary, fg);
                let mut tx = x + sw + 8.0;
                let (tag_bg, tag_fg) = if is_sel && focused { (egui::Color32::from_white_alpha(40), fg) } else { (p.tag_bg, p.accent) };
                for t in c.tags.iter().take(2) {
                    let g = painter.layout_no_wrap(t.clone(), egui::FontId::proportional(10.5), tag_fg);
                    let r = egui::Rect::from_min_size(egui::pos2(tx, rect.top() + 9.0), g.size() + egui::vec2(24.0, 2.0));
                    painter.rect_filled(r, r.height() / 2.0, tag_bg);
                    icons::paint_centered(ui, Icon::Tag, egui::pos2(r.left() + 10.0, r.center().y), 10.0, tag_fg);
                    painter.galley(r.min + egui::vec2(17.0, 1.0), g, tag_fg);
                    tx += r.width() + 4.0;
                }
                widgets::avatar(&mut ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(egui::pos2(x, rect.top() + 26.0), egui::vec2(16.0, 16.0)))), &c.author.name, &c.author.email, 16.0);
                let meta = format!("{} · {}", c.author.name, widgets::relative_time(c.author.timestamp));
                painter.text(egui::pos2(x + 22.0, rect.top() + 34.0), egui::Align2::LEFT_CENTER, meta, egui::FontId::proportional(11.5), weak);
                if is_unpushed {
                    icons::paint_centered(ui, Icon::ArrowUp, egui::pos2(rect.right() - 18.0, rect.center().y), 14.0, if is_sel && focused { fg } else { p.accent });
                }
                painter.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0f32, p.border_muted));
            });
            if is_unpushed {
                resp.clone().on_hover_text(if unpublished { "This commit hasn't been published yet" } else { "This commit hasn't been pushed to the remote yet" });
            }
            if resp.clicked() {
                uis.list_focus = ListFocus::History;
                let mods = ui.input(|i| i.modifiers);
                let new_sel: Vec<String> = if mods.shift {
                    // The anchor is an index into the list shown when it was
                    // set; only trust it if it still points at a selected
                    // commit (the list may have been filtered or reloaded).
                    let anchor = uis.history_anchor.filter(|&a| commits.get(a).is_some_and(|c| selected_set.contains(c.sha.as_str()))).unwrap_or(i);
                    let (a, b) = (anchor.min(i), anchor.max(i));
                    commits[a..=b].iter().map(|c| c.sha.clone()).collect()
                } else if mods.command {
                    let mut s = selected.clone();
                    if let Some(pos) = s.iter().position(|x| x == &c.sha) {
                        s.remove(pos);
                    } else {
                        s.push(c.sha.clone());
                    }
                    // Keep newest-first order.
                    s.sort_by_key(|sha| commits.iter().position(|c| &c.sha == sha).unwrap_or(usize::MAX));
                    uis.history_anchor = Some(i);
                    s
                } else {
                    uis.history_anchor = Some(i);
                    vec![c.sha.clone()]
                };
                uis.defer(move |s, _| s.select_commits(id, new_sel));
            }
            if resp.secondary_clicked() && !is_sel {
                let sha = c.sha.clone();
                uis.defer(move |s, _| s.select_commits(id, vec![sha]));
            }
            // Built only while the menu is open (not per selected row per frame).
            let sel_commits = || -> Vec<Commit> {
                if is_sel && selected.len() > 1 {
                    commits.iter().filter(|x| selected_set.contains(x.sha.as_str())).cloned().collect()
                } else {
                    vec![c.clone()]
                }
            };
            commit_context_menu(&resp, uis, id, c, i, is_main, is_unpushed, sel_commits, current_branch.as_ref(), web.as_deref(), busy);
        }
    });
    if want_more {
        uis.defer(move |s, _| s.load_history(id, true));
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_context_menu(resp: &egui::Response, uis: &mut UiState, id: u64, c: &Commit, index: usize, is_main: bool, unpushed: bool, selection: impl FnOnce() -> Vec<Commit>, current: Option<&Branch>, web: Option<&str>, busy: bool) {
    let commit = c.clone();
    let current = current.cloned();
    let web = web.map(|w| w.to_string());
    resp.context_menu(|ui| {
        let selection = selection();
        if selection.len() > 1 {
            let n = selection.len();
            let contiguous = is_main;
            if ui.add_enabled(contiguous && !busy && n >= 2, egui::Button::new(format!("Squash {n} commits…"))).clicked() {
                let sel = selection.clone();
                uis.defer(move |_, u| u.open(dialogs::misc::squash_dialog(id, sel)));
                ui.close();
            }
            if ui.add_enabled(!busy, egui::Button::new(format!("Cherry-pick {n} commits…"))).clicked() {
                let sel: Vec<CommitOneLine> = selection.iter().map(|c| c.one_line()).collect();
                uis.defer(move |s, u| u.open(dialogs::branch::choose_branch(s, id, dialogs::branch::ChoosePurpose::CherryPick(sel))));
                ui.close();
            }
            if ui.button("Copy SHAs").clicked() {
                ui.ctx().copy_text(selection.iter().map(|c| c.sha.clone()).collect::<Vec<_>>().join(" "));
                ui.close();
            }
            return;
        }
        let is_head = is_main && index == 0;
        if is_head {
            if ui.add_enabled(!busy, egui::Button::new("Amend commit…")).clicked() {
                uis.defer(move |s, _| {
                    s.start_amend(id);
                });
                ui.close();
            }
            if ui.add_enabled(unpushed && !busy, egui::Button::new("Undo commit…")).on_disabled_hover_text("Only unpushed commits can be undone").clicked() {
                let c2 = commit.clone();
                uis.defer(move |s, u| {
                    if s.preferences.confirm_undo_commit {
                        u.open(Dialog::Confirm(Confirm::UndoCommit { repo_id: id, commit: c2 }));
                    } else {
                        s.undo_commit(id, c2);
                    }
                });
                ui.close();
            }
        }
        if is_main && !is_head && ui.add_enabled(!busy, egui::Button::new("Reset to commit…")).clicked() {
            let (sha, summary) = (commit.sha.clone(), commit.summary.clone());
            uis.defer(move |_, u| u.open(Dialog::Confirm(Confirm::ResetToCommit { repo_id: id, sha, summary })));
            ui.close();
        }
        if ui.add_enabled(!busy, egui::Button::new("Check out commit")).clicked() {
            let sha = commit.sha.clone();
            uis.defer(move |s, u| {
                if s.preferences.confirm_check_out_commit {
                    u.open(Dialog::Confirm(Confirm::CheckoutCommit { repo_id: id, sha }));
                } else {
                    s.checkout_commit(id, sha);
                }
            });
            ui.close();
        }
        if is_main && unpushed {
            ui.menu_button("Reorder", |ui| {
                if ui.add_enabled(index > 0 && !busy, egui::Button::new("Move up")).clicked() {
                    let c2 = commit.clone();
                    uis.defer(move |s, _| s.reorder_commit(id, c2, true));
                    ui.close();
                }
                if ui.add_enabled(!busy, egui::Button::new("Move down")).clicked() {
                    let c2 = commit.clone();
                    uis.defer(move |s, _| s.reorder_commit(id, c2, false));
                    ui.close();
                }
            });
        }
        if ui.add_enabled(!busy && current.is_some(), egui::Button::new("Revert changes in commit")).clicked() {
            let c2 = commit.clone();
            uis.defer(move |s, _| s.revert_commit(id, c2));
            ui.close();
        }
        ui.separator();
        if ui.button("Create branch from commit").clicked() {
            let (sha, summary) = (commit.sha.clone(), commit.summary.clone());
            uis.defer(move |s, u| u.open(dialogs::branch::create_branch_dialog(s, id, Some(dialogs::branch::BranchStart::Commit { sha, summary }))));
            ui.close();
        }
        if ui.button("Create tag…").clicked() {
            let sha = commit.sha.clone();
            uis.defer(move |_, u| u.open(Dialog::CreateTag { repo_id: id, sha, name: String::new() }));
            ui.close();
        }
        if !commit.tags.is_empty() {
            ui.menu_button("Delete tag", |ui| {
                for t in &commit.tags {
                    if ui.button(t).clicked() {
                        let name = t.clone();
                        uis.defer(move |_, u| u.open(Dialog::DeleteTag { repo_id: id, name }));
                        ui.close();
                    }
                }
            });
        }
        if ui.add_enabled(!busy, egui::Button::new("Cherry-pick commit…")).clicked() {
            let sel = vec![commit.one_line()];
            uis.defer(move |s, u| u.open(dialogs::branch::choose_branch(s, id, dialogs::branch::ChoosePurpose::CherryPick(sel))));
            ui.close();
        }
        ui.separator();
        if ui.button("Copy SHA").clicked() {
            ui.ctx().copy_text(commit.sha.clone());
            ui.close();
        }
        if !commit.tags.is_empty() && ui.button("Copy tag").clicked() {
            ui.ctx().copy_text(commit.tags.join(" "));
            ui.close();
        }
        if let Some(w) = &web {
            if ui.add_enabled(!unpushed, egui::Button::new("View on remote")).clicked() {
                let url = format!("{w}/commit/{}", commit.sha);
                uis.defer(move |s, _| s.open_url(url));
                ui.close();
            }
        }
    });
}

pub fn content(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, hl: &mut Highlighter, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let shas = st.history.selected_shas.clone();
    if shas.is_empty() {
        widgets::placeholder(ui, Icon::Commit, "No commit selected");
        return;
    }
    let all = || {
        st.history
            .commits
            .iter()
            .chain(st.history.search_results.iter().flatten())
            .chain(st.history.compare.iter().flat_map(|c| c.ahead.iter().chain(c.behind.iter())))
    };
    // One pass over the loaded commits, not one per selected SHA: this runs
    // every frame, and a range selection can hold thousands of commits.
    let commits: Vec<Commit> = if let [sha] = shas.as_slice() {
        all().find(|c| &c.sha == sha).cloned().into_iter().collect()
    } else {
        let wanted: HashSet<&str> = shas.iter().map(String::as_str).collect();
        let mut by_sha: HashMap<&str, &Commit> = HashMap::with_capacity(wanted.len());
        for c in all().filter(|c| wanted.contains(c.sha.as_str())) {
            by_sha.entry(c.sha.as_str()).or_insert(c);
        }
        shas.iter().filter_map(|s| by_sha.get(s.as_str()).map(|c| (*c).clone())).collect()
    };
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone()).unwrap_or_default();
    let changeset = st.history.changeset.clone();
    let selected_file = st.history.selected_file.clone();
    let loaded = st.history.diff.clone();
    let diff_loading = st.history.diff_loading;

    // Commit summary header. Port of `commit-summary.tsx`.
    egui::Frame::NONE.fill(p.surface).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if commits.len() > 1 {
            ui.label(egui::RichText::new(format!("Showing changes from {} commits", commits.len())).font(semibold(15.0)).color(p.text));
            if let (Some(newest), Some(oldest)) = (commits.first(), commits.last()) {
                ui.label(egui::RichText::new(format!("{} … {}", oldest.short_sha, newest.short_sha)).monospace().color(p.text_secondary));
            }
        } else if let Some(c) = commits.first() {
            ui.label(egui::RichText::new(&c.summary).font(semibold(16.0)).color(p.text));
            if !c.body.trim().is_empty() {
                let lines = c.body.trim().lines().count();
                let expanded_id = egui::Id::unique(("commit_body_expanded", &c.sha));
                let mut expanded = ui.ctx().data(|d| d.get_temp::<bool>(expanded_id).unwrap_or(false));
                let body = if lines > 6 && !expanded { c.body.trim().lines().take(6).collect::<Vec<_>>().join("\n") } else { c.body.trim().to_string() };
                ui.add(egui::Label::new(egui::RichText::new(body).color(p.text)).selectable(true));
                if lines > 6 && ui.small_button(if expanded { "Show less" } else { "Show more" }).clicked() {
                    expanded = !expanded;
                    ui.ctx().data_mut(|d| d.insert_temp(expanded_id, expanded));
                }
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                widgets::avatar(ui, &c.author.name, &c.author.email, 20.0);
                ui.label(egui::RichText::new(&c.author.name).font(semibold(13.0)).color(p.text));
                for a in &c.co_authors {
                    widgets::avatar(ui, &a.name, &a.email, 20.0);
                    ui.label(&a.name);
                }
                if !c.authored_by_committer {
                    ui.label(egui::RichText::new(format!("committed by {}", c.committer.name)).color(p.text_secondary));
                }
                ui.label(egui::RichText::new(widgets::relative_time(c.author.timestamp)).color(p.text_secondary)).on_hover_text(c.author.date_with_offset().format("%A, %B %e, %Y at %H:%M %:z").to_string());
                ui.add_space(4.0);
                icons::show(ui, Icon::Commit, 14.0, p.text_secondary);
                ui.label(egui::RichText::new(&c.short_sha).monospace().color(p.text_secondary));
                if icons::icon_button(ui, Icon::Copy, &format!("Copy SHA {}", c.sha)).clicked() {
                    ui.ctx().copy_text(c.sha.clone());
                }
                for t in &c.tags {
                    widgets::tag_badge(ui, t);
                }
            });
        }
        if let Some(cs) = &changeset {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                icons::show(ui, Icon::FileDiff, 14.0, p.text_secondary);
                ui.label(egui::RichText::new(format!("{} changed file{}", cs.files.len(), if cs.files.len() == 1 { "" } else { "s" })).color(p.text_secondary));
                ui.label(egui::RichText::new(format!("+{}", cs.lines_added)).font(semibold(12.5)).color(p.status_new));
                ui.label(egui::RichText::new(format!("−{}", cs.lines_deleted)).font(semibold(12.5)).color(p.status_deleted));
            });
        }
    });
    widgets::hline(ui);

    let Some(cs) = changeset else {
        widgets::loading(ui, "Loading changes…");
        return;
    };
    egui::Panel::left(egui::Id::unique(("history_files", id))).resizable(true).default_size(260.0).size_range(160.0..=500.0).show(ui, |ui| {
        crate::widgets::show_rows(ui, egui::ScrollArea::vertical().auto_shrink([false; 2]), 30.0, cs.files.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for f in &cs.files[range] {
                let is_sel = selected_file.as_deref() == Some(f.path());
                let resp = widgets::list_row(ui, 30.0, is_sel, true, |ui, _rect, fg| {
                    widgets::path_label(ui, f.path(), widgets::STATUS_BADGE_RESERVE, fg, if is_sel { fg.gamma_multiply(0.8) } else { p.text_secondary });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::status_badge_in_row(ui, f.status(), fg);
                    });
                });
                if resp.clicked() {
                    let path = f.path().to_string();
                    uis.defer(move |s, _| s.select_history_file(id, path));
                }
                let abs = workdir.join(f.path());
                let rel = f.path().to_string();
                resp.context_menu(|ui| {
                    if ui.button("Copy file path").clicked() {
                        ui.ctx().copy_text(abs.display().to_string());
                        ui.close();
                    }
                    if ui.button("Copy relative file path").clicked() {
                        ui.ctx().copy_text(rel.clone());
                        ui.close();
                    }
                    ui.separator();
                    let exists = abs.exists();
                    if ui.add_enabled(exists, egui::Button::new(format!("Show in {}", gd_core::integrations::file_manager_name()))).clicked() {
                        let a = abs.clone();
                        uis.defer(move |s, _| s.show_in_folder(a));
                        ui.close();
                    }
                    if ui.add_enabled(exists, egui::Button::new("Open in external editor")).clicked() {
                        let a = abs.clone();
                        uis.defer(move |s, _| s.open_in_editor(a));
                        ui.close();
                    }
                    if ui.add_enabled(exists, egui::Button::new("Open with default program")).clicked() {
                        let a = abs.clone();
                        uis.defer(move |s, _| s.open_with_default_app(a));
                        ui.close();
                    }
                });
            }
        });
    });
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        let Some(path) = selected_file else { return };
        let status = cs.files.iter().find(|f| f.path() == path).map(|f| f.status().clone());
        if diff_view::diff_header(ui, &path, status.as_ref(), &mut store.preferences, true, |_| {}) {
            let p2 = path.clone();
            uis.defer(move |s, _| {
                s.save_preferences();
                s.select_history_file(id, p2);
            });
        }
        // While another file's diff loads, don't show the previous file's
        // diff under this file's header (keys are "<shas>:<path>#<gen>").
        let expected_key = format!("{}:{}", shas.join(","), path);
        let loaded = loaded.filter(|d| d.key.rsplit_once('#').map(|(base, _)| base) == Some(expected_key.as_str()));
        match loaded {
            Some(d) => {
                let opts = diff_options(&store.preferences);
                if let Some(DiffEvent::OpenSubmodule(sub)) = diff_view::show_diff(ui, &d.key, &path, &d.diff, None, &opts, hl, &mut uis.history_diff) {
                    let p = workdir.join(sub);
                    uis.defer(move |s, _| s.add_repositories(vec![p]));
                }
            }
            None if diff_loading => widgets::loading(ui, "Loading diff…"),
            None => {}
        }
    });
}

/// One half of a two-way segmented control (Behind / Ahead).
fn segment(ui: &mut Ui, active: bool, icon: Icon, text: &str, width: f32) -> egui::Response {
    let p = Palette::current(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
    let (bg, fg, stroke) = if active { (p.background, p.text, p.border) } else if resp.hovered() { (p.hover, p.text, p.border_muted) } else { (p.surface, p.text_secondary, p.border_muted) };
    ui.painter().rect(rect, 6.0, bg, egui::Stroke::new(1.0f32, stroke), egui::StrokeKind::Inside);
    let g = ui.painter().layout_no_wrap(text.to_string(), if active { semibold(12.5) } else { egui::FontId::proportional(12.5) }, fg);
    let total = 14.0 + 6.0 + g.size().x;
    let x = rect.center().x - total / 2.0;
    icons::paint_centered(ui, icon, egui::pos2(x + 7.0, rect.center().y), 14.0, fg);
    ui.painter().galley(egui::pos2(x + 20.0, rect.center().y - g.size().y / 2.0), g, fg);
    resp
}
