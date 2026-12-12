//! The dark toolbar and its foldouts. Port of `app/src/ui/toolbar`
//! (repository/branch dropdowns, push-pull button), `repositories-list` and
//! `branches/branches-container.tsx`.

use crate::app::{switch_branch, Foldout, UiState};
use crate::dialogs::{self, Confirm, Dialog};
use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use crate::widgets;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use gd_core::AppStore;
use gd_models::*;

const TOOLBAR_HEIGHT: f32 = 54.0;

/// What the push/pull button will do. Port of `push-pull-button.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PushPull {
    NoRemote,
    Unborn,
    Detached,
    Publish,
    Pull,
    Push,
    Fetch,
}

struct ToolbarButton<'a> {
    width: f32,
    icon: Icon,
    title: &'a str,
    value: &'a str,
    open: bool,
    enabled: bool,
    dropdown: bool,
    progress: Option<f32>,
    tooltip: Option<String>,
    /// Rotate the icon continuously (network operation in flight).
    spin: bool,
}

fn toolbar_button(ui: &mut Ui, b: ToolbarButton<'_>) -> egui::Response {
    let p = Palette::current(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(b.width, TOOLBAR_HEIGHT), if b.enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, b.enabled, format!("{}: {}", b.title, b.value)));
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && b.enabled, 0.08);
    let bg = if b.open {
        Some(p.background)
    } else if hover > 0.0 {
        Some(p.toolbar_hover.gamma_multiply(hover))
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, 0.0, bg);
    }
    if let Some(v) = b.progress {
        let w = rect.width() * v.clamp(0.0, 1.0);
        ui.painter().rect_filled(Rect::from_min_size(rect.min, egui::vec2(w, rect.height())), 0.0, p.accent.gamma_multiply(0.25));
    }
    let (fg, fg2) = if b.open { (p.text, p.text_secondary) } else { (p.toolbar_text, p.toolbar_text_secondary) };
    let fg = if b.enabled { fg } else { fg2 };
    let icon_center = egui::pos2(rect.left() + 22.0, rect.center().y);
    if b.spin {
        // One turn per second; keep repainting while the operation runs.
        let t = ui.input(|i| i.time);
        icons::paint_rotated(ui, b.icon, icon_center, 16.0, fg, (t.fract() * std::f64::consts::TAU) as f32);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    } else {
        icons::paint_centered(ui, b.icon, icon_center, 16.0, fg);
    }
    let text_x = rect.left() + 42.0;
    let max_w = b.width - 42.0 - if b.dropdown { 34.0 } else { 12.0 };
    let title = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(b.title.to_string(), FontId::proportional(11.5), fg2);
        job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        f.layout_job(job)
    });
    ui.painter().galley(egui::pos2(text_x, rect.center().y - 17.0), title, fg2);
    let value = ui.fonts_mut(|f| {
        let mut job = egui::text::LayoutJob::simple_singleline(b.value.to_string(), semibold(13.5), fg);
        job.wrap = egui::text::TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        f.layout_job(job)
    });
    ui.painter().galley(egui::pos2(text_x, rect.center().y - 1.0), value, fg);
    if b.dropdown {
        icons::paint_centered(ui, Icon::ChevronDown, egui::pos2(rect.right() - 18.0, rect.center().y), 14.0, fg2);
    }
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0f32, p.toolbar_border));
    match b.tooltip {
        Some(t) if !b.open => resp.on_hover_text(t),
        _ => resp,
    }
}

