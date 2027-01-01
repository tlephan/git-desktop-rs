//! Small reusable widgets. Port of bits of `app/src/ui/lib` (checkbox,
//! file status icons, relative time, path labels, banners).

use crate::icons::{self, Icon};
use crate::theme::{semibold, Palette};
use egui::{Align2, Color32, FontId, Rect, Response, Sense, Stroke, Ui, Vec2};
use gd_models::{AppFileStatus, AppFileStatusKind};

/// A tri-state checkbox (`None` = indeterminate). Returns the response; the
/// caller decides what a click means.
pub fn tri_checkbox(ui: &mut Ui, state: Option<bool>, enabled: bool) -> Response {
    let size = Vec2::splat(16.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, state == Some(true), "Include in commit"));
    let p = Palette::current(ui.ctx());
    let rect = rect.shrink(1.0);
    let checked = state != Some(false);
    let painter = ui.painter();
    if checked {
        let fill = if !enabled {
            p.text_placeholder
        } else if resp.hovered() {
            p.accent_hover
        } else {
            p.accent
        };
        painter.rect_filled(rect, 4.0, fill);
        match state {
            Some(true) => icons::paint(ui, Icon::Check, rect.shrink(1.0), Color32::WHITE),
            _ => {
                painter.line_segment([rect.left_center() + egui::vec2(3.5, 0.0), rect.right_center() - egui::vec2(3.5, 0.0)], Stroke::new(1.75f32, Color32::WHITE));
            }
        }
    } else {
        let border = if resp.hovered() && enabled { p.accent } else { p.text_placeholder };
        painter.rect(rect, 4.0, p.background, Stroke::new(1.25f32, border), egui::StrokeKind::Inside);
    }
    resp
}

/// The colored file-status icon shown on the right of file rows.
pub fn status_badge(ui: &mut Ui, status: &AppFileStatus) -> Response {
    let p = Palette::current(ui.ctx());
    let (color, icon) = status_style(&p, status.kind);
    icons::show(ui, icon, 16.0, color).on_hover_text(status_label(status))
}

/// A status icon inside a list row: white on a focused selection, otherwise
/// the status color.
pub fn status_badge_in_row(ui: &mut Ui, status: &AppFileStatus, row_fg: Color32) -> Response {
    if row_fg == Color32::WHITE {
        let (_, icon) = status_style(&Palette::current(ui.ctx()), status.kind);
        icons::show(ui, icon, 16.0, row_fg).on_hover_text(status_label(status))
    } else {
        status_badge(ui, status)
    }
}

pub fn status_style(p: &Palette, kind: AppFileStatusKind) -> (Color32, Icon) {
    match kind {
        AppFileStatusKind::New | AppFileStatusKind::Untracked | AppFileStatusKind::Copied => (p.status_new, Icon::StatusAdded),
        AppFileStatusKind::Modified => (p.status_modified, Icon::StatusModified),
        AppFileStatusKind::Deleted => (p.status_deleted, Icon::StatusDeleted),
        AppFileStatusKind::Renamed => (p.status_renamed, Icon::StatusRenamed),
        AppFileStatusKind::Conflicted => (p.status_conflicted, Icon::StatusConflicted),
    }
}

pub fn status_label(status: &AppFileStatus) -> String {
    let mut s = status.kind.label().to_string();
    if let Some(c) = &status.conflict {
        s = format!("{} ({})", s, c.entry.action.describe());
    }
    if let Some(old) = &status.old_path {
        s = format!("{s} from {old}");
    }
    s
}

