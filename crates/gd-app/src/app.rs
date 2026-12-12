//! The application shell. Port of `app/src/ui/app.tsx` (layout, menu,
//! keyboard shortcuts, popups) and `app/src/main-process/menu` (the menu bar).

use crate::changes;
use crate::dialogs::{self, Confirm, Dialog};
use crate::diff_view::DiffViewState;
use crate::highlight::Highlighter;
use crate::history;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::tabs;
use crate::toolbar;
use crate::widgets::empty_header;
use egui::{Key, KeyboardShortcut, Modifiers};
use gd_core::{AppStore, Notice, RepoLoadState, RepositorySection, UpdateStatus};
use gd_models::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A deferred state change, run after the frame is laid out so rendering
/// code can hold borrows of the store.
pub type Deferred = Box<dyn FnOnce(&mut AppStore, &mut UiState)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foldout {
    Repositories,
    Branches,
    Worktrees,
}

/// Which list has keyboard focus for arrow-key navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListFocus {
    #[default]
    None,
    Changes,
    History,
}

/// UI-only state (Desktop keeps this in component state).
#[derive(Default)]
pub struct UiState {
    pub dialogs: Vec<Dialog>,
    pub foldout: Option<Foldout>,
    pub foldout_just_opened: bool,
    pub repo_filter: String,
    pub branch_filter: String,
    pub worktree_filter: String,
    pub changes_anchor: Option<usize>,
    pub history_anchor: Option<usize>,
    pub changes_diff: DiffViewState,
    pub history_diff: DiffViewState,
    pub stash_diff: DiffViewState,
    pub deferred: Vec<Deferred>,
    pub focus_summary: bool,
    pub co_author_input: String,
    pub list_focus: ListFocus,
    pub compare_filter: String,
    pub show_compare_list: bool,
    title: String,
    applied_theme: Option<(ApplicationTheme, u32)>,
    fullscreen: bool,
    geometry_checked: bool,
    /// Boot milestones already logged: first frame, repository ready.
    boot_logged: (bool, bool),
}

/// When the process started, for the boot-time log lines.
static BOOT_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Record the process start; call first thing in `main`.
pub fn mark_boot_start() {
    BOOT_START.get_or_init(std::time::Instant::now);
}

pub fn boot_ms() -> u128 {
    BOOT_START.get().map(|t| t.elapsed().as_millis()).unwrap_or(0)
}

/// Build the store before the window exists, so the last repository starts
/// loading on the worker threads while eframe creates the window and the
/// OpenGL context, instead of only after the first frame. The waker repaints
/// once [`GitDesktopApp::new`] has handed it the egui context; results that
/// arrive before that wait in the channel for the first frame.
pub fn early_store() -> (AppStore, Arc<std::sync::OnceLock<egui::Context>>) {
    let cell: Arc<std::sync::OnceLock<egui::Context>> = Arc::default();
    let c = cell.clone();
    let waker: gd_core::worker::Waker = Arc::new(move || {
        if let Some(ctx) = c.get() {
            ctx.request_repaint();
        }
    });
    (AppStore::new(waker), cell)
}

impl UiState {
    pub fn defer(&mut self, f: impl FnOnce(&mut AppStore, &mut UiState) + 'static) {
        self.deferred.push(Box::new(f));
    }

    pub fn open(&mut self, d: Dialog) {
        self.foldout = None;
        self.dialogs.push(d);
    }

    pub fn toggle_foldout(&mut self, f: Foldout) {
        if self.foldout == Some(f) {
            self.foldout = None;
        } else {
            self.foldout = Some(f);
            self.foldout_just_opened = true;
            self.repo_filter.clear();
            self.branch_filter.clear();
            self.worktree_filter.clear();
        }
    }
}

pub struct GitDesktopApp {
    store: AppStore,
    ui: UiState,
    hl: Highlighter,
}

impl GitDesktopApp {
    pub fn new(cc: &eframe::CreationContext<'_>, mut store: AppStore, ctx_cell: Arc<std::sync::OnceLock<egui::Context>>, open_path: Option<PathBuf>) -> Self {
        let _ = ctx_cell.set(cc.egui_ctx.clone());
        log::info!("Boot: window created after {} ms", boot_ms());
        egui_extras::install_image_loaders(&cc.egui_ctx);
        theme::install_fonts(&cc.egui_ctx);
        let mut ui = UiState {
            changes_diff: DiffViewState::new(),
            history_diff: DiffViewState::new(),
            stash_diff: DiffViewState::new(),
            ..Default::default()
        };
        if let Some(path) = open_path {
            store.add_repositories(vec![path]);
        }
        if !store.session.has_shown_welcome {
            ui.dialogs.push(Dialog::Welcome {
                name: String::new(),
                email: String::new(),
                loaded: false,
            });
        }
        Self {
            store,
            ui,
            hl: Highlighter::new(),
        }
    }
}

/// The window title: the app name and its version, e.g. "Git Desktop RS v0.1.0".
pub fn app_title() -> String {
    format!("Git Desktop RS v{}", env!("CARGO_PKG_VERSION"))
}

/// The window and taskbar icon, drawn at 256 px (eframe scales it down per
/// DPI). The same drawing is embedded in the Windows .exe by `build.rs`.
pub fn app_icon() -> egui::IconData {
    icon_data(crate::app_icon::Style::Rust)
}

fn icon_data(style: crate::app_icon::Style) -> egui::IconData {
    const SIZE: u32 = 256;
    egui::IconData { rgba: crate::app_icon::render_style(SIZE, style), width: SIZE, height: SIZE }
}