pub fn show(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState) {
    let ctx = &ui.ctx().clone();
    let p = Palette::current(ctx);
    egui::Panel::top("toolbar")
        .exact_size(TOOLBAR_HEIGHT)
        .frame(egui::Frame::NONE.fill(p.toolbar_bg))
        .show_separator_line(false)
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0f32, p.toolbar_border));
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            ui.horizontal(|ui| {
                // Repository button.
                let repo_name = store.selected().map(|(r, _)| r.display_name()).unwrap_or_else(|| "Select a repository".into());
                let repo_tip = store.selected().map(|(r, _)| r.main_worktree_path.clone().unwrap_or_else(|| r.path.clone()).display().to_string());
                let w = ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("repo_sidebar_width"))).unwrap_or(store.preferences.sidebar_width).max(220.0);
                let resp = toolbar_button(
                    ui,
                    ToolbarButton {
                        width: w,
                        icon: Icon::Repo,
                        title: "Current repository",
                        value: &repo_name,
                        open: uis.foldout == Some(Foldout::Repositories),
                        enabled: true,
                        dropdown: true,
                        progress: None,
                        tooltip: repo_tip,
                        spin: false,
                    },
                );
                if resp.clicked() {
                    uis.toggle_foldout(Foldout::Repositories);
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("foldout_anchor_repo"), resp.rect));

                let Some(id) = store.selected_repository else { return };
                let Some(st) = store.repo_states.get(&id) else { return };
                if st.repo.is_none() {
                    return;
                }

                // Worktree button: shown once the repository has linked
                // worktrees (or always, per preference). Port of
                // `worktree-dropdown.tsx`.
                let busy = st.is_busy();
                let wt_open = uis.foldout == Some(Foldout::Worktrees);
                if st.worktrees.len() > 1 || store.preferences.always_show_worktree_list || wt_open {
                    let wt_tip = st.repo.as_ref().map(|r| r.workdir.display().to_string());
                    let value = store
                        .current_worktree(id)
                        .map(|w| w.display_name())
                        .or_else(|| st.repo.as_ref().and_then(|r| r.workdir.file_name()).map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_default();
                    let resp = toolbar_button(
                        ui,
                        ToolbarButton {
                            width: 230.0,
                            icon: Icon::Folder,
                            title: "Current worktree",
                            value: &value,
                            open: wt_open,
                            enabled: !busy,
                            dropdown: true,
                            progress: None,
                            tooltip: wt_tip,
                            spin: false,
                        },
                    );
                    if resp.clicked() {
                        uis.toggle_foldout(Foldout::Worktrees);
                    }
                    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("foldout_anchor_worktree"), resp.rect));
                }
                let Some(st) = store.repo_states.get(&id) else { return };

                // Branch button.
                let (title, value) = match &st.tip {
                    Tip::Valid { branch } => ("Current branch", branch.name.clone()),
                    Tip::Unborn { ref_name } => ("Current branch", ref_name.clone()),
                    Tip::Detached { current_sha } => ("Detached HEAD", current_sha[..current_sha.len().min(7)].to_string()),
                    Tip::Unknown => ("Current branch", "Unknown".to_string()),
                };
                let checkout = st.operation.as_ref().filter(|o| o.kind == ProgressKind::Checkout);
                let checkout_progress = checkout.map(|o| o.progress.as_ref().map(|p| p.value).unwrap_or(0.0));
                let (title, value) = if let Some(op) = checkout {
                    ("Switching to branch", op.progress.as_ref().and_then(|p| p.description.clone()).unwrap_or(value))
                } else if st.changes.conflict_state.is_some() {
                    ("Resolve conflicts", value)
                } else {
                    (title, value)
                };
                let resp = toolbar_button(
                    ui,
                    ToolbarButton {
                        width: 240.0,
                        icon: Icon::Branch,
                        title,
                        value: &value,
                        open: uis.foldout == Some(Foldout::Branches),
                        enabled: !busy,
                        dropdown: true,
                        progress: checkout_progress,
                        tooltip: Some(value.clone()),
                        spin: false,
                    },
                );
                if resp.clicked() {
                    uis.toggle_foldout(Foldout::Branches);
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("foldout_anchor_branch"), resp.rect));

                // Push / pull / fetch button.
                push_pull_button(ui, store, uis, id);
            });
        });
}

fn push_pull_state(st: &gd_core::RepositoryState) -> PushPull {
    if st.remote.is_none() {
        return PushPull::NoRemote;
    }
    match &st.tip {
        Tip::Unborn { .. } => return PushPull::Unborn,
        Tip::Detached { .. } => return PushPull::Detached,
        Tip::Unknown => return PushPull::Fetch,
        Tip::Valid { branch } => {
            if branch.upstream.is_none() {
                return PushPull::Publish;
            }
        }
    }
    match st.ahead_behind {
        Some(ab) if ab.behind > 0 => PushPull::Pull,
        Some(ab) if ab.ahead > 0 => PushPull::Push,
        _ => PushPull::Fetch,
    }
}

/// Apply the transparent menu-item look to buttons in a popup.
pub fn menu_style(ui: &mut Ui) {
    let style = ui.style_mut();
    style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    style.visuals.widgets.active.bg_stroke = Stroke::NONE;
    style.spacing.button_padding = egui::vec2(8.0, 5.0);
    style.spacing.item_spacing.y = 2.0;
}

fn menu_item(ui: &mut Ui, icon: Icon, text: String, enabled: bool) -> bool {
    let p = Palette::current(ui.ctx());
    let color = if enabled { p.text } else { p.text_placeholder };
    let btn = egui::Button::image_and_text(icon.image(14.0, color), text).min_size(egui::vec2(ui.available_width(), 28.0));
    ui.add_enabled(enabled, btn).clicked()
}