/// Lay out `text` on one row, cut with "…" to at most `max_width`.
pub fn truncated_galley(ui: &Ui, text: impl Into<String>, font: FontId, color: Color32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// Allocate exactly the galley's size at the cursor and paint it there.
pub fn show_galley(ui: &mut Ui, galley: std::sync::Arc<egui::Galley>, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    resp
}

/// A one-line label that never grows past `max_width` (truncated with "…").
/// Unlike `egui::Label`, the width limit holds inside horizontal layouts.
/// When the text is cut, hovering it shows the full text.
pub fn truncated_label(ui: &mut Ui, text: impl Into<String>, font: FontId, color: Color32, max_width: f32) -> Response {
    let text = text.into();
    let galley = truncated_galley(ui, text.clone(), font, color, max_width);
    let elided = galley.elided;
    let resp = show_galley(ui, galley, color);
    if elided {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

/// Width reserved after a [`path_label`] for a trailing status badge
/// (16px icon plus item spacing).
pub const STATUS_BADGE_RESERVE: f32 = 24.0;

/// Paint a path as "dir/" (muted) + "name" in the space left in the row,
/// minus `trailing` pixels kept free for widgets placed after it. When it
/// doesn't fit, the directory is elided first ("apps/we…/name.ts") so the
/// file name stays readable; the full path is shown on hover.
///
/// The galley is laid out and painted here rather than through
/// `egui::Label`, which would replace the wrap width with the layout's own
/// wrap mode (extend, in a horizontal row) and let the text run under the
/// trailing badge.
pub fn path_label(ui: &mut Ui, path: &str, trailing: f32, strong: Color32, weak: Color32) -> Response {
    let (dir, name) = match path.rfind('/') {
        Some(i) => (&path[..=i], &path[i + 1..]),
        None => ("", path),
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = (ui.available_width() - trailing).max(20.0);
    let painter = ui.painter().clone();
    let measure = |s: &str| painter.layout_no_wrap(s.to_owned(), font.clone(), weak).size().x;
    let job_for = |dir: &str, name: &str, wrap: Option<f32>| {
        let mut job = egui::text::LayoutJob::default();
        job.append(dir, 0.0, egui::TextFormat::simple(font.clone(), weak));
        job.append(name, 0.0, egui::TextFormat::simple(font.clone(), strong));
        if let Some(max_width) = wrap {
            job.wrap = egui::text::TextWrapping { max_width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
        }
        job
    };

    let mut truncated = false;
    let galley = {
        let full = painter.layout_job(job_for(dir, name, None));
        if full.size().x <= width {
            full
        } else {
            truncated = true;
            let name_w = measure(name);
            const ELLIPSIS: &str = "…/";
            if !dir.is_empty() && name_w + measure(ELLIPSIS) <= width {
                // Longest directory prefix (in chars, < whole dir) that still
                // fits next to the name. `starts[k]` is the byte length of
                // the first k chars; 0 chars is known to fit.
                let starts: Vec<usize> = dir.char_indices().map(|(i, _)| i).collect();
                let prefix = |k: usize| format!("{}{ELLIPSIS}", &dir[..starts[k]]);
                let (mut lo, mut hi) = (0usize, starts.len() - 1);
                while lo < hi {
                    let mid = (lo + hi).div_ceil(2);
                    if measure(&prefix(mid)) + name_w <= width {
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                painter.layout_job(job_for(&prefix(lo), name, None))
            } else {
                painter.layout_job(job_for("", name, Some(width)))
            }
        }
    };

    let resp = show_galley(ui, galley, strong);
    if truncated {
        resp.on_hover_text(path)
    } else {
        resp
    }
}

/// "5 minutes ago" style relative time. Port of `relative-time.tsx`.
pub fn relative_time(ts: i64) -> String {
    let now = chrono::Utc::now().timestamp();
    let diff = now - ts;
    if diff < 0 {
        return "in the future".into();
    }
    let plural = |n: i64, unit: &str| if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") };
    match diff {
        0..=44 => "just now".into(),
        45..=89 => "1 minute ago".into(),
        90..=3599 => plural((diff + 30) / 60, "minute"),
        3600..=86_399 => plural((diff + 1800) / 3600, "hour"),
        86_400..=2_591_999 => plural((diff + 43_200) / 86_400, "day"),
        2_592_000..=31_535_999 => plural((diff + 1_296_000) / 2_592_000, "month"),
        _ => plural(diff / 31_536_000, "year"),
    }
}

pub fn system_time_secs(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A full-width selectable row with custom content. Returns the click
/// response covering the whole row. `fg` passed to the closure is the text
/// color to use on the row's background.
pub fn list_row(ui: &mut Ui, height: f32, selected: bool, focused: bool, add_contents: impl FnOnce(&mut Ui, Rect, Color32)) -> Response {
    let p = Palette::current(ui.ctx());
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.08);
    let (bg, fg) = if selected {
        if focused {
            (Some(p.selection), Color32::WHITE)
        } else {
            (Some(p.selection_inactive), p.text)
        }
    } else if hover > 0.0 {
        (Some(p.hover.gamma_multiply(hover)), p.text)
    } else {
        (None, p.text)
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, 0.0, bg);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(12.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    add_contents(&mut child, rect, fg);
    resp
}

/// A thin horizontal separator line using the theme border color.
pub fn hline(ui: &mut Ui) {
    let p = Palette::current(ui.ctx());
    let rect = ui.available_rect_before_wrap();
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0f32, p.border_muted));
    ui.add_space(1.0);
}

/// A primary (accent) button.
pub fn primary_button(ui: &mut Ui, text: impl Into<String>, enabled: bool) -> Response {
    let p = Palette::current(ui.ctx());
    let text: String = text.into();
    let fill = p.accent;
    let btn = egui::Button::new(egui::RichText::new(text).font(semibold(13.0)).color(Color32::WHITE)).fill(fill).stroke(Stroke::NONE);
    ui.add_enabled(enabled, btn)
}

/// A danger (red) button.
pub fn danger_button(ui: &mut Ui, text: impl Into<String>) -> Response {
    let p = Palette::current(ui.ctx());
    let text: String = text.into();
    ui.add(egui::Button::new(egui::RichText::new(text).font(semibold(13.0)).color(Color32::WHITE)).fill(p.error).stroke(Stroke::NONE))
}

/// A small rounded label (tags, counts).
pub fn badge(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    let font = FontId::proportional(11.0);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let size = galley.size() + egui::vec2(12.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, size.y / 2.0, bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
}

/// A tag label with a tag icon.
pub fn tag_badge(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    let font = FontId::proportional(11.0);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, p.accent));
    let size = galley.size() + egui::vec2(28.0, 4.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, size.y / 2.0, p.tag_bg);
    icons::paint_centered(ui, Icon::Tag, egui::pos2(rect.left() + 11.0, rect.center().y), 11.0, p.accent);
    ui.painter().galley(egui::pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0), galley, p.accent);
}

/// Initials avatar (Desktop shows GitHub avatars; without account
/// integration we draw a colored circle with initials).
pub fn avatar(ui: &mut Ui, name: &str, email: &str, size: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let mut h: u32 = 2166136261;
    for b in email.to_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let color: Color32 = egui::ecolor::Hsva::new(hue, 0.42, 0.62, 1.0).into();
    ui.painter().circle_filled(rect.center(), size / 2.0, color);
    let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, initials, semibold(size * 0.4), Color32::WHITE);
    resp.on_hover_text(format!("{name} <{email}>"))
}

/// A warning banner with an alert icon and optional buttons.
pub fn banner(ui: &mut Ui, text: &str, add_buttons: impl FnOnce(&mut Ui)) {
    let p = Palette::current(ui.ctx());
    egui::Frame::NONE
        .fill(p.warning_bg)
        .stroke(Stroke::new(1.0f32, p.warning_border.gamma_multiply(0.6)))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .outer_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                icons::show(ui, Icon::Alert, 16.0, p.warning_text);
                ui.label(egui::RichText::new(text).color(p.warning_text));
                add_buttons(ui);
            });
        });
}