/// Shows the dark icon in the title bar and taskbar while the app is in its
/// dark theme (including System when the OS is dark), and the rust-orange one
/// otherwise. The window starts with the orange icon from `app_icon`.
fn sync_window_icon(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SHOWING_DARK: AtomicBool = AtomicBool::new(false);
    let dark = ctx.theme() == egui::Theme::Dark;
    if SHOWING_DARK.swap(dark, Ordering::Relaxed) != dark {
        let style = if dark { crate::app_icon::Style::Dark } else { crate::app_icon::Style::Rust };
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon_data(style)))));
    }
}

/// Keeps the native title bar in the app's theme: dark with white text in
/// the dark theme, light with black text in the light theme (System follows
/// the OS). egui's own sync is turned off because it would pass "follow the
/// system" through for System. On Windows, winit puts the system colours back
/// on any settings change, so the bar is set again when the window regains
/// focus, the system theme changes or the app theme changes. Setting it does
/// not change the system theme egui reads, so the System theme still works.
///
/// egui-winit applies `SetTheme` on Windows by sending the window
/// `WM_NCACTIVATE` off then on, which winit reports as a focus loss and gain.
/// Focus gains shortly after a send are ours and are ignored: answering them
/// would send `SetTheme` every frame and the title bar would flash forever.
fn sync_title_bar(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
    // The (system theme, app theme) last seen, packed: 0 not yet, otherwise
    // 1 + system * 2 + app, with system 0 unknown, 1 light, 2 dark and app
    // 0 light, 1 dark.
    static SEEN: AtomicU8 = AtomicU8::new(0);
    // `input.time` of the last send, as f64 bits.
    static SENT_AT: AtomicU64 = AtomicU64::new(0);
    const ECHO_SECS: f64 = 0.5;
    let system_theme = match ctx.input(|i| i.raw.system_theme) {
        None => 0,
        Some(egui::Theme::Light) => 1,
        Some(egui::Theme::Dark) => 2,
    };
    let dark = ctx.theme() == egui::Theme::Dark;
    let seen = 1 + system_theme * 2 + u8::from(dark);
    let previous = SEEN.swap(seen, Ordering::Relaxed);
    if previous == 0 {
        ctx.options_mut(|o| o.sync_window_theme = false);
    }
    let (now, focused) = ctx.input(|i| (i.time, i.raw.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))));
    let echo = previous != 0 && now - f64::from_bits(SENT_AT.load(Ordering::Relaxed)) < ECHO_SECS;
    if previous != seen || (focused && !echo) {
        SENT_AT.store(now.to_bits(), Ordering::Relaxed);
        let theme = if dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light };
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
    }
}

impl eframe::App for GitDesktopApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.store.process_updates();
        self.store.tick();
        self.repair_window_geometry(ctx);
        self.log_boot();

        let zoom_key = (self.store.preferences.zoom_factor * 100.0).round() as u32;
        if self.ui.applied_theme != Some((self.store.preferences.theme, zoom_key)) {
            theme::apply(ctx, self.store.preferences.theme, self.store.preferences.zoom_factor);
            self.ui.applied_theme = Some((self.store.preferences.theme, zoom_key));
        }
        sync_window_icon(ctx);
        sync_title_bar(ctx);

        self.drain_notices();
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);
        self.update_title(ctx);

        let p = Palette::current(ctx);
        egui::Panel::top("menu_bar")
            .frame(egui::Frame::NONE.fill(p.toolbar_bg).inner_margin(egui::Margin { left: 6, right: 6, top: 3, bottom: 2 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                // The menu bar shares the toolbar's dark chrome (like Desktop on Windows).
                let v = &mut ui.style_mut().visuals;
                v.override_text_color = Some(p.toolbar_text);
                for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                    w.bg_stroke = egui::Stroke::NONE;
                }
                v.widgets.hovered.weak_bg_fill = p.toolbar_hover;
                v.widgets.active.weak_bg_fill = p.toolbar_hover;
                v.widgets.open.weak_bg_fill = p.toolbar_hover;
                egui::MenuBar::new().ui(ui, |ui| menu_bar(ui, &mut self.store, &mut self.ui));
            });
        toolbar::show(ui, &mut self.store, &mut self.ui);
        tabs::show(ui, &mut self.store, &mut self.ui);
        if self.store.git_missing {
            egui::Panel::top("git_missing").frame(egui::Frame::NONE.fill(p.background)).show_separator_line(false).show(ui, |ui| git_missing_banner(ui, &mut self.ui));
        }
        update_banner(ui, &mut self.store, &p);
        self.main_content(ui, &p);
        toolbar::show_foldouts(ctx, &mut self.store, &mut self.ui);
        dialogs::show(ctx, &mut self.store, &mut self.ui, &mut self.hl);
        show_toasts(ctx, &self.store, &p);

        // Run deferred actions (they may enqueue more).
        for _ in 0..4 {
            let fx = std::mem::take(&mut self.ui.deferred);
            if fx.is_empty() {
                break;
            }
            for f in fx {
                f(&mut self.store, &mut self.ui);
            }
        }

        // Wake for the next time-based job (debounced watcher refresh,
        // background-fetch check, toast expiry); results and watcher events
        // wake us through the waker. Busy repositories animate progress, and
        // an idle cap keeps "n minutes ago" labels roughly current.
        let next = if self.store.repo_states.values().any(|s| s.is_busy()) {
            Duration::from_millis(100)
        } else {
            self.store.next_tick_in().min(Duration::from_secs(15))
        };
        ctx.request_repaint_after(next);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.shutdown();
    }
}

/// Shown above everything while git cannot be found: nothing works without it.
/// The app reads PATH when it starts, so a fresh install needs a restart.
fn git_missing_banner(ui: &mut egui::Ui, uis: &mut UiState) {
    crate::widgets::banner(ui, "Git was not found. Install Git, then restart Git Desktop RS.", |ui| {
        if ui.button("Download Git").on_hover_text(gd_core::integrations::GIT_DOWNLOAD_URL).clicked() {
            uis.defer(|s, _| s.open_url(gd_core::integrations::GIT_DOWNLOAD_URL.into()));
        }
    });
}