fn push_pull_button(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(st) = store.repo_states.get(&id) else { return };
    let state = push_pull_state(st);
    let remote_name = st.remote.as_ref().map(|r| r.name.clone()).unwrap_or_default();
    let ab = st.ahead_behind.unwrap_or_default();
    let last_fetched = st.last_fetched.map(|t| format!("Last fetched {}", widgets::relative_time(widgets::system_time_secs(t)))).unwrap_or_else(|| "Never fetched".into());
    let network_op = st.operation.as_ref().filter(|o| matches!(o.kind, ProgressKind::Fetch | ProgressKind::Pull | ProgressKind::Push));
    let busy = st.is_busy();

    let (icon, title, value, enabled) = if let Some(op) = network_op {
        let title = op.progress.as_ref().map(|p| p.title.clone()).unwrap_or_else(|| match op.kind {
            ProgressKind::Fetch => format!("Fetching {remote_name}"),
            ProgressKind::Pull => format!("Pulling {remote_name}"),
            _ => format!("Pushing to {remote_name}"),
        });
        let desc = op.progress.as_ref().and_then(|p| p.description.clone()).unwrap_or_else(|| "Hang on…".into());
        (Icon::Sync, title, desc, false)
    } else {
        match state {
            PushPull::NoRemote => (Icon::CloudUpload, "Add a remote".to_string(), "Open repository settings".to_string(), true),
            PushPull::Unborn => (Icon::CloudUpload, "Publish branch".into(), "Commit before publishing".into(), false),
            PushPull::Detached => (Icon::Sync, format!("Fetch {remote_name}"), "Cannot push a detached HEAD".into(), false),
            PushPull::Publish => (Icon::CloudUpload, "Publish branch".into(), format!("Publish this branch to {remote_name}"), !busy),
            PushPull::Pull => (Icon::ArrowDown, format!("Pull {remote_name}"), last_fetched.clone(), !busy),
            PushPull::Push => (Icon::ArrowUp, format!("Push {remote_name}"), last_fetched.clone(), !busy),
            PushPull::Fetch => (Icon::Sync, format!("Fetch {remote_name}"), last_fetched.clone(), !busy),
        }
    };
    let progress = network_op.and_then(|o| o.progress.as_ref().map(|p| p.value));
    let resp = toolbar_button(
        ui,
        ToolbarButton {
            width: 270.0,
            icon,
            title: &value,
            value: &title,
            open: false,
            enabled,
            dropdown: false,
            progress,
            tooltip: None,
            spin: network_op.is_some(),
        },
    );
    // Ahead/behind counters (right-aligned inside the button).
    if network_op.is_none() && (ab.ahead > 0 || ab.behind > 0) {
        let mut x = resp.rect.right() - 14.0;
        for (n, arrow) in [(ab.ahead, Icon::ArrowUp), (ab.behind, Icon::ArrowDown)] {
            if n == 0 {
                continue;
            }
            icons::paint_centered(ui, arrow, egui::pos2(x - 6.0, resp.rect.center().y + 8.0), 12.0, p.toolbar_text);
            let g = ui.painter().layout_no_wrap(n.to_string(), semibold(12.0), p.toolbar_text);
            x -= 14.0 + g.size().x;
            ui.painter().galley(egui::pos2(x, resp.rect.center().y + 8.0 - g.size().y / 2.0), g, p.toolbar_text);
            x -= 8.0;
        }
    }
    if resp.clicked() {
        match state {
            PushPull::NoRemote => uis.defer(move |s, u| {
                if let Some(d) = dialogs::repo::settings_dialog(s, id) {
                    u.open(d);
                }
            }),
            PushPull::Publish | PushPull::Push => uis.defer(move |s, _| s.push(id, false)),
            PushPull::Pull => uis.defer(move |s, _| s.pull(id)),
            PushPull::Fetch => uis.defer(move |s, _| s.fetch(id, FetchType::UserInitiatedTask)),
            _ => {}
        }
    }

    // Dropdown with every network action.
    let menu_enabled = state != PushPull::NoRemote && !busy;
    let (rect, chevron) = ui.allocate_exact_size(egui::vec2(36.0, TOOLBAR_HEIGHT), if menu_enabled { Sense::click() } else { Sense::hover() });
    chevron.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, menu_enabled, "More push and pull options"));
    let popup_id = egui::Id::unique("push_pull_menu");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    if open || (chevron.hovered() && menu_enabled) {
        ui.painter().rect_filled(rect, 0.0, p.toolbar_hover);
    }
    icons::paint_centered(ui, Icon::ChevronDown, rect.center(), 14.0, if menu_enabled { p.toolbar_text } else { p.toolbar_text_secondary });
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0f32, p.toolbar_border));
    egui::Popup::menu(&chevron).id(popup_id).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
        ui.set_min_width(240.0);
        menu_style(ui);
        if menu_item(ui, Icon::Sync, format!("Fetch {remote_name}"), true) {
            uis.defer(move |s, _| s.fetch(id, FetchType::UserInitiatedTask));
        }
        if menu_item(ui, Icon::ArrowDown, format!("Pull {remote_name}"), state != PushPull::Publish && state != PushPull::Detached) {
            uis.defer(move |s, _| s.pull(id));
        }
        if menu_item(ui, Icon::ArrowUp, format!("Push to {remote_name}"), state != PushPull::Detached && state != PushPull::Unborn) {
            uis.defer(move |s, _| s.push(id, false));
        }
        if menu_item(ui, Icon::Alert, format!("Force push to {remote_name}…"), state != PushPull::Detached && state != PushPull::Unborn && state != PushPull::Publish) {
            uis.defer(move |s, u| {
                if s.preferences.confirm_force_push {
                    u.open(Dialog::Confirm(Confirm::ForcePush { repo_id: id }));
                } else {
                    s.push(id, true);
                }
            });
        }
        ui.separator();
        if menu_item(ui, Icon::Tag, "Push tags".into(), true) {
            uis.defer(move |s, _| s.push_tags(id));
        }
    });
}