/// A spinner + text, used for loading states. Fills the remaining area and
/// centers the spinner and label as one group, both horizontally and
/// vertically.
pub fn loading(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    let mut size = ui.available_size();
    if !size.y.is_finite() {
        size.y = 80.0; // e.g. inside a scroll area
    }
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, text));
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), p.text_secondary);
    let spinner = 18.0;
    let gap = 10.0;
    let total = spinner + gap + galley.size().x;
    let left = rect.center().x - total / 2.0;
    let y = rect.center().y;
    let spinner_rect = egui::Rect::from_center_size(egui::pos2(left + spinner / 2.0, y), egui::vec2(spinner, spinner));
    egui::Spinner::new().size(spinner).color(p.accent).paint_at(ui, spinner_rect);
    ui.painter().galley(egui::pos2(left + spinner + gap, y - galley.size().y / 2.0), galley, p.text_secondary);
}

/// Uppercase section header used in lists.
pub fn section_header(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    egui::Frame::NONE.fill(p.surface).inner_margin(egui::Margin::symmetric(12, 5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(text.to_uppercase()).font(semibold(10.5)).color(p.text_secondary));
    });
}

/// A single-line text input with a leading search icon.
pub fn search_input(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let p = Palette::current(ui.ctx());
    let resp = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width)
            .margin(egui::Margin { left: 28, right: 6, top: 5, bottom: 5 }),
    );
    // The response rect includes the margin; the icon sits in the left margin.
    icons::paint_centered(ui, Icon::Search, egui::pos2(resp.rect.left() + 14.0, resp.rect.center().y), 14.0, p.text_placeholder);
    resp
}