impl GitDesktopApp {
    /// Log how long the first frame and the selected repository took to show.
    fn log_boot(&mut self) {
        if !self.ui.boot_logged.0 {
            self.ui.boot_logged.0 = true;
            log::info!("Boot: first frame after {} ms", boot_ms());
        }
        if !self.ui.boot_logged.1 {
            let ready = self.store.selected_repository.and_then(|id| self.store.state(id)).is_some_and(|s| s.status_loaded && !s.history.loading && !s.history.commits.is_empty());
            if ready {
                self.ui.boot_logged.1 = true;
                log::info!("Boot: repository ready after {} ms", boot_ms());
            }
        }
    }

    /// eframe persists the window geometry even when the app exits while
    /// minimized (Windows reports -32000,-32000 and a zero size), which would
    /// restore an invisible window. Reset such geometry once at startup.
    fn repair_window_geometry(&mut self, ctx: &egui::Context) {
        if self.ui.geometry_checked {
            return;
        }
        let vp = ctx.input(|i| i.viewport().clone());
        let Some(rect) = vp.outer_rect.or(vp.inner_rect) else { return };
        self.ui.geometry_checked = true;
        if vp.minimized.unwrap_or(false) {
            return;
        }
        let off_screen = rect.min.x < -10_000.0 || rect.min.y < -10_000.0;
        if off_screen || rect.width() < 400.0 || rect.height() < 300.0 {
            let size = egui::vec2(1100.0, 720.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            let monitor = vp.monitor_size.unwrap_or(egui::vec2(1280.0, 800.0));
            let pos = ((monitor - size) / 2.0).max(egui::Vec2::ZERO);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos.to_pos2()));
            log::info!("reset invalid persisted window geometry {rect:?}");
        }
    }

    fn drain_notices(&mut self) {
        while let Some(n) = self.store.notices.pop_front() {
            let d = match n {
                Notice::Error { title, message } => Dialog::Error { title, message },
                Notice::ConflictsFound { repo_id } => {
                    if self.ui.dialogs.iter().any(|d| matches!(d, Dialog::Conflicts { .. })) {
                        continue;
                    }
                    Dialog::Conflicts { repo_id }
                }
                Notice::LocalChangesOverwritten { repo_id, branch } => Dialog::LocalChangesOverwritten { repo_id, branch },
                Notice::PushNeedsPull { repo_id } => Dialog::PushNeedsPull { repo_id },
                Notice::AuthenticationRequired { repo_id, host, retry } => Dialog::Auth {
                    repo_id,
                    host,
                    username: String::new(),
                    password: String::new(),
                    retry,
                },
                Notice::NotARepository { path } => Dialog::NotARepository { path },
                Notice::UnsafeRepository { path } => Dialog::Unsafe { path },
                Notice::OverwriteStash { repo_id } => Dialog::Confirm(Confirm::OverwriteStash { repo_id }),
                Notice::DeleteWorktreeFailed { repo_id, path, error, checkout } => Dialog::DeleteWorktreeFailed { repo_id, path, error, checkout },
            };
            self.ui.open(d);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            let dirs: Vec<PathBuf> = dropped.into_iter().map(|p| if p.is_dir() { p } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p) }).collect();
            self.store.add_repositories(dirs);
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        // The title stays the app name and version; the current repository
        // is already shown in the toolbar.
        let title = app_title();
        if title != self.ui.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.ui.title = title;
        }
    }

    /// Keyboard shortcuts. Port of the accelerators in `main-process/menu/build-default-menu.ts`.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let ca = Modifiers::COMMAND | Modifiers::ALT;
        let c = Modifiers::COMMAND;
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        let mut actions: Vec<MenuAction> = Vec::new();
        // Escape with a dialog open is left for the dialog's window (see
        // `dialogs::window`), so it closes through the dialog's own close
        // path (e.g. Welcome records that it was shown).
        if self.ui.foldout.is_some() && pressed(Modifiers::NONE, Key::Escape) {
            self.ui.foldout = None;
        }
        if !self.ui.dialogs.is_empty() {
            return;
        }
        // Shift variants first: consume_shortcut ignores extra modifiers.
        let shifted = [
            (Key::O, MenuAction::Clone),
            (Key::N, MenuAction::NewBranch),
            (Key::R, MenuAction::RenameBranch),
            (Key::D, MenuAction::DeleteBranch),
            (Key::U, MenuAction::UpdateFromDefault),
            (Key::M, MenuAction::Merge),
            (Key::H, MenuAction::SquashMerge),
            (Key::E, MenuAction::Rebase),
            (Key::B, MenuAction::Compare),
            (Key::P, MenuAction::Pull),
            (Key::T, MenuAction::Fetch),
            (Key::F, MenuAction::ShowInExplorer),
            (Key::A, MenuAction::OpenInEditor),
            (Key::S, MenuAction::Stash),
            (Key::W, MenuAction::NewWorktree),
            (Key::Backspace, MenuAction::DiscardAll),
            (Key::Delete, MenuAction::DiscardAll),
        ];
        if pressed(ca, Key::W) {
            actions.push(MenuAction::WorktreeList);
        }
        // Tabs, browser style. Shift first, as above.
        if pressed(cs, Key::Tab) || pressed(c, Key::PageUp) {
            actions.push(MenuAction::PreviousTab);
        }
        if pressed(c, Key::Tab) || pressed(c, Key::PageDown) {
            actions.push(MenuAction::NextTab);
        }
        // consume_shortcut ignores an extra Alt, and AltGr arrives as Ctrl+Alt
        // on Windows: without this, typing a Polish n-acute (AltGr+N) in the
        // commit message would open "New repository".
        let alt = ctx.input(|i| i.modifiers.alt);
        for (k, a) in shifted {
            if !alt && pressed(cs, k) {
                actions.push(a);
            }
        }
        let plain = [
            (Key::N, MenuAction::NewRepository),
            (Key::O, MenuAction::AddRepository),
            (Key::Comma, MenuAction::Preferences),
            (Key::Num1, MenuAction::ShowChanges),
            (Key::Num2, MenuAction::ShowHistory),
            (Key::T, MenuAction::RepositoryList),
            (Key::W, MenuAction::CloseTab),
            (Key::B, MenuAction::BranchList),
            (Key::P, MenuAction::Push),
            (Key::Backtick, MenuAction::OpenInShell),
            (Key::Plus, MenuAction::ZoomIn),
            (Key::Equals, MenuAction::ZoomIn),
            (Key::Minus, MenuAction::ZoomOut),
            (Key::Num0, MenuAction::ZoomReset),
        ];
        for (k, a) in plain {
            if !alt && pressed(c, k) {
                actions.push(a);
            }
        }
        if pressed(Modifiers::NONE, Key::F11) {
            actions.push(MenuAction::ToggleFullScreen);
        }
        for a in actions {
            if a == MenuAction::ToggleFullScreen {
                self.ui.fullscreen = !self.ui.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.ui.fullscreen));
            } else {
                run_menu_action(ctx, &mut self.store, &mut self.ui, a);
            }
        }
    }

    fn main_content(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(id) = self.store.selected_repository else {
            egui::CentralPanel::default().show(ui, |ui| blank_slate(ui, &mut self.ui));
            return;
        };
        let load_state = self.store.repo_states.get(&id).map(|s| s.load_state.clone()).unwrap_or_default();
        match load_state {
            RepoLoadState::Loading => {
                egui::CentralPanel::default().show(ui, |ui| crate::widgets::loading(ui, "Loading repository…"));
            }
            RepoLoadState::Missing => {
                egui::CentralPanel::default().show(ui, |ui| missing_repository(ui, &mut self.store, &mut self.ui, id));
            }
            RepoLoadState::Unsafe(path) => {
                egui::CentralPanel::default().show(ui, |ui| unsafe_repository(ui, &mut self.ui, &path));
            }
            RepoLoadState::Error(e) => {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() / 2.0 - 140.0).max(24.0));
                        empty_header(ui, Icon::Alert, p.error, "Could not open repository", &e);
                        ui.add_space(18.0);
                        if crate::widgets::primary_button(ui, "Retry", true).clicked() {
                            self.ui.defer(move |s, _| s.retry_open_repository(id));
                        }
                    });
                });
            }
            RepoLoadState::Ready => {
                let section = self.store.repo_states.get(&id).map(|s| s.section).unwrap_or_default();
                egui::Panel::left("repo_sidebar")
                    .resizable(true)
                    .default_size(self.store.preferences.sidebar_width)
                    .size_range(220.0..=600.0)
                    .frame(egui::Frame::NONE.fill(p.sidebar))
                    .show(ui, |ui| {
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("repo_sidebar_width"), ui.max_rect().width()));
                        section_tabs(ui, &mut self.store, &mut self.ui, id, section);
                        match section {
                            RepositorySection::Changes => changes::sidebar(ui, &mut self.store, &mut self.ui, id),
                            RepositorySection::History => history::sidebar(ui, &mut self.store, &mut self.ui, id),
                        }
                    });
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.background)).show(ui, |ui| match section {
                    RepositorySection::Changes => changes::content(ui, &mut self.store, &mut self.ui, &mut self.hl, id),
                    RepositorySection::History => history::content(ui, &mut self.store, &mut self.ui, &mut self.hl, id),
                });
            }
        }
    }
}