// ---------------------------------------------------------------------------
// Foldouts
// ---------------------------------------------------------------------------

pub fn show_foldouts(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState) {
    let Some(f) = uis.foldout else { return };
    let anchor_id = match f {
        Foldout::Repositories => "foldout_anchor_repo",
        Foldout::Branches => "foldout_anchor_branch",
        Foldout::Worktrees => "foldout_anchor_worktree",
    };
    let Some(anchor) = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique(anchor_id))) else {
        uis.foldout = None;
        return;
    };
    let p = Palette::current(ctx);
    let screen = ctx.content_rect();
    let height = (screen.bottom() - anchor.bottom() - 24.0).clamp(200.0, 640.0);
    let width = 380.0f32.max(anchor.width());
    let area = egui::Area::new(egui::Id::unique("foldout"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(anchor.left(), anchor.bottom()))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(p.background)
                .stroke(Stroke::new(1.0f32, p.border))
                .corner_radius(egui::CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 })
                .shadow(ctx.global_style().visuals.popup_shadow)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_height(height);
                    match f {
                        Foldout::Repositories => repository_list(ui, store, uis),
                        Foldout::Branches => branch_list(ui, store, uis),
                        Foldout::Worktrees => worktree_list(ui, store, uis),
                    }
                });
        });
    // Close on click outside the foldout and its toolbar button.
    if !uis.foldout_just_opened && ctx.input(|i| i.pointer.any_pressed()) {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            let inside_menu = egui::Popup::is_any_open(ctx);
            if !area.response.rect.contains(pos) && !anchor.contains(pos) && !inside_menu {
                uis.foldout = None;
            }
        }
    }
    uis.foldout_just_opened = false;
}

fn filter_row(ui: &mut Ui, text: &mut String, focus: bool, button_width: f32, add_button: impl FnOnce(&mut Ui)) -> bool {
    let mut enter = false;
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let resp = widgets::search_input(ui, text, "Filter", ui.available_width() - button_width - 8.0);
            if focus {
                resp.request_focus();
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                enter = true;
            }
            add_button(ui);
        });
    });
    widgets::hline(ui);
    enter
}

fn matches_filter(name: &str, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    // Fuzzy subsequence match, case-insensitive (Desktop uses fuzzaldrin).
    let name = name.to_lowercase();
    let mut chars = name.chars();
    filter.to_lowercase().chars().filter(|c| !c.is_whitespace()).all(|fc| chars.any(|c| c == fc))
}

fn empty_state(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(text).color(p.text_secondary));
    });
}