/// A text input with comfortable padding.
pub fn text_input(ui: &mut Ui, text: &mut String, hint: &str) -> Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 5)))
}

/// Centered empty-state header: icon tile, title and description.
pub fn empty_header(ui: &mut Ui, icon: Icon, color: Color32, title: &str, desc: &str) {
    let p = Palette::current(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 12.0, p.surface);
    ui.painter().rect_stroke(rect, 12.0, egui::Stroke::new(1.0f32, p.border_muted), egui::StrokeKind::Inside);
    icons::paint_centered(ui, icon, rect.center(), 28.0, color);
    ui.add_space(14.0);
    ui.label(egui::RichText::new(title).font(semibold(22.0)).color(p.text));
    ui.add_space(4.0);
    ui.label(egui::RichText::new(desc).color(p.text_secondary));
}

/// A bordered suggestion card with an icon tile, title, description and a
/// right-aligned action. Port of the cards in `no-changes.tsx`.
pub fn suggestion_card(ui: &mut Ui, icon: Icon, title: &str, desc: &str, width: f32, add_action: impl FnOnce(&mut Ui)) {
    let p = Palette::current(ui.ctx());
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        egui::Frame::NONE
            .fill(p.background)
            .stroke(Stroke::new(1.0f32, p.border))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(width - 30.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                    ui.painter().rect_filled(r, 6.0, p.surface);
                    icons::paint_centered(ui, icon, r.center(), 18.0, p.text_secondary);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.set_width((width - 240.0).max(120.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(egui::RichText::new(title).font(semibold(13.0)).color(p.text));
                        if is_shortcut(desc) {
                            ui.horizontal(|ui| kbd(ui, desc));
                        } else {
                            ui.label(egui::RichText::new(desc).size(12.0).color(p.text_secondary));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add_action);
                });
            });
    });
    ui.add_space(8.0);
}

/// A centered icon + message used when a pane has nothing to show.
pub fn placeholder(ui: &mut Ui, icon: Icon, text: &str) {
    let p = Palette::current(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 40.0).max(16.0));
        icons::show(ui, icon, 32.0, p.text_placeholder);
        ui.add_space(8.0);
        ui.label(egui::RichText::new(text).size(14.0).color(p.text_secondary));
    });
}

/// A line of secondary text that wraps.
pub fn muted_line(ui: &mut Ui, text: &str) {
    let p = Palette::current(ui.ctx());
    ui.add(egui::Label::new(egui::RichText::new(text).size(12.0).color(p.text_secondary)).wrap());
}

/// Give a custom list row an accessible name so screen readers (and UI
/// Automation) can see and invoke it.
pub fn row_label(resp: &Response, selected: bool, label: impl Into<String>) {
    let label = label.into();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label.clone()));
}

/// Shorten a path for display: the home folder becomes `~` and, when the
/// result is still longer than `max_chars`, the start is elided so the
/// distinctive end (the folder name) stays visible.
pub fn short_path(path: &str, max_chars: usize) -> String {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    let mut s = path.to_string();
    // Check the char boundary before slicing (a multi-byte path would panic
    // otherwise), and require a separator after the prefix so `C:\Users\ann2`
    // isn't shown as `~2` for home `C:\Users\ann`.
    let n = home.len();
    if !home.is_empty()
        && s.len() >= n
        && s.is_char_boundary(n)
        && matches!(s[n..].chars().next(), None | Some('/') | Some('\\'))
        && gd_models::paths_equal(std::path::Path::new(&s[..n]), std::path::Path::new(&home))
    {
        s = format!("~{}", &s[n..]);
    }
    let n = s.chars().count();
    if n > max_chars && max_chars > 1 {
        let tail: String = s.chars().skip(n - (max_chars - 1)).collect();
        s = format!("…{tail}");
    }
    s
}

