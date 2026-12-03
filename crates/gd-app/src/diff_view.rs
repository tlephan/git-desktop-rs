//! Diff rendering. Port of `app/src/ui/diff` (text diff with line selection
//! for partial commits, side-by-side mode, image diffs, binary and
//! submodule diffs).

use crate::highlight::{DiffHighlights, Highlighter};
use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use gd_models::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct DiffOptions {
    pub mode: DiffMode,
    pub tab_size: usize,
    pub font_size: f32,
    pub syntax: bool,
    pub show_check_marks: bool,
}

/// Something the user did in the diff.
pub enum DiffEvent {
    /// New line selection for the file (partial commits).
    Select(DiffSelection),
    /// Discard the given lines from the working directory.
    Discard(DiffSelection),
    OpenFile,
    OpenSubmodule(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageMode {
    #[default]
    TwoUp,
    OnionSkin,
    Swipe,
}

#[derive(Debug, Clone)]
struct Drag {
    key: String,
    start: usize,
    current: usize,
    select: bool,
}

#[derive(Clone, Copy, Debug)]
enum SplitRow {
    Hunk(usize),
    Pair(Option<usize>, Option<usize>),
}

/// Per-view UI state that survives across frames.
#[derive(Default)]
pub struct DiffViewState {
    drag: Option<Drag>,
    pub image_mode: ImageMode,
    onion: f32,
    swipe: f32,
    image_bytes: HashMap<String, Arc<[u8]>>,
    shown_large: HashSet<String>,
    split_cache: Option<(String, Arc<Vec<SplitRow>>)>,
}

impl DiffViewState {
    pub fn new() -> Self {
        Self {
            onion: 0.5,
            swipe: 0.5,
            ..Default::default()
        }
    }
}

/// Render any diff. `selection` is `Some` for working-directory diffs, which
/// enables line selection and discarding.
#[allow(clippy::too_many_arguments)]
pub fn show_diff(
    ui: &mut Ui,
    key: &str,
    path: &str,
    diff: &Diff,
    selection: Option<&DiffSelection>,
    opts: &DiffOptions,
    hl: &mut Highlighter,
    vs: &mut DiffViewState,
) -> Option<DiffEvent> {
    let p = Palette::current(ui.ctx());
    match diff {
        Diff::Text(t) => {
            if t.hunks.is_empty() {
                return blank_message(ui, &p, Icon::Info, "No content changes found", None);
            }
            text_diff(ui, key, path, t, selection, opts, hl, vs)
        }
        Diff::LargeText(t) => {
            if vs.shown_large.contains(key) {
                text_diff(ui, key, path, t, selection, opts, hl, vs)
            } else {
                let mut ev = None;
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() / 2.0 - 80.0).max(16.0));
                    icons::show(ui, Icon::Alert, 32.0, p.text_placeholder);
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("The diff is too large to be displayed by default.").font(semibold(14.0)).color(p.text));
                    ui.label(egui::RichText::new("You can try to show it anyway, but performance may be negatively impacted.").color(p.text_secondary));
                    ui.add_space(12.0);
                    if crate::widgets::primary_button(ui, "Show diff", true).clicked() {
                        vs.shown_large.insert(key.to_string());
                    }
                    ui.add_space(4.0);
                    if icons::button(ui, Icon::LinkExternal, "Open file").clicked() {
                        ev = Some(DiffEvent::OpenFile);
                    }
                });
                ev
            }
        }
        Diff::Unrenderable => blank_message(ui, &p, Icon::FileDiff, "The diff is too large to be displayed.", Some("Open file")),
        Diff::Binary => blank_message(ui, &p, Icon::FileDiff, "This binary file has changed.", Some("Open file")),
        Diff::Image { previous, current } => {
            image_diff(ui, key, previous.as_ref(), current.as_ref(), vs);
            None
        }
        Diff::Submodule(s) => submodule_diff(ui, &p, s),
    }
}

fn blank_message(ui: &mut Ui, p: &Palette, icon: Icon, text: &str, button: Option<&str>) -> Option<DiffEvent> {
    let mut ev = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 50.0).max(16.0));
        icons::show(ui, icon, 32.0, p.text_placeholder);
        ui.add_space(8.0);
        ui.label(egui::RichText::new(text).color(p.text_secondary).size(14.0));
        if let Some(b) = button {
            ui.add_space(10.0);
            if icons::button(ui, Icon::LinkExternal, b).clicked() {
                ev = Some(DiffEvent::OpenFile);
            }
        }
    });
    ev
}

