//! git-desktop-rs: a native Rust rewrite of GitHub Desktop.
//!
//! Port of `app/src/main-process/main.ts` (process entry) and
//! `app/src/ui/index.tsx` (renderer bootstrap).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod app_icon;
mod changes;
mod diff_view;
mod dialogs;
mod highlight;
mod history;
mod icons;
mod tabs;
mod theme;
mod toolbar;
mod widgets;

use std::path::PathBuf;

/// When git needs credentials it runs `GIT_ASKPASS <prompt>`; we point
/// `GIT_ASKPASS` at ourselves, and the helper asks the running app for the
/// answer over a loopback socket using a one-time token (port of
/// `app/src/ask-pass` and `lib/trampoline`). The app only answers prompts for
/// the origin the credentials were entered for.
fn run_askpass(prompt: &str) -> ! {
    println!("{}", gd_git::askpass::request_answer(prompt));
    std::process::exit(0)
}

fn main() -> eframe::Result<()> {
    app::mark_boot_start();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "--askpass").unwrap_or(false) {
        run_askpass(args.get(2).map(|s| s.as_str()).unwrap_or(""));
    }
    // A bare prompt with no flag also means we're being used as askpass.
    if args.len() == 2 && std::env::var_os(gd_git::askpass::ASKPASS_TOKEN_ENV).is_some() && !std::path::Path::new(&args[1]).exists() {
        run_askpass(&args[1]);
    }

    #[cfg(target_os = "macos")]
    gd_core::integrations::use_terminal_path();

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format_timestamp_millis().init();

    if let Ok(exe) = std::env::current_exe() {
        gd_git::core::set_askpass_path(Some(exe));
    }

    // `git-desktop-rs <path>` opens (adding if necessary) a repository, like
    // Desktop's `github <path>` CLI.
    let open_path = args.iter().skip(1).find(|a| !a.starts_with("--")).map(PathBuf::from).map(|p| std::fs::canonicalize(&p).map(gd_git::repo::strip_verbatim).unwrap_or(p));

    // Start loading the last repository now; it runs while the window opens.
    let (store, ctx_cell) = app::early_store();
    log::debug!("Boot: store created after {} ms", app::boot_ms());
    let icon = app::app_icon();
    log::debug!("Boot: icon drawn after {} ms", app::boot_ms());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::app_title())
            .with_app_id("git-desktop-rs")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([760.0, 480.0])
            .with_icon(icon)
            .with_drag_and_drop(true),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "git-desktop-rs",
        options,
        Box::new(move |cc| Ok(Box::new(app::GitDesktopApp::new(cc, store, ctx_cell, open_path)))),
    )
}