fn section_tabs(ui: &mut egui::Ui, store: &mut AppStore, uis: &mut UiState, id: u64, section: RepositorySection) {
    let p = Palette::current(ui.ctx());
    let count = store.repo_states.get(&id).map(|s| s.changes.working_directory.files.len()).unwrap_or(0);
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (sec, icon, label) in [(RepositorySection::Changes, Icon::FileDiff, "Changes"), (RepositorySection::History, Icon::History, "History")] {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(width / 2.0, 38.0), egui::Sense::click());
            let active = sec == section;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
            if resp.hovered() && !active {
                ui.painter().rect_filled(rect, 0.0, p.hover);
            }
            let fg = if active { p.text } else { p.text_secondary };
            let font = if active { theme::semibold(13.0) } else { egui::FontId::proportional(13.0) };
            let text = ui.painter().layout_no_wrap(label.to_string(), font, fg);
            let pill = (sec == RepositorySection::Changes && count > 0).then(|| ui.painter().layout_no_wrap(count.to_string(), theme::semibold(11.0), p.text_secondary));
            let pill_w = pill.as_ref().map(|g| g.size().x + 14.0 + 6.0).unwrap_or(0.0);
            let total = 16.0 + 6.0 + text.size().x + pill_w;
            let mut x = rect.center().x - total / 2.0;
            icons::paint_centered(ui, icon, egui::pos2(x + 8.0, rect.center().y), 16.0, if active { p.accent } else { fg });
            x += 22.0;
            let tw = text.size().x;
            ui.painter().galley(egui::pos2(x, rect.center().y - text.size().y / 2.0), text, fg);
            x += tw + 6.0;
            if let Some(g) = pill {
                let r = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 9.0), egui::vec2(g.size().x + 14.0, 18.0));
                ui.painter().rect_filled(r, 9.0, p.tag_bg);
                ui.painter().galley(r.center() - g.size() / 2.0, g, p.text_secondary);
            }
            if active {
                ui.painter().hline(rect.x_range().shrink(12.0), rect.bottom() - 1.0, egui::Stroke::new(2.0f32, p.accent));
            }
            if resp.clicked() {
                uis.defer(move |s, _| s.set_section(id, sec));
            }
        }
    });
    crate::widgets::hline(ui);
}