fn submodule_diff(ui: &mut Ui, p: &Palette, s: &SubmoduleDiff) -> Option<DiffEvent> {
    let mut ev = None;
    egui::Frame::NONE.inner_margin(20.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::show(ui, Icon::Repo, 20.0, p.text_secondary);
            ui.label(egui::RichText::new("Submodule changes").font(semibold(17.0)).color(p.text));
        });
        ui.add_space(6.0);
        ui.label(format!("This is a submodule based on the repository {}.", s.url.as_deref().unwrap_or("(unknown URL)")));
        ui.add_space(6.0);
        let short = |sha: &Option<String>| sha.as_deref().map(|x| x[..x.len().min(7)].to_string());
        match (short(&s.old_sha), short(&s.new_sha)) {
            (Some(o), Some(n)) if o != n => {
                ui.label(format!("Submodule commit updated from {o} to {n}"));
            }
            (None, Some(n)) => {
                ui.label(format!("Submodule added, pointing at commit {n}"));
            }
            (Some(o), None) => {
                ui.label(format!("Submodule removed; it was pointing at commit {o}"));
            }
            _ => {}
        }
        if s.status.modified_changes {
            ui.label(egui::RichText::new("This submodule has modified changes.").color(p.status_modified));
        }
        if s.status.untracked_changes {
            ui.label(egui::RichText::new("This submodule has untracked changes.").color(p.status_modified));
        }
        ui.add_space(10.0);
        if icons::button(ui, Icon::Folder, "Open repository").clicked() {
            ev = Some(DiffEvent::OpenSubmodule(s.full_path.clone()));
        }
    });
    ev
}

fn image_uri(key: &str, side: &str) -> String {
    // No extension on the last segment so the loader sniffs the format.
    let mut h: u64 = 1469598103934665603;
    for b in key.bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    format!("bytes://diff-image/{h:x}/{side}")
}