/// A shortcut as this platform names its keys. The source writes shortcuts
/// with the Windows and Linux names (`Ctrl+Shift+N`).
pub fn shortcut_label(shortcut: &str) -> String {
    if cfg!(target_os = "macos") {
        mac_shortcut(shortcut)
    } else {
        shortcut.to_string()
    }
}

/// egui's `COMMAND` modifier is Ctrl on Windows and Linux and Cmd on macOS.
/// The shortcuts that use Ctrl everywhere keep it (see `handle_shortcuts`),
/// and so does one that already names Cmd.
fn mac_shortcut(shortcut: &str) -> String {
    let ctrl_everywhere = shortcut.ends_with("+Tab") || shortcut.ends_with("+`") || shortcut.contains("Cmd");
    let key = |k| match k {
        "Ctrl" if !ctrl_everywhere => "Cmd",
        "Alt" => "Option",
        "Backspace" => "Delete",
        k => k,
    };
    shortcut.split('+').map(key).collect::<Vec<_>>().join("+")
}

fn is_shortcut(text: &str) -> bool {
    !text.contains(' ') && text.contains('+') && text.split('+').all(|k| !k.is_empty())
}

/// Render a shortcut such as `Ctrl+Shift+F` as keyboard-key chips.
pub fn kbd(ui: &mut Ui, shortcut: &str) {
    let p = Palette::current(ui.ctx());
    ui.spacing_mut().item_spacing.x = 3.0;
    for (i, key) in shortcut_label(shortcut).split('+').enumerate() {
        if i > 0 {
            ui.label(egui::RichText::new("+").size(11.0).color(p.text_placeholder));
        }
        let g = ui.painter().layout_no_wrap(key.to_string(), FontId::proportional(11.0), p.text_secondary);
        let size = egui::vec2((g.size().x + 10.0).max(20.0), 18.0);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(r, 4.0, p.surface);
        ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0f32, p.border), egui::StrokeKind::Inside);
        // A slightly heavier bottom edge reads as a physical key.
        ui.painter().hline(r.x_range().shrink(2.0), r.bottom() - 0.5, Stroke::new(1.0f32, p.border));
        ui.painter().galley(r.center() - g.size() / 2.0, g, p.text_secondary);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_mac_keys() {
        assert_eq!(super::mac_shortcut("Ctrl+Shift+N"), "Cmd+Shift+N");
        assert_eq!(super::mac_shortcut("Ctrl+Alt+W"), "Cmd+Option+W");
        assert_eq!(super::mac_shortcut("Ctrl+Shift+Backspace"), "Cmd+Shift+Delete");
        assert_eq!(super::mac_shortcut("Ctrl+-"), "Cmd+-");
        assert_eq!(super::mac_shortcut("Ctrl+Shift+Tab"), "Ctrl+Shift+Tab");
        assert_eq!(super::mac_shortcut("Ctrl+`"), "Ctrl+`");
        assert_eq!(super::mac_shortcut("Ctrl+Cmd+F"), "Ctrl+Cmd+F");
        assert_eq!(super::mac_shortcut(""), "");
    }

    #[test]
    fn loading_state_is_centered_in_its_area() {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut area = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            area = ui.available_rect_before_wrap();
            super::loading(ui, "Loading diff…");
        });
        out.textures_delta.clear();
        let bounds = out.shapes.iter().fold(egui::Rect::NOTHING, |r, s| r.union(s.shape.visual_bounding_rect()));
        assert!(bounds.is_positive(), "nothing painted");
        // The spinner is an animated arc, so allow a little slack horizontally.
        assert!((bounds.center().x - area.center().x).abs() < 10.0, "not horizontally centered: {bounds:?} in {area:?}");
        assert!((bounds.center().y - area.center().y).abs() < 3.0, "not vertically centered: {bounds:?} in {area:?}");
    }
}

/// `ScrollArea::show_rows`, but with no vertical item spacing. egui works out
/// which rows are visible from the outer `ui`'s spacing, so a list that turns
/// the spacing off only inside the closure draws its rows shorter than egui
/// expects: fewer rows are drawn than fit, leaving an empty band at the bottom.
pub fn show_rows<R>(ui: &mut Ui, area: egui::ScrollArea, row_h: f32, total: usize, add: impl FnOnce(&mut Ui, std::ops::Range<usize>) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, row_h, total, add).inner
    })
    .inner
}