/// A large, card-style action button used on the empty states.
fn action_card(ui: &mut egui::Ui, icon: Icon, title: &str, desc: &str, shortcut: &str, width: f32) -> egui::Response {
    let p = Palette::current(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 60.0), egui::Sense::click());
    let bg = if resp.hovered() { p.hover } else { p.background };
    ui.painter().rect(rect, 8.0, bg, egui::Stroke::new(1.0f32, if resp.hovered() { p.accent } else { p.border }), egui::StrokeKind::Inside);
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 32.0, rect.center().y), egui::vec2(32.0, 32.0));
    ui.painter().rect_filled(icon_rect, 6.0, p.surface);
    icons::paint_centered(ui, icon, icon_rect.center(), 18.0, p.accent);
    let t = ui.painter().layout_no_wrap(title.to_string(), theme::semibold(13.5), p.text);
    ui.painter().galley(egui::pos2(rect.left() + 60.0, rect.center().y - t.size().y), t, p.text);
    let d = ui.painter().layout_no_wrap(desc.to_string(), egui::FontId::proportional(12.0), p.text_secondary);
    ui.painter().galley(egui::pos2(rect.left() + 60.0, rect.center().y + 1.0), d, p.text_secondary);
    let k = ui.painter().layout_no_wrap(shortcut.to_string(), egui::FontId::proportional(11.5), p.text_secondary);
    let kr = egui::Rect::from_min_size(egui::pos2(rect.right() - 16.0 - k.size().x - 12.0, rect.center().y - 11.0), egui::vec2(k.size().x + 12.0, 22.0));
    ui.painter().rect(kr, 4.0, p.surface, egui::Stroke::new(1.0f32, p.border_muted), egui::StrokeKind::Inside);
    ui.painter().galley(kr.center() - k.size() / 2.0, k, p.text_secondary);
    resp
}

fn blank_slate(ui: &mut egui::Ui, uis: &mut UiState) {
    let p = Palette::current(ui.ctx());
    let ctx = ui.ctx().clone();
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 190.0).max(24.0));
        empty_header(ui, Icon::Repo, p.accent, "Let's get started", "Add a repository to git-desktop-rs to start working");
        ui.add_space(28.0);
        let w = 440.0f32.min(ui.available_width() - 32.0);
        for (icon, title, desc, shortcut, action) in [
            (Icon::Plus, "Create a new repository", "Initialize a repository on your hard drive", "Ctrl+N", MenuAction::NewRepository),
            (Icon::Download, "Clone a repository", "Copy a repository from a URL", "Ctrl+Shift+O", MenuAction::Clone),
            (Icon::Folder, "Add an existing repository", "Open a repository already on your hard drive", "Ctrl+O", MenuAction::AddRepository),
        ] {
            if action_card(ui, icon, title, desc, shortcut, w).clicked() {
                let ctx = ctx.clone();
                uis.defer(move |s, u| run_menu_action(&ctx, s, u, action));
            }
            ui.add_space(10.0);
        }
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let text = "Tip: drag and drop a repository folder anywhere in this window to add it.";
            let tw = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), p.text_secondary).size().x + 20.0;
            ui.add_space(((ui.available_width() - tw) / 2.0).max(0.0));
            icons::show(ui, Icon::Info, 14.0, p.text_secondary);
            ui.label(egui::RichText::new(text).size(12.0).color(p.text_secondary));
        });
    });
}

fn centered_buttons(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        add(ui);
    });
}

fn missing_repository(ui: &mut egui::Ui, store: &mut AppStore, uis: &mut UiState, id: u64) {
    let p = Palette::current(ui.ctx());
    let Some(repo) = store.repository(id).cloned() else { return };
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 140.0).max(24.0));
        empty_header(
            ui,
            Icon::Alert,
            p.status_conflicted,
            &format!("Can't find \"{}\"", repo.display_name()),
            &format!("It was last seen at {}. Restore the folder, or locate it if you moved it.", repo.path.display()),
        );
        ui.add_space(18.0);
        centered_buttons(ui, 300.0, |ui| {
            if crate::widgets::primary_button(ui, "Try again", true).clicked() {
                uis.defer(move |s, _| s.retry_open_repository(id));
            }
            if icons::button(ui, Icon::Folder, "Locate…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    uis.defer(move |s, _| s.relocate_repository(id, dir));
                }
            }
            if icons::button(ui, Icon::Trash, "Remove").clicked() {
                uis.open(Dialog::RemoveRepository { repo_id: id, trash: false });
            }
        });
    });
}

fn unsafe_repository(ui: &mut egui::Ui, uis: &mut UiState, path: &str) {
    let p = Palette::current(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 140.0).max(24.0));
        empty_header(
            ui,
            Icon::Alert,
            p.status_conflicted,
            "This repository is owned by another user",
            "Git refuses to work in repositories owned by other users unless they are marked as safe.",
        );
        ui.add_space(8.0);
        ui.label(egui::RichText::new(path).monospace().color(p.text_secondary));
        ui.add_space(18.0);
        if crate::widgets::primary_button(ui, "Trust this repository", true).clicked() {
            let path = path.to_string();
            uis.defer(move |s, _| s.trust_repository(path));
        }
    });
}