fn image_diff(ui: &mut Ui, key: &str, prev: Option<&DiffImage>, cur: Option<&DiffImage>, vs: &mut DiffViewState) {
    let p = Palette::current(ui.ctx());
    let prev_uri = image_uri(key, "previous");
    let cur_uri = image_uri(key, "current");
    // Forget images from other diffs so the loader cache doesn't grow.
    let stale: Vec<String> = vs.image_bytes.keys().filter(|k| **k != prev_uri && **k != cur_uri).cloned().collect();
    for k in stale {
        ui.ctx().forget_image(&k);
        vs.image_bytes.remove(&k);
    }
    let mut source = |uri: &str, img: &DiffImage| -> egui::ImageSource<'static> {
        let bytes = vs.image_bytes.entry(uri.to_string()).or_insert_with(|| Arc::from(img.contents.as_slice())).clone();
        egui::ImageSource::Bytes {
            uri: uri.to_string().into(),
            bytes: egui::load::Bytes::Shared(bytes),
        }
    };
    let prev_src = prev.map(|i| source(&prev_uri, i));
    let cur_src = cur.map(|i| source(&cur_uri, i));

    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if prev_src.is_some() && cur_src.is_some() {
            ui.selectable_value(&mut vs.image_mode, ImageMode::TwoUp, "2-up");
            ui.selectable_value(&mut vs.image_mode, ImageMode::Swipe, "Swipe");
            ui.selectable_value(&mut vs.image_mode, ImageMode::OnionSkin, "Onion skin");
        }
    });
    let avail = ui.available_size() - egui::vec2(32.0, 60.0);
    let caption = |ui: &mut Ui, title: &str, color: Color32, img: &DiffImage| {
        ui.label(egui::RichText::new(title).color(color).strong());
        ui.label(egui::RichText::new(format_bytes(img.bytes)).color(p.text_secondary).small());
    };
    match (prev_src, cur_src) {
        (Some(a), Some(b)) if vs.image_mode != ImageMode::TwoUp => {
            let size = egui::vec2(avail.x.max(50.0), avail.y.max(50.0));
            ui.vertical_centered(|ui| {
                let slider_val = if vs.image_mode == ImageMode::OnionSkin { &mut vs.onion } else { &mut vs.swipe };
                ui.add(egui::Slider::new(slider_val, 0.0..=1.0).show_value(false));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let img_a = egui::Image::new(a).max_size(size).maintain_aspect_ratio(true);
                let img_b = egui::Image::new(b).max_size(size).maintain_aspect_ratio(true);
                let fit = |img: &egui::Image<'_>, ui: &Ui| {
                    let s = img.load_and_calc_size(ui, size).unwrap_or(size);
                    Rect::from_center_size(rect.center(), s)
                };
                let ra = fit(&img_a, ui);
                let rb = fit(&img_b, ui);
                draw_checkerboard(ui, ra.union(rb));
                if vs.image_mode == ImageMode::OnionSkin {
                    img_a.paint_at(ui, ra);
                    img_b.tint(Color32::from_white_alpha((vs.onion * 255.0) as u8)).paint_at(ui, rb);
                } else {
                    img_a.paint_at(ui, ra);
                    let split = rb.left() + rb.width() * vs.swipe;
                    let clip = Rect::from_min_max(rb.min, egui::pos2(split, rb.bottom()));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).layout(*ui.layout()));
                    child.set_clip_rect(clip.intersect(ui.clip_rect()));
                    img_b.paint_at(&child, rb);
                    ui.painter().vline(split, rb.y_range(), Stroke::new(1.0f32, p.accent));
                }
            });
        }
        (a, b) => {
            let both = a.is_some() && b.is_some();
            let w = if both { avail.x / 2.0 - 8.0 } else { avail.x };
            let size = egui::vec2(w.max(50.0), avail.y.max(50.0));
            ui.horizontal_top(|ui| {
                if let (Some(src), Some(img)) = (a, prev) {
                    ui.vertical(|ui| {
                        ui.set_width(size.x);
                        caption(ui, "Deleted", p.status_deleted, img);
                        let image = egui::Image::new(src).max_size(size).maintain_aspect_ratio(true);
                        let r = image.load_and_calc_size(ui, size).unwrap_or(size);
                        let (rect, _) = ui.allocate_exact_size(r, Sense::hover());
                        draw_checkerboard(ui, rect);
                        image.paint_at(ui, rect);
                    });
                }
                if let (Some(src), Some(img)) = (b, cur) {
                    ui.vertical(|ui| {
                        ui.set_width(size.x);
                        caption(ui, "Added", p.status_new, img);
                        let image = egui::Image::new(src).max_size(size).maintain_aspect_ratio(true);
                        let r = image.load_and_calc_size(ui, size).unwrap_or(size);
                        let (rect, _) = ui.allocate_exact_size(r, Sense::hover());
                        draw_checkerboard(ui, rect);
                        image.paint_at(ui, rect);
                    });
                }
            });
        }
    }
}

fn draw_checkerboard(ui: &Ui, rect: Rect) {
    let painter = ui.painter_at(rect);
    let (a, b) = (Color32::from_gray(255), Color32::from_gray(230));
    painter.rect_filled(rect, 0.0, a);
    let s = 8.0;
    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left() + if row % 2 == 0 { 0.0 } else { s };
        while x < rect.right() {
            painter.rect_filled(Rect::from_min_size(egui::pos2(x, y), egui::vec2(s, s)), 0.0, b);
            x += 2.0 * s;
        }
        y += s;
        row += 1;
    }
}

pub fn format_bytes(n: usize) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1} KiB", n / 1024.0)
    } else {
        format!("{:.1} MiB", n / 1024.0 / 1024.0)
    }
}

// ---------------------------------------------------------------------------
// Text diffs
// ---------------------------------------------------------------------------

/// Find the line at a flat (unified-diff) index.
fn flat_line(diff: &TextDiff, index: usize) -> Option<(&DiffHunk, &DiffLine)> {
    let i = diff.hunks.partition_point(|h| h.unified_diff_start <= index);
    let hunk = diff.hunks.get(i.checked_sub(1)?)?;
    Some((hunk, hunk.lines.get(index - hunk.unified_diff_start)?))
}

fn expand_tabs(s: &str, tab: usize) -> String {
    if s.contains('\t') {
        s.replace('\t', &" ".repeat(tab.max(1)))
    } else {
        s.to_string()
    }
}

