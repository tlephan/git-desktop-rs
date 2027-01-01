//! Repository tabs: a strip under the toolbar with one tab per open
//! repository. Desktop shows a single repository at a time; tabs let several
//! stay open, each with its own state and worker queues, so a push in one
//! keeps running while another is shown. Pinned tabs sit at the left of the
//! strip, show a pin where the close button would be, and stay open until
//! they are unpinned.

use crate::app::{Foldout, UiState};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::widgets;
use egui::{Rect, Sense, Stroke, Ui};
use gd_core::AppStore;

const TAB_HEIGHT: f32 = 36.0;
const TAB_MIN_WIDTH: f32 = 110.0;
const TAB_MAX_WIDTH: f32 = 220.0;
/// Left padding, the 16 px icon and the gap before the name.
const LEAD_WIDTH: f32 = 12.0 + 16.0 + 8.0;
/// The changed-files dot after the name.
const DOT_WIDTH: f32 = 12.0;
/// Room for the close (or unpin) button at the right edge (see `close_rect`).
const CLOSE_WIDTH: f32 = 32.0;

pub fn show(ui: &mut Ui, store: &mut AppStore, uis: &mut UiState) {
    if store.open_tabs.is_empty() {
        return;
    }
    let p = Palette::current(ui.ctx());
    egui::Panel::top("repo_tabs")
        .exact_size(TAB_HEIGHT)
        .frame(egui::Frame::NONE.fill(p.surface))
        .show_separator_line(false)
        .show(ui, |ui| {
            let strip = ui.max_rect();
            ui.painter().hline(strip.x_range(), strip.bottom() - 0.5, Stroke::new(1.0f32, p.border));
            egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                ui.horizontal(|ui| tab_row(ui, store, uis, &p));
            });
        });
}