/// The "update available" bar under the tabs. Port of `ui/banners/update-available.tsx`.
fn update_banner(ui: &mut egui::Ui, store: &mut AppStore, p: &Palette) {
    let UpdateStatus::Available(info) = &store.update_status else {
        return;
    };
    if !store.show_update_banner {
        return;
    }
    let info = info.clone();
    egui::Panel::top("update_banner")
        .frame(egui::Frame::NONE.fill(p.surface).inner_margin(egui::Margin::symmetric(12, 6)))
        .show_separator_line(false)
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(r.x_range(), r.bottom() + 5.5, egui::Stroke::new(1.0, p.border));
            ui.horizontal(|ui| {
                icons::show(ui, Icon::Info, 16.0, p.accent);
                ui.label(egui::RichText::new(format!("Git Desktop RS {} is available.", info.version)).color(p.text).strong());
                ui.label(egui::RichText::new(format!("You have {}.", gd_core::updater::current_version())).color(p.text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::X, "Dismiss").clicked() {
                        store.dismiss_update_banner();
                    }
                    if ui.button("Skip this version").clicked() {
                        store.skip_update(info.version.clone());
                    }
                    if icons::button(ui, Icon::LinkExternal, "View release").clicked() {
                        store.open_url(info.url.clone());
                    }
                });
            });
        });
}

fn show_toasts(ctx: &egui::Context, store: &AppStore, p: &Palette) {
    if store.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts")).anchor(egui::Align2::RIGHT_BOTTOM, [-20.0, -20.0]).order(egui::Order::Tooltip).show(ctx, |ui| {
        for t in &store.toasts {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 10)).corner_radius(8.0).show(ui, |ui| {
                ui.set_max_width(380.0);
                ui.horizontal(|ui| {
                    let (icon, color) = if t.is_error { (Icon::Alert, p.error) } else { (Icon::Check, p.success) };
                    icons::show(ui, icon, 16.0, color);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(&t.message).color(p.text));
                });
            });
            ui.add_space(8.0);
        }
    });
}

// ---------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    NewRepository,
    AddRepository,
    Clone,
    Preferences,
    Exit,
    ShowChanges,
    ShowHistory,
    RepositoryList,
    NextTab,
    PreviousTab,
    CloseTab,
    TogglePinTab,
    BranchList,
    WorktreeList,
    NewWorktree,
    ToggleFullScreen,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ShowStash,
    Push,
    ForcePush,
    Pull,
    Fetch,
    RemoveRepository,
    ViewOnRemote,
    OpenInShell,
    ShowInExplorer,
    OpenInEditor,
    RepositorySettings,
    NewBranch,
    RenameBranch,
    DeleteBranch,
    DiscardAll,
    Stash,
    UpdateFromDefault,
    Compare,
    Merge,
    SquashMerge,
    Rebase,
    About,
    CheckForUpdates,
    OpenDataDir,
}

fn item(ui: &mut egui::Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    let btn = egui::Button::new(label).shortcut_text(shortcut);
    let clicked = ui.add_enabled(enabled, btn).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn menu_bar(ui: &mut egui::Ui, store: &mut AppStore, uis: &mut UiState) {
    let st = store.selected().map(|(_, s)| s);
    let has_repo = st.map(|s| s.repo.is_some()).unwrap_or(false);
    let has_branch = st.and_then(|s| s.current_branch()).is_some();
    let busy = st.map(|s| s.is_busy()).unwrap_or(true);
    let has_remote = st.map(|s| s.remote.is_some()).unwrap_or(false);
    let has_changes = st.map(|s| !s.changes.working_directory.files.is_empty()).unwrap_or(false);
    let has_stash = st.map(|s| s.changes.stash_entry.is_some()).unwrap_or(false);
    let mut action = None;
    let mut a = |cond: bool, act: MenuAction| {
        if cond {
            action = Some(act);
        }
    };
    ui.menu_button("File", |ui| {
        a(item(ui, "New repository…", "Ctrl+N", true), MenuAction::NewRepository);
        a(item(ui, "Add local repository…", "Ctrl+O", true), MenuAction::AddRepository);
        a(item(ui, "Clone repository…", "Ctrl+Shift+O", true), MenuAction::Clone);
        ui.separator();
        a(item(ui, "Options…", "Ctrl+,", true), MenuAction::Preferences);
        ui.separator();
        a(item(ui, "Exit", "Alt+F4", true), MenuAction::Exit);
    });
    ui.menu_button("View", |ui| {
        a(item(ui, "Changes", "Ctrl+1", has_repo), MenuAction::ShowChanges);
        a(item(ui, "History", "Ctrl+2", has_repo), MenuAction::ShowHistory);
        a(item(ui, "Repository list", "Ctrl+T", true), MenuAction::RepositoryList);
        let tabs = store.open_tabs.len();
        a(item(ui, "Next tab", "Ctrl+Tab", tabs > 1), MenuAction::NextTab);
        a(item(ui, "Previous tab", "Ctrl+Shift+Tab", tabs > 1), MenuAction::PreviousTab);
        let pinned = store.selected_repository.is_some_and(|id| store.is_tab_pinned(id));
        a(item(ui, "Close tab", "Ctrl+W", store.selected_repository.is_some() && !pinned), MenuAction::CloseTab);
        a(item(ui, if pinned { "Unpin tab" } else { "Pin tab" }, "", store.selected_repository.is_some()), MenuAction::TogglePinTab);
        a(item(ui, "Branches list", "Ctrl+B", has_repo), MenuAction::BranchList);
        a(item(ui, "Worktrees list", "Ctrl+Alt+W", has_repo), MenuAction::WorktreeList);
        ui.separator();
        a(item(ui, "Show stashed changes", "", has_stash), MenuAction::ShowStash);
        ui.separator();
        a(item(ui, "Toggle full screen", "F11", true), MenuAction::ToggleFullScreen);
        a(item(ui, "Reset zoom", "Ctrl+0", true), MenuAction::ZoomReset);
        a(item(ui, "Zoom in", "Ctrl+=", true), MenuAction::ZoomIn);
        a(item(ui, "Zoom out", "Ctrl+-", true), MenuAction::ZoomOut);
    });
    ui.menu_button("Repository", |ui| {
        a(item(ui, "Push", "Ctrl+P", has_branch && has_remote && !busy), MenuAction::Push);
        a(item(ui, "Force push…", "", has_branch && has_remote && !busy), MenuAction::ForcePush);
        a(item(ui, "Pull", "Ctrl+Shift+P", has_branch && has_remote && !busy), MenuAction::Pull);
        a(item(ui, "Fetch", "Ctrl+Shift+T", has_remote && !busy), MenuAction::Fetch);
        a(item(ui, "Remove…", "", has_repo || store.selected_repository.is_some()), MenuAction::RemoveRepository);
        ui.separator();
        a(item(ui, "View on remote", "", has_remote), MenuAction::ViewOnRemote);
        a(item(ui, "Open in terminal", "Ctrl+`", has_repo), MenuAction::OpenInShell);
        a(item(ui, &format!("Show in {}", gd_core::integrations::file_manager_name()), "Ctrl+Shift+F", has_repo), MenuAction::ShowInExplorer);
        a(item(ui, "Open in external editor", "Ctrl+Shift+A", has_repo), MenuAction::OpenInEditor);
        ui.separator();
        a(item(ui, "New worktree…", "Ctrl+Shift+W", has_repo), MenuAction::NewWorktree);
        ui.separator();
        a(item(ui, "Repository settings…", "", has_repo), MenuAction::RepositorySettings);
    });
    ui.menu_button("Branch", |ui| {
        a(item(ui, "New branch…", "Ctrl+Shift+N", has_repo), MenuAction::NewBranch);
        a(item(ui, "Rename…", "Ctrl+Shift+R", has_branch), MenuAction::RenameBranch);
        a(item(ui, "Delete…", "Ctrl+Shift+D", has_branch), MenuAction::DeleteBranch);
        ui.separator();
        a(item(ui, "Discard all changes…", "Ctrl+Shift+Backspace", has_changes), MenuAction::DiscardAll);
        a(item(ui, "Stash all changes", "Ctrl+Shift+S", has_changes && has_branch), MenuAction::Stash);
        ui.separator();
        a(item(ui, "Update from default branch", "Ctrl+Shift+U", has_branch && !busy), MenuAction::UpdateFromDefault);
        a(item(ui, "Compare to branch", "Ctrl+Shift+B", has_branch), MenuAction::Compare);
        a(item(ui, "Merge into current branch…", "Ctrl+Shift+M", has_branch && !busy), MenuAction::Merge);
        a(item(ui, "Squash and merge into current branch…", "Ctrl+Shift+H", has_branch && !busy), MenuAction::SquashMerge);
        a(item(ui, "Rebase current branch…", "Ctrl+Shift+E", has_branch && !busy), MenuAction::Rebase);
    });
    ui.menu_button("Help", |ui| {
        a(item(ui, "Show app data folder", "", true), MenuAction::OpenDataDir);
        ui.separator();
        a(item(ui, "Check for updates", "", store.update_status != UpdateStatus::Checking), MenuAction::CheckForUpdates);
        a(item(ui, "About git-desktop-rs", "", true), MenuAction::About);
    });
    if let Some(act) = action {
        let ctx = ui.ctx().clone();
        if act == MenuAction::ToggleFullScreen {
            uis.fullscreen = !uis.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(uis.fullscreen));
        } else {
            uis.defer(move |s, u| run_menu_action(&ctx, s, u, act));
        }
    }
}