fn line_job(line: &DiffLine, idx: usize, hl: Option<&DiffHighlights>, font: &FontId, default: Color32, opts: &DiffOptions) -> LayoutJob {
    let mut job = LayoutJob::default();
    let segs = hl.and_then(|h| h.get(idx)).and_then(|s| s.as_ref());
    match segs {
        Some(segs) => {
            for (color, text) in segs {
                job.append(&expand_tabs(text, opts.tab_size), 0.0, TextFormat::simple(font.clone(), *color));
            }
        }
        None => job.append(&expand_tabs(line.content(), opts.tab_size), 0.0, TextFormat::simple(font.clone(), default)),
    }
    job.wrap.max_width = f32::INFINITY;
    job
}

struct Geometry {
    row_h: f32,
    num_w: f32,
    handle_w: f32,
    /// Column for the selected-line check mark, left of the line numbers
    /// (unified mode only; 0 when check marks are off).
    check_w: f32,
    sign_w: f32,
}

fn row_bg(p: &Palette, t: DiffLineType) -> Option<Color32> {
    match t {
        DiffLineType::Add => Some(p.diff_add_bg),
        DiffLineType::Delete => Some(p.diff_del_bg),
        DiffLineType::Hunk => Some(p.diff_hunk_bg),
        DiffLineType::Context => None,
    }
}

fn gutter_bg(p: &Palette, t: DiffLineType, selected: Option<bool>) -> Color32 {
    match (t, selected) {
        (DiffLineType::Add, Some(true)) => p.diff_add_gutter_selected,
        (DiffLineType::Delete, Some(true)) => p.diff_del_gutter_selected,
        (DiffLineType::Add, None) => p.diff_add_gutter,
        (DiffLineType::Delete, None) => p.diff_del_gutter,
        (DiffLineType::Hunk, _) => p.diff_hunk_bg,
        _ => p.diff_gutter,
    }
}

