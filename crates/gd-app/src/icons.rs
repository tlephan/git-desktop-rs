//! Vector icons. Desktop uses GitHub's Octicons; we ship a small set of
//! line icons drawn on the same 16×16 grid (`assets/icons/*.svg`, white
//! strokes) that are rasterized by egui's SVG loader and tinted to the
//! current theme color.

use egui::{Color32, ImageSource, Rect, Response, Sense, Ui, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)] // The full icon set ships even if a variant is unused.
pub enum Icon {
    Repo,
    Branch,
    ArrowUp,
    ArrowDown,
    Sync,
    CloudUpload,
    ChevronDown,
    ChevronRight,
    Check,
    X,
    Plus,
    Alert,
    Info,
    StatusModified,
    StatusAdded,
    StatusDeleted,
    StatusRenamed,
    StatusConflicted,
    Stash,
    History,
    FileDiff,
    Search,
    Settings,
    Copy,
    Tag,
    Folder,
    Terminal,
    Code,
    Commit,
    Merge,
    Undo,
    Trash,
    Pin,
    LinkExternal,
    CircleSlash,
    PersonAdd,
    Download,
    Pencil,
    Dot,
}

impl Icon {
    pub fn source(self) -> ImageSource<'static> {
        match self {
            Icon::Repo => egui::include_image!("../assets/icons/repo.svg"),
            Icon::Branch => egui::include_image!("../assets/icons/branch.svg"),
            Icon::ArrowUp => egui::include_image!("../assets/icons/arrow-up.svg"),
            Icon::ArrowDown => egui::include_image!("../assets/icons/arrow-down.svg"),
            Icon::Sync => egui::include_image!("../assets/icons/sync.svg"),
            Icon::CloudUpload => egui::include_image!("../assets/icons/cloud-upload.svg"),
            Icon::ChevronDown => egui::include_image!("../assets/icons/chevron-down.svg"),
            Icon::ChevronRight => egui::include_image!("../assets/icons/chevron-right.svg"),
            Icon::Check => egui::include_image!("../assets/icons/check.svg"),
            Icon::X => egui::include_image!("../assets/icons/x.svg"),
            Icon::Plus => egui::include_image!("../assets/icons/plus.svg"),
            Icon::Alert => egui::include_image!("../assets/icons/alert.svg"),
            Icon::Info => egui::include_image!("../assets/icons/info.svg"),
            Icon::StatusModified => egui::include_image!("../assets/icons/status-modified.svg"),
            Icon::StatusAdded => egui::include_image!("../assets/icons/status-added.svg"),
            Icon::StatusDeleted => egui::include_image!("../assets/icons/status-deleted.svg"),
            Icon::StatusRenamed => egui::include_image!("../assets/icons/status-renamed.svg"),
            Icon::StatusConflicted => egui::include_image!("../assets/icons/status-conflicted.svg"),
            Icon::Stash => egui::include_image!("../assets/icons/stash.svg"),
            Icon::History => egui::include_image!("../assets/icons/history.svg"),
            Icon::FileDiff => egui::include_image!("../assets/icons/file-diff.svg"),
            Icon::Search => egui::include_image!("../assets/icons/search.svg"),
            Icon::Settings => egui::include_image!("../assets/icons/settings.svg"),
            Icon::Copy => egui::include_image!("../assets/icons/copy.svg"),
            Icon::Tag => egui::include_image!("../assets/icons/tag.svg"),
            Icon::Folder => egui::include_image!("../assets/icons/folder.svg"),
            Icon::Terminal => egui::include_image!("../assets/icons/terminal.svg"),
            Icon::Code => egui::include_image!("../assets/icons/code.svg"),
            Icon::Commit => egui::include_image!("../assets/icons/commit.svg"),
            Icon::Merge => egui::include_image!("../assets/icons/merge.svg"),
            Icon::Undo => egui::include_image!("../assets/icons/undo.svg"),
            Icon::Trash => egui::include_image!("../assets/icons/trash.svg"),
            Icon::Pin => egui::include_image!("../assets/icons/pin.svg"),
            Icon::LinkExternal => egui::include_image!("../assets/icons/link-external.svg"),
            Icon::CircleSlash => egui::include_image!("../assets/icons/circle-slash.svg"),
            Icon::PersonAdd => egui::include_image!("../assets/icons/person-add.svg"),
            Icon::Download => egui::include_image!("../assets/icons/download.svg"),
            Icon::Pencil => egui::include_image!("../assets/icons/pencil.svg"),
            Icon::Dot => egui::include_image!("../assets/icons/dot.svg"),
        }
    }

    /// The icon as an egui image of `size` points, tinted `color`.
    pub fn image(self, size: f32, color: Color32) -> egui::Image<'static> {
        egui::Image::new(self.source()).fit_to_exact_size(Vec2::splat(size)).tint(color)
    }
}

/// Paint an icon into `rect` (square).
pub fn paint(ui: &Ui, icon: Icon, rect: Rect, color: Color32) {
    icon.image(rect.width(), color).paint_at(ui, rect);
}

/// Paint an icon of `size` centered at `center`.
pub fn paint_centered(ui: &Ui, icon: Icon, center: egui::Pos2, size: f32, color: Color32) {
    paint(ui, icon, Rect::from_center_size(center, Vec2::splat(size)), color);
}

/// Paint an icon of `size` centered at `center`, rotated clockwise by `angle` radians.
pub fn paint_rotated(ui: &Ui, icon: Icon, center: egui::Pos2, size: f32, color: Color32, angle: f32) {
    icon.image(size, color).rotate(angle, Vec2::splat(0.5)).paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
}

/// Lay out an icon inline.
pub fn show(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, icon, rect, color);
    resp
}

/// A frameless icon button with a hover background and tooltip.
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    let p = crate::theme::Palette::current(ui.ctx());
    let size = Vec2::splat(24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    if resp.hovered() {
        ui.painter().rect_filled(rect, 5.0, p.hover);
    }
    let color = if resp.hovered() { p.text } else { p.text_secondary };
    paint_centered(ui, icon, rect.center(), 16.0, color);
    resp.on_hover_text(tooltip)
}

/// A regular button with a leading icon.
pub fn button(ui: &mut Ui, icon: Icon, text: impl Into<egui::WidgetText>) -> Response {
    let p = crate::theme::Palette::current(ui.ctx());
    ui.add(egui::Button::image_and_text(icon.image(14.0, p.text), text))
}

/// Same as [`button`] but respecting `enabled`.
pub fn button_enabled(ui: &mut Ui, enabled: bool, icon: Icon, text: impl Into<egui::WidgetText>) -> Response {
    let p = crate::theme::Palette::current(ui.ctx());
    let color = if enabled { p.text } else { p.text_placeholder };
    ui.add_enabled(enabled, egui::Button::image_and_text(icon.image(14.0, color), text))
}