/// Execute a menu command. Port of the `menu-event` handler in `app.tsx`.
pub fn run_menu_action(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, action: MenuAction) {
    let id = store.selected_repository;
    let st = id.and_then(|i| store.repo_states.get(&i));
    let workdir = st.and_then(|s| s.repo.as_ref()).map(|r| r.workdir.clone());
    match action {
        MenuAction::NewRepository => uis.open(dialogs::repo::create_dialog(store, None, None)),
        MenuAction::AddRepository => uis.open(Dialog::Add { path: String::new() }),
        MenuAction::Clone => uis.open(dialogs::repo::clone_dialog(store)),
        MenuAction::Preferences => uis.open(dialogs::misc::preferences_dialog(store)),
        MenuAction::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        MenuAction::About => uis.open(Dialog::About),
        MenuAction::CheckForUpdates => store.check_for_updates(true),
        MenuAction::OpenDataDir => {
            let dir = store.data_dir().to_path_buf();
            let _ = std::fs::create_dir_all(&dir);
            store.open_folder(dir);
        }
        MenuAction::RepositoryList => uis.toggle_foldout(Foldout::Repositories),
        MenuAction::NextTab | MenuAction::PreviousTab => {
            uis.foldout = None;
            store.cycle_tab(action == MenuAction::NextTab);
        }
        MenuAction::CloseTab => {
            if let Some(id) = id {
                uis.foldout = None;
                store.close_tab(id);
            }
        }
        MenuAction::TogglePinTab => {
            if let Some(id) = id {
                if store.is_tab_pinned(id) {
                    store.unpin_tab(id);
                } else {
                    store.pin_tab(id);
                }
            }
        }
        MenuAction::ZoomIn | MenuAction::ZoomOut | MenuAction::ZoomReset => {
            const STEPS: [f32; 11] = [0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5];
            let cur = store.preferences.zoom_factor;
            let pos = STEPS.iter().position(|z| (*z - cur).abs() < 0.01).unwrap_or(4);
            store.preferences.zoom_factor = match action {
                MenuAction::ZoomIn => STEPS[(pos + 1).min(STEPS.len() - 1)],
                MenuAction::ZoomOut => STEPS[pos.saturating_sub(1)],
                _ => 1.0,
            };
            store.save_preferences();
        }
        MenuAction::ToggleFullScreen => {}
        _ => {
            let Some(id) = id else { return };
            let Some(st) = st else { return };
            let branch = st.current_branch().cloned();
            let has_changes = !st.changes.working_directory.files.is_empty();
            match action {
                MenuAction::ShowChanges => store.set_section(id, RepositorySection::Changes),
                MenuAction::ShowHistory => store.set_section(id, RepositorySection::History),
                MenuAction::BranchList => uis.toggle_foldout(Foldout::Branches),
                MenuAction::WorktreeList => uis.toggle_foldout(Foldout::Worktrees),
                MenuAction::NewWorktree => uis.open(dialogs::worktree::add_worktree_dialog(store, id, None)),
                MenuAction::ShowStash => {
                    store.set_section(id, RepositorySection::Changes);
                    store.view_stash(id);
                }
                MenuAction::Push => store.push(id, false),
                MenuAction::ForcePush => {
                    if store.preferences.confirm_force_push {
                        uis.open(Dialog::Confirm(Confirm::ForcePush { repo_id: id }));
                    } else {
                        store.push(id, true);
                    }
                }
                MenuAction::Pull => store.pull(id),
                MenuAction::Fetch => store.fetch(id, FetchType::UserInitiatedTask),
                MenuAction::RemoveRepository => {
                    if store.preferences.confirm_repository_removal {
                        uis.open(Dialog::RemoveRepository { repo_id: id, trash: false });
                    } else {
                        store.remove_repository(id, false);
                    }
                }
                MenuAction::ViewOnRemote => {
                    if let Some(url) = store.remote_web_url(id) {
                        store.open_url(url);
                    }
                }
                MenuAction::OpenInShell => {
                    if let Some(w) = workdir {
                        store.open_in_shell(w);
                    }
                }
                MenuAction::ShowInExplorer => {
                    if let Some(w) = workdir {
                        store.open_folder(w);
                    }
                }
                MenuAction::OpenInEditor => {
                    if let Some(w) = workdir {
                        store.open_in_editor(w);
                    }
                }
                MenuAction::RepositorySettings => {
                    if let Some(d) = dialogs::repo::settings_dialog(store, id) {
                        uis.open(d);
                    }
                }
                MenuAction::NewBranch => uis.open(dialogs::branch::create_branch_dialog(store, id, None)),
                MenuAction::RenameBranch => {
                    if let Some(b) = branch {
                        uis.open(Dialog::RenameBranch { repo_id: id, name: b.name.clone(), branch: b });
                    }
                }
                MenuAction::DeleteBranch => {
                    if let Some(b) = branch {
                        uis.open(Dialog::DeleteBranch { repo_id: id, branch: b, include_remote: false });
                    }
                }
                MenuAction::DiscardAll => {
                    if has_changes {
                        let files = st.changes.working_directory.files.clone();
                        uis.open(Dialog::Confirm(Confirm::DiscardFiles { repo_id: id, files, all: true }));
                    }
                }
                MenuAction::Stash => {
                    if has_changes {
                        store.stash_changes(id, false);
                    }
                }
                MenuAction::UpdateFromDefault => {
                    if let (Some(def), Some(cur)) = (st.default_branch.clone(), branch) {
                        if def.name != cur.name {
                            let name = def.upstream.clone().filter(|_| def.branch_type == BranchType::Local).unwrap_or(def.name);
                            store.merge_branch(id, name, false);
                        }
                    }
                }
                MenuAction::Compare => {
                    store.set_section(id, RepositorySection::History);
                    uis.show_compare_list = true;
                    uis.compare_filter.clear();
                }
                MenuAction::Merge => uis.open(dialogs::branch::choose_branch(store, id, dialogs::branch::ChoosePurpose::Merge)),
                MenuAction::SquashMerge => uis.open(dialogs::branch::choose_branch(store, id, dialogs::branch::ChoosePurpose::SquashMerge)),
                MenuAction::Rebase => uis.open(dialogs::branch::choose_branch(store, id, dialogs::branch::ChoosePurpose::Rebase)),
                _ => {}
            }
        }
    }
}