#[allow(clippy::too_many_arguments)]
fn text_diff(
    ui: &mut Ui,
    key: &str,
    path: &str,
    diff: &TextDiff,
    selection: Option<&DiffSelection>,
    opts: &DiffOptions,
    hl: &mut Highlighter,
    vs: &mut DiffViewState,
) -> Option<DiffEvent> {
    let p = Palette::current(ui.ctx());
    let font = FontId::monospace(opts.font_size);
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let digits = diff.max_line_number.max(1).to_string().len().max(2);
    let check_sz = (opts.font_size - 1.0).max(9.0);
    let g = Geometry {
        row_h: (ui.fonts_mut(|f| f.row_height(&font)) + 4.0).round(),
        num_w: char_w * digits as f32 + 12.0,
        handle_w: if selection.is_some() { 12.0 } else { 0.0 },
        check_w: if selection.is_some() && opts.show_check_marks { check_sz + 6.0 } else { 0.0 },
        sign_w: char_w + 10.0,
    };
    let highlights = if opts.syntax { hl.highlight(key, path, diff, p.dark) } else { None };

    // Finish a drag selection.
    let mut event = None;
    // A drag that belongs to another (or a reloaded) diff is dropped, whether
    // or not this diff is selectable; otherwise it would block clicks and
    // keep requesting repaints.
    if vs.drag.as_ref().is_some_and(|d| d.key != key) || selection.is_none() {
        vs.drag = None;
    }
    if let (Some(drag), Some(sel)) = (&vs.drag, selection) {
        if ui.input(|i| i.pointer.any_released()) {
            let (a, b) = (drag.start.min(drag.current), drag.start.max(drag.current));
            event = Some(DiffEvent::Select(sel.with_range_selection(a, b - a + 1, drag.select)));
            vs.drag = None;
        }
    }
    let drag = vs.drag.clone().filter(|d| d.key == key);
    let is_selected = |idx: usize| -> bool {
        if let Some(d) = &drag {
            let (a, b) = (d.start.min(d.current), d.start.max(d.current));
            if idx >= a && idx <= b {
                if let Some(sel) = selection {
                    if sel.is_selectable(idx) {
                        return d.select;
                    }
                }
            }
        }
        selection.map(|s| s.is_selected(idx)).unwrap_or(false)
    };

    let mut actions: Vec<RowAction> = Vec::new();
    // Keys are "<what>#<load generation>". Without the generation the key
    // still names the file (and commit), so each file gets its own scroll
    // position and a reload of the same file (status refresh) keeps it.
    let stable_key = key.rsplit_once('#').map(|(base, _)| base).unwrap_or(key);
    let scroll_id = egui::Id::unique(("diff-scroll", stable_key));

    match opts.mode {
        DiffMode::Unified => {
            let total = diff.line_count();
            crate::widgets::show_rows(ui, egui::ScrollArea::both().id_salt(scroll_id).auto_shrink([false; 2]), g.row_h, total, |ui, range| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                let full_w = ui.available_width();
                for idx in range {
                    let Some((hunk, line)) = flat_line(diff, idx) else { continue };
                    let job = line_job(line, idx, highlights.as_ref(), &font, p.text, opts);
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let gutter = g.handle_w + g.check_w + g.num_w * 2.0 + g.sign_w;
                    let w = full_w.max(gutter + galley.size().x + 16.0);
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, g.row_h), Sense::click_and_drag());
                    let selectable = selection.is_some() && line.is_includeable_line();
                    let sel_state = if selectable { Some(is_selected(idx)) } else { None };
                    if let Some(bg) = row_bg(&p, line.line_type) {
                        ui.painter().rect_filled(rect, 0.0, bg);
                    }
                    // Hunk handle.
                    let handle = Rect::from_min_size(rect.min, egui::vec2(g.handle_w, g.row_h));
                    // Check-mark column + line numbers (one gutter area).
                    let nums = Rect::from_min_size(rect.min + egui::vec2(g.handle_w, 0.0), egui::vec2(g.check_w + g.num_w * 2.0, g.row_h));
                    ui.painter().rect_filled(nums, 0.0, gutter_bg(&p, line.line_type, sel_state));
                    if line.line_type != DiffLineType::Hunk {
                        let num_color = if sel_state == Some(true) { Color32::WHITE } else { p.text_secondary };
                        if let Some(n) = line.old_line_number {
                            ui.painter().text(nums.min + egui::vec2(g.check_w + g.num_w - 6.0, g.row_h / 2.0), Align2::RIGHT_CENTER, n.to_string(), font.clone(), num_color);
                        }
                        if let Some(n) = line.new_line_number {
                            ui.painter().text(nums.min + egui::vec2(g.check_w + g.num_w * 2.0 - 6.0, g.row_h / 2.0), Align2::RIGHT_CENTER, n.to_string(), font.clone(), num_color);
                        }
                        if g.check_w > 0.0 && sel_state == Some(true) {
                            icons::paint_centered(ui, Icon::Check, nums.left_center() + egui::vec2(g.check_w / 2.0, 0.0), check_sz, Color32::WHITE);
                        }
                    }
                    if selection.is_some() {
                        let hunk_sel = selection.map(|s| s.is_range_selected(hunk.unified_diff_start, hunk.lines.len()));
                        let color = match hunk_sel {
                            Some(DiffSelectionType::All) => p.accent,
                            Some(DiffSelectionType::Partial) => p.accent.gamma_multiply(0.5),
                            _ => p.border,
                        };
                        if hunk.lines.iter().any(|l| l.is_includeable_line()) {
                            ui.painter().rect_filled(handle.shrink2(egui::vec2(3.0, 0.0)), 0.0, color);
                        }
                    }
                    let sign = match line.line_type {
                        DiffLineType::Add => "+",
                        DiffLineType::Delete => "-",
                        _ => "",
                    };
                    let text_x = rect.left() + g.handle_w + g.check_w + g.num_w * 2.0;
                    ui.painter().text(egui::pos2(text_x + 4.0, rect.center().y), Align2::LEFT_CENTER, sign, font.clone(), p.text_secondary);
                    let text_color = if line.line_type == DiffLineType::Hunk { p.diff_hunk_text } else { p.text };
                    let text_w = galley.size().x;
                    ui.painter().galley(egui::pos2(text_x + g.sign_w, rect.center().y - galley.size().y / 2.0), galley, text_color);
                    if line.no_trailing_newline {
                        no_newline_marker(ui, egui::pos2(text_x + g.sign_w + text_w + 10.0, rect.center().y), opts.font_size);
                    }

                    // Interaction.
                    if let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                        let in_handle = handle.contains(pos) || (line.line_type == DiffLineType::Hunk && selection.is_some() && pos.x < text_x);
                        let in_gutter = nums.contains(pos);
                        if (in_handle || in_gutter) && selection.is_some() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.drag_started() || (resp.clicked() && vs.drag.is_none()) {
                            if in_handle {
                                actions.push(RowAction::ToggleHunk(hunk.unified_diff_start, hunk.lines.len()));
                            } else if in_gutter && selectable {
                                actions.push(line_action(resp.drag_started(), idx, !is_selected(idx)));
                            }
                        }
                    }
                    if resp.dragged() && vs.drag.is_some() {
                        actions.push(RowAction::DragOver(idx));
                    }
                    if ui.input(|i| i.pointer.primary_down()) && vs.drag.is_some() {
                        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                            if pos.y >= rect.top() && pos.y < rect.bottom() {
                                actions.push(RowAction::DragOver(idx));
                            }
                        }
                    }
                    let line_text = line.content().to_string();
                    resp.context_menu(|ui| {
                        if ui.button("Copy line").clicked() {
                            ui.ctx().copy_text(line_text.clone());
                            ui.close();
                        }
                        if selection.is_some() {
                            if line.is_includeable_line() && ui.button(if line.line_type == DiffLineType::Add { "Discard added line" } else { "Discard removed line" }).clicked() {
                                actions.push(RowAction::DiscardRange(idx, 1));
                                ui.close();
                            }
                            if hunk.lines.iter().any(|l| l.is_includeable_line()) && ui.button("Discard hunk").clicked() {
                                actions.push(RowAction::DiscardRange(hunk.unified_diff_start, hunk.lines.len()));
                                ui.close();
                            }
                        }
                    });
                }
            });
        }
        DiffMode::SideBySide => {
            let rows = split_rows(vs, key, diff);
            crate::widgets::show_rows(ui, egui::ScrollArea::vertical().id_salt(scroll_id).auto_shrink([false; 2]), g.row_h, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                let full_w = ui.available_width();
                for r in range {
                    let row = rows[r];
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(full_w, g.row_h), Sense::click_and_drag());
                    match row {
                        SplitRow::Hunk(idx) => {
                            let Some((hunk, line)) = flat_line(diff, idx) else { continue };
                            ui.painter().rect_filled(rect, 0.0, p.diff_hunk_bg);
                            ui.painter().text(rect.left_center() + egui::vec2(g.handle_w + 8.0, 0.0), Align2::LEFT_CENTER, line.content(), font.clone(), p.diff_hunk_text);
                            if selection.is_some() && hunk.lines.iter().any(|l| l.is_includeable_line()) {
                                let hunk_sel = selection.map(|s| s.is_range_selected(hunk.unified_diff_start, hunk.lines.len()));
                                let color = match hunk_sel {
                                    Some(DiffSelectionType::All) => p.accent,
                                    Some(DiffSelectionType::Partial) => p.accent.gamma_multiply(0.5),
                                    _ => p.border,
                                };
                                ui.painter().rect_filled(Rect::from_min_size(rect.min + egui::vec2(3.0, 0.0), egui::vec2(6.0, g.row_h)), 0.0, color);
                                if resp.clicked() {
                                    actions.push(RowAction::ToggleHunk(hunk.unified_diff_start, hunk.lines.len()));
                                }
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                            }
                        }
                        SplitRow::Pair(left, right) => {
                            let half = (rect.width() / 2.0).floor();
                            let sides = [(left, Rect::from_min_size(rect.min, egui::vec2(half, g.row_h)), true), (right, Rect::from_min_size(rect.min + egui::vec2(half, 0.0), egui::vec2(rect.width() - half, g.row_h)), false)];
                            for (idx, cell, is_left) in sides {
                                let Some(idx) = idx else {
                                    ui.painter().rect_filled(cell, 0.0, if p.dark { Color32::from_black_alpha(40) } else { Color32::from_gray(246) });
                                    continue;
                                };
                                let Some((_, line)) = flat_line(diff, idx) else { continue };
                                let selectable = selection.is_some() && line.is_includeable_line();
                                let sel_state = if selectable { Some(is_selected(idx)) } else { None };
                                if let Some(bg) = row_bg(&p, line.line_type) {
                                    ui.painter().rect_filled(cell, 0.0, bg);
                                }
                                let num_rect = Rect::from_min_size(cell.min, egui::vec2(g.num_w, g.row_h));
                                ui.painter().rect_filled(num_rect, 0.0, gutter_bg(&p, line.line_type, sel_state));
                                let n = if is_left { line.old_line_number } else { line.new_line_number };
                                if let Some(n) = n {
                                    ui.painter().text(num_rect.right_center() - egui::vec2(6.0, 0.0), Align2::RIGHT_CENTER, n.to_string(), font.clone(), if sel_state == Some(true) { Color32::WHITE } else { p.text_secondary });
                                }
                                let job = line_job(line, idx, highlights.as_ref(), &font, p.text, opts);
                                let galley = ui.fonts_mut(|f| f.layout_job(job));
                                let painter = ui.painter_at(cell);
                                let text_w = galley.size().x;
                                painter.galley(egui::pos2(num_rect.right() + 8.0, cell.center().y - galley.size().y / 2.0), galley, p.text);
                                if line.no_trailing_newline {
                                    no_newline_marker(ui, egui::pos2(num_rect.right() + 8.0 + text_w + 10.0, cell.center().y), opts.font_size);
                                }
                                if let Some(pos) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                                    if num_rect.contains(pos) && selectable {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        if resp.drag_started() || (resp.clicked() && vs.drag.is_none()) {
                                            actions.push(line_action(resp.drag_started(), idx, !is_selected(idx)));
                                        }
                                    }
                                }
                                if vs.drag.is_some() && ui.input(|i| i.pointer.primary_down()) {
                                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                                        if cell.y_range().contains(pos.y) && selectable {
                                            let on_side = if is_left { pos.x < rect.left() + half } else { pos.x >= rect.left() + half };
                                            if on_side {
                                                actions.push(RowAction::DragOver(idx));
                                            }
                                        }
                                    }
                                }
                            }
                            if selection.is_some() {
                                let pair_idx = left.or(right);
                                resp.context_menu(|ui| {
                                    if let Some(idx) = pair_idx {
                                        if let Some((hunk, _)) = flat_line(diff, idx) {
                                            if ui.button("Discard hunk").clicked() {
                                                actions.push(RowAction::DiscardRange(hunk.unified_diff_start, hunk.lines.len()));
                                                ui.close();
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                }
            });
        }
    }

    // Apply row actions.
    if let Some(sel) = selection {
        for a in actions {
            match a {
                RowAction::ToggleHunk(start, len) => {
                    let all = sel.is_range_selected(start, len) == DiffSelectionType::All;
                    event = Some(DiffEvent::Select(sel.with_range_selection(start, len, !all)));
                }
                RowAction::ToggleLine(idx, select) => {
                    event = Some(DiffEvent::Select(sel.with_line_selection(idx, select)));
                }
                RowAction::StartDrag(idx, select) => {
                    vs.drag = Some(Drag {
                        key: key.to_string(),
                        start: idx,
                        current: idx,
                        select,
                    });
                }
                RowAction::DragOver(idx) => {
                    if let Some(d) = vs.drag.as_mut() {
                        d.current = idx;
                    }
                }
                RowAction::DiscardRange(start, len) => {
                    let base = DiffSelection::from_initial_selection(DiffSelectionType::None).with_selectable_lines(diff.selectable_lines());
                    event = Some(DiffEvent::Discard(base.with_range_selection(start, len, true)));
                }
            }
        }
        if vs.drag.is_some() {
            ui.ctx().request_repaint();
        }
    }
    event
}

/// A press on a line's gutter: a drag starts a range selection that is
/// applied on release; a plain click (reported by egui on the release frame,
/// without `drag_started`) toggles the line right away. Deferring the click
/// to a "drag" would apply it only at the *next* release, so e.g. a commit
/// clicked meanwhile would still include the line.
fn line_action(drag_started: bool, idx: usize, select: bool) -> RowAction {
    if drag_started {
        RowAction::StartDrag(idx, select)
    } else {
        RowAction::ToggleLine(idx, select)
    }
}

enum RowAction {
    ToggleHunk(usize, usize),
    ToggleLine(usize, bool),
    StartDrag(usize, bool),
    DragOver(usize),
    DiscardRange(usize, usize),
}

fn split_rows(vs: &mut DiffViewState, key: &str, diff: &TextDiff) -> Arc<Vec<SplitRow>> {
    if let Some((k, rows)) = &vs.split_cache {
        if k == key {
            return rows.clone();
        }
    }
    let mut rows = Vec::new();
    for hunk in &diff.hunks {
        let mut dels: Vec<usize> = Vec::new();
        let mut adds: Vec<usize> = Vec::new();
        let flush = |rows: &mut Vec<SplitRow>, dels: &mut Vec<usize>, adds: &mut Vec<usize>| {
            let n = dels.len().max(adds.len());
            for i in 0..n {
                rows.push(SplitRow::Pair(dels.get(i).copied(), adds.get(i).copied()));
            }
            dels.clear();
            adds.clear();
        };
        for (i, line) in hunk.lines.iter().enumerate() {
            let idx = hunk.unified_diff_start + i;
            match line.line_type {
                DiffLineType::Hunk => {
                    flush(&mut rows, &mut dels, &mut adds);
                    rows.push(SplitRow::Hunk(idx));
                }
                DiffLineType::Context => {
                    flush(&mut rows, &mut dels, &mut adds);
                    rows.push(SplitRow::Pair(Some(idx), Some(idx)));
                }
                DiffLineType::Delete => {
                    if !adds.is_empty() {
                        flush(&mut rows, &mut dels, &mut adds);
                    }
                    dels.push(idx);
                }
                DiffLineType::Add => adds.push(idx),
            }
        }
        flush(&mut rows, &mut dels, &mut adds);
    }
    let rows = Arc::new(rows);
    vs.split_cache = Some((key.to_string(), rows.clone()));
    rows
}

/// Header shown above a diff: file path, status and view options.
pub fn diff_header(ui: &mut Ui, path: &str, status: Option<&AppFileStatus>, prefs: &mut Preferences, history: bool, extra: impl FnOnce(&mut Ui)) -> bool {
    let p = Palette::current(ui.ctx());
    let mut changed = false;
    egui::Frame::NONE.fill(p.surface).inner_margin(egui::Margin::symmetric(12, 7)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if let Some(s) = status {
                crate::widgets::status_badge(ui, s);
                ui.add_space(2.0);
                if let Some(old) = &s.old_path {
                    ui.label(egui::RichText::new(old).color(p.text_secondary));
                    icons::show(ui, Icon::ChevronRight, 14.0, p.text_secondary);
                }
            }
            ui.label(egui::RichText::new(path).font(semibold(13.0)).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Frameless like the other header icon buttons.
                let w = &mut ui.visuals_mut().widgets;
                w.inactive.weak_bg_fill = Color32::TRANSPARENT;
                w.inactive.bg_stroke = Stroke::NONE;
                w.hovered.weak_bg_fill = p.hover;
                w.hovered.bg_stroke = Stroke::NONE;
                w.open.bg_stroke = Stroke::NONE;
                ui.spacing_mut().button_padding = egui::vec2(4.0, 4.0);
                let settings = ui.menu_image_button(Icon::Settings.image(16.0, p.text_secondary), |ui| {
                    ui.label(egui::RichText::new("Diff display").font(semibold(12.0)).color(p.text_secondary));
                    if ui.radio_value(&mut prefs.diff_mode, DiffMode::Unified, "Unified").changed() {
                        changed = true;
                    }
                    if ui.radio_value(&mut prefs.diff_mode, DiffMode::SideBySide, "Split").changed() {
                        changed = true;
                    }
                    ui.separator();
                    let ws = if history { &mut prefs.hide_whitespace_in_history_diff } else { &mut prefs.hide_whitespace_in_changes_diff };
                    if ui.checkbox(ws, "Hide whitespace changes").changed() {
                        changed = true;
                    }
                    if ui.checkbox(&mut prefs.syntax_highlighting, "Syntax highlighting").changed() {
                        changed = true;
                    }
                    if ui.checkbox(&mut prefs.show_diff_check_marks, "Show check marks").changed() {
                        changed = true;
                    }
                });
                settings.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Diff settings"));
                settings.response.on_hover_text("Diff settings");
                extra(ui);
            });
        });
    });
    crate::widgets::hline(ui);
    changed
}

/// Paint a stroke-only outline (used by side panels).
#[allow(dead_code)]
pub fn outline(ui: &Ui, rect: Rect) {
    let p = Palette::current(ui.ctx());
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0f32, p.border), egui::StrokeKind::Inside);
}

/// The "no newline at end of file" marker drawn after a line's text.
fn no_newline_marker(ui: &Ui, center_left: egui::Pos2, font_size: f32) {
    let size = (font_size + 1.0).max(10.0);
    let center = center_left + egui::vec2(size / 2.0, 0.0);
    icons::paint_centered(ui, Icon::CircleSlash, center, size, Color32::from_rgb(0xcf, 0x22, 0x2e));
}