fn repository_list(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState) {
    let p = Palette::current(ui.ctx());
    let focus = uis.foldout_just_opened;
    let mut filter = std::mem::take(&mut uis.repo_filter);
    let enter = filter_row(ui, &mut filter, focus, 84.0, |ui| {
        let resp = ui.add(egui::Button::image_and_text(Icon::Plus.image(14.0, p.text), "Add").min_size(egui::vec2(76.0, 28.0)));
        let popup_id = egui::Id::unique("repo_add_menu");
        egui::Popup::menu(&resp).id(popup_id).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
            ui.set_min_width(230.0);
            menu_style(ui);
            if menu_item(ui, Icon::Download, "Clone repository…".into(), true) {
                uis.defer(|s, u| u.open(dialogs::repo::clone_dialog(s)));
            }
            if menu_item(ui, Icon::Plus, "Create new repository…".into(), true) {
                uis.defer(|s, u| u.open(dialogs::repo::create_dialog(s, None, None)));
            }
            if menu_item(ui, Icon::Folder, "Add existing repository…".into(), true) {
                uis.defer(|_, u| u.open(Dialog::Add { path: String::new() }));
            }
        });
    });

    // Group repositories (Desktop groups by owner/host).
    let mut groups: std::collections::BTreeMap<String, Vec<&Repository>> = std::collections::BTreeMap::new();
    for r in &store.repositories {
        if matches_filter(&r.display_name(), &filter) {
            groups.entry(store.repository_group_label(r)).or_default().push(r);
        }
    }
    for list in groups.values_mut() {
        list.sort_by_key(|r| r.display_name().to_lowercase());
    }
    let mut first_match: Option<u64> = None;
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !store.cloning.is_empty() {
            widgets::section_header(ui, "Cloning");
            for c in &store.cloning {
                widgets::list_row(ui, 46.0, false, false, |ui, rect, fg| {
                    icons::show(ui, Icon::Download, 16.0, p.text_secondary);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(c.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).color(fg));
                        let v = c.progress.as_ref().map(|p| p.value).unwrap_or(0.0);
                        ui.add(egui::ProgressBar::new(v).desired_height(4.0).desired_width(rect.width() - 60.0));
                    });
                });
            }
        }
        if groups.is_empty() && store.cloning.is_empty() {
            empty_state(ui, if store.repositories.is_empty() { "No repositories yet" } else { "No repositories match your filter" });
        }
        for (group, repos) in &groups {
            widgets::section_header(ui, group);
            for r in repos {
                if first_match.is_none() {
                    first_match = Some(r.id);
                }
                let selected = store.selected_repository == Some(r.id);
                let st = store.repo_states.get(&r.id);
                let resp = widgets::list_row(ui, 32.0, selected, true, |ui, rect, fg| {
                    let (icon, color) = if r.missing { (Icon::Alert, if selected { fg } else { p.status_conflicted }) } else { (Icon::Repo, if selected { fg } else { p.text_secondary }) };
                    icons::show(ui, icon, 16.0, color);
                    ui.add_space(2.0);
                    // Right-side indicators first; `x` ends at their left edge.
                    let mut x = rect.right() - 12.0;
                    if let Some(st) = st {
                        if let Some(ab) = st.ahead_behind {
                            for (n, arrow) in [(ab.behind, Icon::ArrowDown), (ab.ahead, Icon::ArrowUp)] {
                                if n == 0 {
                                    continue;
                                }
                                icons::paint_centered(ui, arrow, egui::pos2(x - 6.0, rect.center().y), 12.0, fg);
                                let g = ui.painter().layout_no_wrap(n.to_string(), FontId::proportional(11.5), fg);
                                x -= 13.0 + g.size().x;
                                ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
                                x -= 6.0;
                            }
                        }
                        if !st.changes.working_directory.files.is_empty() {
                            ui.painter().circle_filled(egui::pos2(x - 5.0, rect.center().y), 4.0, if selected { Color32::WHITE } else { p.accent });
                            x -= 10.0;
                        }
                    }
                    let name_w = (x - 8.0 - ui.cursor().left()).max(40.0);
                    let name_font = egui::TextStyle::Body.resolve(ui.style());
                    widgets::truncated_label(ui, r.display_name(), name_font, fg, name_w);
                });
                widgets::row_label(&resp, selected, format!("Repository {}", r.display_name()));
                let rid = r.id;
                let path = r.path.clone();
                let has_alias = r.alias.is_some();
                let alias = r.alias.clone().unwrap_or_else(|| r.name());
                let group_name = r.group.clone().unwrap_or_default();
                if resp.clicked() {
                    uis.defer(move |s, u| {
                        s.select_repository(rid);
                        u.foldout = None;
                    });
                }
                resp.context_menu(|ui| {
                    if ui.button("Open in terminal").clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_in_shell(p2));
                        ui.close();
                    }
                    if ui.button(format!("Show in {}", gd_core::integrations::file_manager_name())).clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_folder(p2));
                        ui.close();
                    }
                    if ui.button("Open in external editor").clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_in_editor(p2));
                        ui.close();
                    }
                    if ui.button("Copy repo path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(if has_alias { "Change alias…" } else { "Create alias…" }).clicked() {
                        let a = alias.clone();
                        uis.defer(move |_, u| u.open(Dialog::Alias { repo_id: rid, alias: a }));
                        ui.close();
                    }
                    if has_alias && ui.button("Remove alias").clicked() {
                        uis.defer(move |s, _| s.set_repository_alias(rid, None));
                        ui.close();
                    }
                    if ui.button("Change group name…").clicked() {
                        let g = group_name.clone();
                        uis.defer(move |_, u| u.open(Dialog::Group { repo_id: rid, group: g }));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Remove…").clicked() {
                        uis.defer(move |s, u| {
                            if s.preferences.confirm_repository_removal {
                                u.open(Dialog::RemoveRepository { repo_id: rid, trash: false });
                            } else {
                                s.remove_repository(rid, false);
                            }
                        });
                        ui.close();
                    }
                });
            }
        }
    });
    if enter {
        if let Some(id) = first_match {
            uis.defer(move |s, u| {
                s.select_repository(id);
                u.foldout = None;
            });
        }
    }
    uis.repo_filter = filter;
}