/// Switch to `branch`, honoring the uncommitted-changes strategy. Port of
/// `checkoutBranch` + `UncommittedChangesStrategy` handling in the dispatcher.
pub fn switch_branch(store: &mut AppStore, uis: &mut UiState, id: u64, branch: Branch) {
    let Some(st) = store.repo_states.get(&id) else { return };
    if st.current_branch().map(|b| b.name == branch.name).unwrap_or(false) {
        return;
    }
    // A branch checked out in another worktree can't be checked out here:
    // switch to that worktree instead, or (its folder is gone) offer to
    // remove the stale worktree and then check the branch out. Port of
    // `checkoutBranchCore`.
    let local_name = if branch.branch_type == BranchType::Remote {
        st.local_branches().find(|b| b.upstream.as_deref() == Some(branch.name.as_str())).map(|b| b.name.clone())
    } else {
        Some(branch.name.clone())
    };
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone());
    if let Some(wt) = local_name.and_then(|n| st.worktrees.iter().find(|w| w.branch.as_deref() == Some(n.as_str()) && !workdir.as_deref().map(|d| w.is_at(d)).unwrap_or(false))).cloned() {
        let path = std::path::PathBuf::from(&wt.path);
        if wt.is_prunable {
            let strategy = store.preferences.uncommitted_changes_strategy;
            let checkout = gd_core::DeferredCheckout { branch, strategy };
            if let Some(d) = dialogs::worktree::request_delete(store, id, path, Some(checkout)) {
                uis.open(d);
            }
        } else {
            store.switch_worktree(id, path);
        }
        return;
    }
    let has_changes = !st.changes.working_directory.files.is_empty();
    if !has_changes || st.current_branch().is_none() {
        store.checkout_branch(id, branch, UncommittedChangesStrategy::MoveToNewBranch);
        return;
    }
    match store.preferences.uncommitted_changes_strategy {
        UncommittedChangesStrategy::AskForConfirmation => uis.open(Dialog::SwitchBranch { repo_id: id, branch, stash: true }),
        s => store.checkout_branch(id, branch, s),
    }
}