fn tab_row(ui: &mut Ui, store: &AppStore, uis: &mut UiState, p: &Palette) {
    let font = egui::FontId::proportional(14.0);
    let active_font = theme::semibold(14.0);
    let mut rects: Vec<Rect> = Vec::with_capacity(store.open_tabs.len());
    let mut dragging: Option<usize> = None;
    let mut dropped: Option<usize> = None;
    for (i, &id) in store.open_tabs.iter().enumerate() {
        let Some(repo) = store.repository(id) else { continue };
        let st = store.state(id);
        let active = store.selected_repository == Some(id);
        let pinned = store.is_tab_pinned(id);
        let busy = st.is_some_and(|s| s.is_busy());
        let changes = st.map(|s| s.changes.working_directory.files.len()).unwrap_or(0);
        let name = repo.display_name();
        let fg = if active { p.text } else { p.text_secondary };

        // Padding and icon, name, change dot, close button.
        let dot_w = if changes > 0 { DOT_WIDTH } else { 0.0 };
        let galley = widgets::truncated_galley(ui, name.clone(), if active { active_font.clone() } else { font.clone() }, fg, TAB_MAX_WIDTH - LEAD_WIDTH - dot_w - CLOSE_WIDTH);
        let width = (LEAD_WIDTH + galley.size().x + dot_w + CLOSE_WIDTH).clamp(TAB_MIN_WIDTH, TAB_MAX_WIDTH);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), Sense::click_and_drag());
        rects.push(rect);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, if pinned { format!("Pinned repository tab {name}") } else { format!("Repository tab {name}") }));

        // The close button; on a pinned tab, the pin, which unpins it.
        let close_rect = Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), egui::vec2(20.0, 20.0));
        let close = ui.interact(close_rect, resp.id.with("close"), Sense::click());
        close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if pinned { format!("Unpin tab {name}") } else { format!("Close tab {name}") }));

        let painter = ui.painter();
        if active {
            painter.rect_filled(rect, 0.0, p.background);
            painter.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0f32, p.accent));
        } else if resp.hovered() || close.hovered() {
            painter.rect_filled(rect, 0.0, p.hover);
        }
        // Separators between inactive tabs; the active one stands on its own.
        painter.vline(rect.right() - 0.5, rect.y_range().shrink(if active { 0.0 } else { 7.0 }), Stroke::new(1.0f32, p.border_muted));
        if active {
            painter.vline(rect.left() + 0.5, rect.y_range(), Stroke::new(1.0f32, p.border_muted));
        }

        let icon_center = egui::pos2(rect.left() + 12.0 + 8.0, rect.center().y);
        let icon_color = if active { p.accent } else { fg };
        if busy {
            // An operation is running in this repository.
            let t = ui.input(|i| i.time);
            icons::paint_rotated(ui, Icon::Sync, icon_center, 14.0, icon_color, (t.fract() * std::f64::consts::TAU) as f32);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            icons::paint_centered(ui, Icon::Repo, icon_center, 14.0, icon_color);
        }
        let text_x = rect.left() + LEAD_WIDTH;
        let galley_w = galley.size().x;
        ui.painter().galley(egui::pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, fg);
        if changes > 0 {
            ui.painter().circle_filled(egui::pos2(text_x + galley_w + 7.0, rect.center().y), 3.0, p.accent);
        }
        if pinned || active || resp.hovered() || close.hovered() {
            if close.hovered() {
                ui.painter().rect_filled(close_rect, 4.0, p.hover);
            }
            let icon_color = if close.hovered() { p.text } else if pinned && active { p.accent } else { p.text_secondary };
            icons::paint_centered(ui, if pinned { Icon::Pin } else { Icon::X }, close_rect.center(), 12.0, icon_color);
        }

        let tip = repo.main_worktree_path.clone().unwrap_or_else(|| repo.path.clone()).display().to_string();
        let tip = if changes > 0 { format!("{tip}\n{changes} changed file{}", if changes == 1 { "" } else { "s" }) } else { tip };
        let path = repo.path.clone();
        let has_others = store.open_tabs.iter().any(|t| *t != id && !store.is_tab_pinned(*t));
        let close = close.on_hover_text(if pinned { "Unpin tab".to_string() } else { format!("Close tab ({})", widgets::shortcut_label("Ctrl+W")) });

        if pinned && close.clicked() {
            uis.defer(move |s, _| s.unpin_tab(id));
        } else if !pinned && (close.clicked() || resp.middle_clicked()) {
            uis.defer(move |s, _| s.close_tab(id));
        } else if resp.clicked() && !active {
            uis.defer(move |s, u| {
                s.select_repository(id);
                u.foldout = None;
            });
        }
        if resp.dragged() {
            dragging = Some(i);
        }
        if resp.drag_stopped() {
            dropped = Some(i);
        }
        resp.on_hover_text(tip).context_menu(|ui| {
            if ui.button(if pinned { "Unpin tab" } else { "Pin tab" }).clicked() {
                uis.defer(move |s, _| if pinned { s.unpin_tab(id) } else { s.pin_tab(id) });
                ui.close();
            }
            ui.separator();
            if ui.add_enabled(!pinned, egui::Button::new("Close tab")).clicked() {
                uis.defer(move |s, _| s.close_tab(id));
                ui.close();
            }
            if ui.add_enabled(has_others, egui::Button::new("Close other tabs")).clicked() {
                uis.defer(move |s, _| s.close_other_tabs(id));
                ui.close();
            }
            ui.separator();
            if ui.button(format!("Show in {}", gd_core::integrations::file_manager_name())).clicked() {
                let p2 = path.clone();
                uis.defer(move |s, _| s.open_folder(p2));
                ui.close();
            }
            if ui.button("Copy repo path").clicked() {
                ui.ctx().copy_text(path.display().to_string());
                ui.close();
            }
        });
    }

    // Drag a tab sideways to reorder: the drop slot is the tab under the
    // pointer. Pinned tabs stay among the pinned ones, the others after them.
    let pointer_x = ui.input(|i| i.pointer.interact_pos()).map(|pos| pos.x);
    let target = |from: usize, x: f32| {
        let slot = rects.iter().position(|r| x < r.center().x).unwrap_or(rects.len());
        store.tab_move_target(from, if slot > from { slot - 1 } else { slot })
    };
    if let (Some(from), Some(x)) = (dragging, pointer_x) {
        let to = target(from, x);
        if to != from && to < rects.len() {
            let line_x = if to > from { rects[to].right() } else { rects[to].left() };
            ui.painter().vline(line_x, rects[from].y_range().shrink(4.0), Stroke::new(2.0f32, p.accent));
        }
    }
    if let (Some(from), Some(x)) = (dropped, pointer_x) {
        let to = target(from, x);
        if to != from {
            uis.defer(move |s, _| s.move_tab(from, to));
        }
    }

    // New tab: pick another repository from the list.
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, TAB_HEIGHT), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open a repository in a new tab"));
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink(4.0), 4.0, p.hover);
    }
    icons::paint_centered(ui, Icon::Plus, rect.center(), 14.0, if resp.hovered() { p.text } else { p.text_secondary });
    if resp.on_hover_text(format!("Open a repository in a new tab ({})", widgets::shortcut_label("Ctrl+T"))).clicked() {
        uis.defer(|_, u| {
            if u.foldout != Some(Foldout::Repositories) {
                u.toggle_foldout(Foldout::Repositories);
            }
        });
    }
}