fn branch_list(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState) {
    let p = Palette::current(ui.ctx());
    let Some(id) = store.selected_repository else { return };
    let Some(st) = store.repo_states.get(&id) else { return };
    let focus = uis.foldout_just_opened;
    let mut filter = std::mem::take(&mut uis.branch_filter);
    let typed = filter.clone();
    let enter = filter_row(ui, &mut filter, focus, 120.0, |ui| {
        let btn = egui::Button::image_and_text(Icon::Plus.image(14.0, p.text), "New branch").min_size(egui::vec2(112.0, 28.0));
        if ui.add(btn).clicked() {
            let name = typed.clone();
            uis.defer(move |s, u| {
                let mut d = dialogs::branch::create_branch_dialog(s, id, None);
                if let Dialog::CreateBranch { name: n, .. } = &mut d {
                    *n = name;
                }
                u.open(d);
            });
        }
    });
    let current = st.current_branch().map(|b| b.name.clone());
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone());
    let in_other_worktree: std::collections::HashMap<String, String> = st
        .worktrees
        .iter()
        .filter(|w| !workdir.as_deref().map(|d| w.is_at(d)).unwrap_or(false))
        .filter_map(|w| w.branch.clone().map(|b| (b, w.display_name())))
        .collect();
    let default = st.default_branch.clone();
    let mut sections: Vec<(&str, Vec<Branch>)> = Vec::new();
    let mut shown: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(d) = &default {
        if matches_filter(&d.name, &filter) {
            sections.push(("Default branch", vec![d.clone()]));
            shown.insert(d.name.clone());
        }
    }
    let recent: Vec<Branch> = st
        .recent_branches
        .iter()
        .filter(|n| !shown.contains(*n) && matches_filter(n, &filter))
        .filter_map(|n| st.local_branches().find(|b| &b.name == n).cloned())
        .collect();
    if !recent.is_empty() && filter.is_empty() {
        for b in &recent {
            shown.insert(b.name.clone());
        }
        sections.push(("Recent branches", recent));
    }
    let mut other: Vec<Branch> = st.local_branches().filter(|b| !shown.contains(&b.name) && matches_filter(&b.name, &filter)).cloned().collect();
    other.extend(st.remote_only_branches().into_iter().filter(|b| matches_filter(&b.name, &filter)).cloned());
    other.sort_by_key(|b| b.name.to_lowercase());
    if !other.is_empty() {
        sections.push(("Other branches", other));
    }
    let first = sections.iter().flat_map(|(_, v)| v.iter()).next().cloned();
    let footer_h = 52.0;
    let list_h = ui.available_height() - footer_h;
    egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if sections.is_empty() {
            empty_state(ui, &format!("Sorry, I can't find any branch matching \"{filter}\""));
        }
        for (title, branches) in &sections {
            widgets::section_header(ui, title);
            for b in branches {
                let is_current = current.as_deref() == Some(b.name.as_str());
                let resp = widgets::list_row(ui, 32.0, is_current, false, |ui, _, fg| {
                    icons::show(ui, if is_current { Icon::Check } else { Icon::Branch }, 16.0, if is_current { p.accent } else { p.text_secondary });
                    ui.add_space(2.0);
                    // Keep room for the trailing badge/icon so a long name is
                    // cut with "…" instead of pushing them out of the row.
                    let spacing = ui.spacing().item_spacing.x;
                    let mut reserve = 0.0;
                    if b.branch_type == BranchType::Remote {
                        reserve += ui.painter().layout_no_wrap("remote".into(), egui::FontId::proportional(11.0), p.text_secondary).size().x + 12.0 + spacing;
                    }
                    if in_other_worktree.contains_key(&b.name) {
                        reserve += 4.0 + 13.0 + spacing;
                    }
                    let name_w = (ui.available_width() - reserve).max(40.0);
                    widgets::truncated_label(ui, b.name.clone(), egui::TextStyle::Body.resolve(ui.style()), fg, name_w);
                    if b.branch_type == BranchType::Remote {
                        widgets::badge(ui, "remote", p.surface, p.text_secondary);
                    }
                    if let Some(wt) = in_other_worktree.get(&b.name) {
                        ui.add_space(4.0);
                        icons::show(ui, Icon::Folder, 13.0, p.text_secondary).on_hover_text(format!("Checked out in the worktree {wt}"));
                    }
                });
                widgets::row_label(&resp, is_current, format!("Branch {}", b.name));
                let branch = b.clone();
                if resp.clicked() && !is_current {
                    let br = branch.clone();
                    uis.defer(move |s, u| {
                        u.foldout = None;
                        switch_branch(s, u, id, br);
                    });
                }
                resp.context_menu(|ui| {
                    if branch.branch_type == BranchType::Local && ui.button("Rename…").clicked() {
                        let br = branch.clone();
                        uis.defer(move |_, u| u.open(Dialog::RenameBranch { repo_id: id, name: br.name.clone(), branch: br }));
                        ui.close();
                    }
                    if ui.button("Copy branch name").clicked() {
                        ui.ctx().copy_text(branch.name.clone());
                        ui.close();
                    }
                    if !is_current && ui.button(format!("Merge into {}", current.clone().unwrap_or_default())).clicked() {
                        let name = branch.name.clone();
                        uis.defer(move |s, u| {
                            u.foldout = None;
                            s.merge_branch(id, name, false);
                        });
                        ui.close();
                    }
                    if ui.button("Create branch from…").clicked() {
                        let name = branch.name.clone();
                        uis.defer(move |s, u| {
                            let d = dialogs::branch::create_branch_dialog(s, id, Some(dialogs::branch::BranchStart::Branch(name)));
                            u.open(d);
                        });
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Delete…").clicked() {
                        let br = branch.clone();
                        uis.defer(move |_, u| u.open(Dialog::DeleteBranch { repo_id: id, branch: br, include_remote: false }));
                        ui.close();
                    }
                });
            }
        }
    });
    widgets::hline(ui);
    egui::Frame::NONE.inner_margin(10.0).show(ui, |ui| {
        let label = match &current {
            Some(c) => format!("Choose a branch to merge into {c}"),
            None => "Choose a branch to merge".to_string(),
        };
        let btn = egui::Button::image_and_text(Icon::Merge.image(14.0, p.text), label).min_size(egui::vec2(ui.available_width(), 30.0));
        if ui.add_enabled(current.is_some(), btn).clicked() {
            uis.defer(move |s, u| u.open(dialogs::branch::choose_branch(s, id, dialogs::branch::ChoosePurpose::Merge)));
        }
    });
    if enter {
        if let Some(b) = first {
            uis.defer(move |s, u| {
                u.foldout = None;
                switch_branch(s, u, id, b);
            });
        }
    }
    uis.branch_filter = filter;
    let _ = Align2::CENTER_CENTER;
}

/// The worktrees foldout. Port of `worktrees/worktree-list.tsx` and
/// `worktree-dropdown.tsx`.
fn worktree_list(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState) {
    let p = Palette::current(ui.ctx());
    let Some(id) = store.selected_repository else { return };
    let Some(st) = store.repo_states.get(&id) else { return };
    let focus = uis.foldout_just_opened;
    let mut filter = std::mem::take(&mut uis.worktree_filter);
    let enter = filter_row(ui, &mut filter, focus, 132.0, |ui| {
        let btn = egui::Button::image_and_text(Icon::Plus.image(14.0, p.text), "New worktree").min_size(egui::vec2(124.0, 28.0));
        if ui.add(btn).clicked() {
            uis.defer(move |s, u| {
                u.foldout = None;
                u.open(dialogs::worktree::add_worktree_dialog(s, id, None));
            });
        }
    });
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone());
    let visible: Vec<Worktree> = st
        .worktrees
        .iter()
        .filter(|w| !w.is_bare && (matches_filter(&w.display_name(), &filter) || w.branch.as_deref().map(|b| matches_filter(b, &filter)).unwrap_or(false)))
        .cloned()
        .collect();
    let (main, linked): (Vec<Worktree>, Vec<Worktree>) = visible.into_iter().partition(|w| w.is_main);
    let first = main.iter().chain(linked.iter()).next().cloned();
    egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if main.is_empty() && linked.is_empty() {
            empty_state(ui, &format!("Sorry, I can't find any worktree matching \"{filter}\""));
        }
        for (title, list) in [("Main worktree", &main), ("Linked worktrees", &linked)] {
            if list.is_empty() {
                continue;
            }
            widgets::section_header(ui, title);
            for w in list.iter() {
                let is_current = workdir.as_deref().map(|d| w.is_at(d)).unwrap_or(false);
                let resp = widgets::list_row(ui, 44.0, is_current, false, |ui, rect, fg| {
                    let (icon, color) = if is_current {
                        (Icon::Check, p.accent)
                    } else if w.is_prunable {
                        (Icon::Alert, p.status_conflicted)
                    } else {
                        (Icon::Folder, p.text_secondary)
                    };
                    icons::show(ui, icon, 16.0, color);
                    ui.add_space(2.0);

                    // Branch / commit description on the right, capped so a
                    // long branch name can't take the whole row.
                    let desc_icon = if w.is_detached { Icon::Commit } else { Icon::Branch };
                    let g = widgets::truncated_galley(ui, w.description(), FontId::proportional(11.5), p.text_secondary, (rect.width() * 0.45).max(60.0));
                    let x = rect.right() - 12.0 - g.size().x;
                    let y = rect.center().y;
                    icons::paint_centered(ui, desc_icon, egui::pos2(x - 9.0, y), 12.0, p.text_secondary);
                    ui.painter().galley(egui::pos2(x, y - g.size().y / 2.0), g, p.text_secondary);
                    // Name and path get what's left: up to the description's
                    // icon (15px left of `x`) minus a gap.
                    let text_w = (x - 15.0 - 12.0 - ui.cursor().left()).max(40.0);

                    ui.vertical(|ui| {
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            let badge_font = FontId::proportional(11.0);
                            let badges: Vec<&str> = [w.is_prunable.then_some("(missing)"), w.is_locked.then_some("locked")].into_iter().flatten().collect();
                            let badges_w: f32 = badges.iter().map(|b| ui.painter().layout_no_wrap(b.to_string(), badge_font.clone(), p.text_secondary).size().x + ui.spacing().item_spacing.x).sum();
                            let name_font = egui::TextStyle::Body.resolve(ui.style());
                            widgets::truncated_label(ui, w.display_name(), name_font, fg, text_w - badges_w);
                            for b in badges {
                                let r = ui.label(egui::RichText::new(b).font(badge_font.clone()).color(p.text_secondary));
                                if b == "locked" {
                                    r.on_hover_text("This worktree is locked");
                                }
                            }
                        });
                        let max_chars = (text_w / 6.0).max(12.0) as usize;
                        let path_color = if is_current { fg } else { p.text_secondary };
                        let path_galley = widgets::truncated_galley(ui, widgets::short_path(&w.path, max_chars), FontId::proportional(11.0), path_color, text_w);
                        widgets::show_galley(ui, path_galley, path_color).on_hover_text(&w.path);
                    });
                });
                widgets::row_label(&resp, is_current, format!("Worktree {} ({})", w.display_name(), w.description()));
                let path = std::path::PathBuf::from(&w.path);
                if resp.clicked() && !is_current {
                    let path = path.clone();
                    let prunable = w.is_prunable;
                    uis.defer(move |s, u| {
                        u.foldout = None;
                        if prunable {
                            if let Some(d) = dialogs::worktree::request_delete(s, id, path, None) {
                                u.open(d);
                            }
                        } else {
                            s.switch_worktree(id, path);
                        }
                    });
                }
                let editable = !w.is_main && !w.is_locked;
                let name = w.display_name();
                resp.context_menu(|ui| {
                    if ui.add_enabled(editable && !w.is_prunable, egui::Button::new("Rename…")).clicked() {
                        let (path, name) = (path.clone(), name.clone());
                        uis.defer(move |_, u| {
                            u.foldout = None;
                            u.open(Dialog::RenameWorktree { repo_id: id, path, name });
                        });
                        ui.close();
                    }
                    if ui.button("Copy worktree name").clicked() {
                        ui.ctx().copy_text(name.clone());
                        ui.close();
                    }
                    if ui.button("Copy worktree path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                    ui.separator();
                    let exists = !w.is_prunable;
                    if ui.add_enabled(exists, egui::Button::new("Open in terminal")).clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_in_shell(p2));
                        ui.close();
                    }
                    if ui.add_enabled(exists, egui::Button::new(format!("Show in {}", gd_core::integrations::file_manager_name()))).clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_folder(p2));
                        ui.close();
                    }
                    if ui.add_enabled(exists, egui::Button::new("Open in external editor")).clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, _| s.open_in_editor(p2));
                        ui.close();
                    }
                    ui.separator();
                    if ui.add_enabled(editable, egui::Button::new(if w.is_prunable { "Remove…" } else { "Delete…" })).clicked() {
                        let p2 = path.clone();
                        uis.defer(move |s, u| {
                            u.foldout = None;
                            if let Some(d) = dialogs::worktree::request_delete(s, id, p2, None) {
                                u.open(d);
                            }
                        });
                        ui.close();
                    }
                });
            }
        }
    });
    if enter {
        // Same as clicking the first match: a missing worktree offers removal
        // instead of switching to a folder that no longer exists.
        if let Some(w) = first.filter(|w| !workdir.as_deref().map(|d| w.is_at(d)).unwrap_or(false)) {
            let path = std::path::PathBuf::from(&w.path);
            let prunable = w.is_prunable;
            uis.defer(move |s, u| {
                u.foldout = None;
                if prunable {
                    if let Some(d) = dialogs::worktree::request_delete(s, id, path, None) {
                        u.open(d);
                    }
                } else {
                    s.switch_worktree(id, path);
                }
            });
        }
    }
    uis.worktree_filter = filter;
}
