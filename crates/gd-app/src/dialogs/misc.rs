//! General dialogs: errors, about, welcome, preferences, authentication,
//! confirmations, conflicts and squash. Port of `app/src/ui/{about,
//! welcome, preferences, generic-git-auth, multi-commit-operation,
//! merge-conflicts, discard-changes, ...}`.

use super::{enter_pressed, error_text, footer, warning_text, window, Confirm, Dialog};
use crate::app::UiState;
use crate::theme::Palette;
use crate::widgets;
use egui::Ui;
use gd_core::{AppStore, RetryAction, UpdateStatus};
use gd_models::*;

pub fn error(ctx: &egui::Context, title: &str, message: &str) -> bool {
    let mut keep = true;
    let open = window(ctx, if title.is_empty() { "Error" } else { title }, 460.0, |ui| {
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            ui.add(egui::Label::new(message).selectable(true).wrap());
        });
        footer(ui, |ui| {
            if ui.button("Close").clicked() || enter_pressed(ui) {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn about(ctx: &egui::Context, store: &mut AppStore) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "About Git Desktop RS", 420.0, |ui| {
        ui.vertical_centered(|ui| {
            about_title(ui);
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("A native Rust rewrite of GitHub Desktop: a local git client without account integration or telemetry.").color(p.text_secondary));
            ui.add_space(6.0);
            match &store.git_version {
                Some(v) => ui.label(format!("Using {v}")),
                None => ui.label(egui::RichText::new("git was not found on PATH").color(p.error)),
            };
            if store.git_missing && ui.link("Download Git").clicked() {
                store.open_url(gd_core::integrations::GIT_DOWNLOAD_URL.into());
            }
            ui.label(egui::RichText::new(format!("Data folder: {}", store.data_dir().display())).small().color(p.text_secondary));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Based on GitHub Desktop (MIT License). Licensed under the MIT License.").small());
            ui.add_space(8.0);
            update_status(ui, store, &p);
        });
        if let UpdateStatus::Available(info) = &store.update_status {
            if !info.notes.is_empty() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Release notes").strong());
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    ui.add(egui::Label::new(info.notes.as_str()).selectable(true).wrap());
                });
            }
        }
        footer(ui, |ui| {
            if ui.button("Close").clicked() {
                keep = false;
            }
            if let UpdateStatus::Available(info) = &store.update_status {
                let url = info.url.clone();
                if widgets::primary_button(ui, "View release", true).clicked() {
                    store.open_url(url);
                }
            } else if ui.add_enabled(store.update_status != UpdateStatus::Checking, egui::Button::new("Check for updates")).clicked() {
                store.check_for_updates(true);
            }
        });
    });
    keep && open
}

/// One line on where the update check stands. Port of the update section of `about/about.tsx`.
fn update_status(ui: &mut Ui, store: &AppStore, p: &Palette) {
    let (text, color) = match &store.update_status {
        UpdateStatus::NotChecked if store.preferences.check_for_updates => ("Updates are checked automatically.".to_string(), p.text_secondary),
        UpdateStatus::NotChecked => ("Automatic update checks are off (Options, Advanced).".to_string(), p.text_secondary),
        UpdateStatus::Checking => ("Checking for updates...".to_string(), p.text_secondary),
        UpdateStatus::UpToDate => ("You have the latest version.".to_string(), p.success),
        UpdateStatus::Available(info) => (format!("Version {} is available.", info.version), p.accent),
        UpdateStatus::Failed(_) => ("The last update check failed.".to_string(), p.error),
    };
    let resp = ui.label(egui::RichText::new(text).color(color));
    if let UpdateStatus::Failed(e) = &store.update_status {
        resp.on_hover_text(e);
    }
}

/// The app logo followed by the app name, centred as one row. The logo uses
/// the same style as the window icon: dark in the dark theme, rust orange
/// otherwise. Its texture is drawn once per style and kept in egui's memory.
fn about_title(ui: &mut Ui) {
    const LOGO: f32 = 40.0;
    const GAP: f32 = 10.0;
    let style = if ui.ctx().theme() == egui::Theme::Dark { crate::app_icon::Style::Dark } else { crate::app_icon::Style::Rust };
    let id = egui::Id::unique(("about-logo", style == crate::app_icon::Style::Dark));
    let texture = match ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        Some(t) => t,
        None => {
            const SIZE: u32 = 128;
            let image = egui::ColorImage::from_rgba_unmultiplied([SIZE as usize, SIZE as usize], &crate::app_icon::render_style(SIZE, style));
            let t = ui.ctx().load_texture("about-logo", image, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    let title = egui::RichText::new("Git Desktop RS").heading();
    let galley = egui::WidgetText::from(title.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Heading);
    let row = LOGO + GAP + galley.size().x;
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - row) / 2.0).max(0.0));
        ui.spacing_mut().item_spacing.x = GAP;
        ui.add(egui::Image::new((texture.id(), egui::vec2(LOGO, LOGO))));
        ui.label(title);
    });
}

/// Port of `welcome/configure-git.tsx` (the account sign-in steps are out of scope).
pub fn welcome(ctx: &egui::Context, store: &mut AppStore, name: &mut String, email: &mut String, loaded: &mut bool) -> bool {
    if !*loaded && (store.global_identity.name.is_some() || store.global_identity.email.is_some() || store.git_version.is_some() || store.git_missing) {
        *name = store.global_identity.name.clone().unwrap_or_default();
        *email = store.global_identity.email.clone().unwrap_or_default();
        *loaded = true;
    }
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "Welcome to git-desktop-rs", 460.0, |ui| {
        ui.label("Configure Git: this information identifies the commits you create. Anyone will be able to see it if you publish commits.");
        ui.add_space(8.0);
        if store.git_missing {
            error_text(ui, "Git was not found. Install Git, then restart Git Desktop RS. If Git is installed somewhere else, add it to PATH or set GIT_DESKTOP_GIT to git's path.");
            if ui.link("Download Git").on_hover_text(gd_core::integrations::GIT_DOWNLOAD_URL).clicked() {
                store.open_url(gd_core::integrations::GIT_DOWNLOAD_URL.into());
            }
            ui.add_space(6.0);
        }
        super::field(ui, "Name", name, "Your Name");
        super::field(ui, "Email", email, "your-email@example.com");
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new("Example commit").small().color(p.text_secondary));
            ui.horizontal(|ui| {
                widgets::avatar(ui, if name.is_empty() { "?" } else { name.as_str() }, email.as_str(), 24.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Fix all the things").strong());
                    ui.label(egui::RichText::new(format!("{} committed just now", if name.is_empty() { "Your Name" } else { name.as_str() })).small().color(p.text_secondary));
                });
            });
        });
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Finish", true).clicked() {
                if !name.trim().is_empty() && store.global_identity.name.as_deref() != Some(name.trim()) {
                    store.set_global_config("user.name".into(), name.trim().into());
                }
                if !email.trim().is_empty() && store.global_identity.email.as_deref() != Some(email.trim()) {
                    store.set_global_config("user.email".into(), email.trim().into());
                }
                store.complete_welcome();
                keep = false;
            }
            if ui.button("Skip").clicked() {
                store.complete_welcome();
                keep = false;
            }
        });
    });
    if !open {
        store.complete_welcome();
    }
    keep && open
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefTab {
    Integrations,
    Git,
    Appearance,
    Prompts,
    Advanced,
}

pub struct PreferencesDialog {
    tab: PrefTab,
    prefs: Preferences,
    name: String,
    email: String,
    default_branch: String,
    orig: (String, String, String),
}

pub fn preferences_dialog(store: &AppStore) -> Dialog {
    let name = gd_git::config::get_global_config_value("user.name").ok().flatten().unwrap_or_default();
    let email = gd_git::config::get_global_config_value("user.email").ok().flatten().unwrap_or_default();
    let default_branch = gd_git::config::get_default_branch();
    Dialog::Preferences(Box::new(PreferencesDialog {
        tab: PrefTab::Integrations,
        prefs: store.preferences.clone(),
        orig: (name.clone(), email.clone(), default_branch.clone()),
        name,
        email,
        default_branch,
    }))
}

/// Port of `preferences/preferences.tsx` (Accounts and Notifications tabs omitted).
pub fn preferences(ctx: &egui::Context, store: &mut AppStore, d: &mut PreferencesDialog) -> bool {
    let mut keep = true;
    let open = window(ctx, "Options", 600.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(130.0);
                for (t, label) in [(PrefTab::Integrations, "Integrations"), (PrefTab::Git, "Git"), (PrefTab::Appearance, "Appearance"), (PrefTab::Prompts, "Prompts"), (PrefTab::Advanced, "Advanced")] {
                    // The trailing grow atom takes the spare width, so the label sits on the left.
                    if ui.add(egui::Button::selectable(d.tab == t, (label, egui::Atom::grow())).min_size(egui::vec2(120.0, 26.0))).clicked() {
                        d.tab = t;
                    }
                }
            });
            let nav_right = ui.min_rect().right();
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_min_height(320.0);
                ui.set_width(430.0);
                match d.tab {
                    PrefTab::Integrations => integrations_tab(ui, store, d),
                    PrefTab::Git => {
                        ui.heading("Git");
                        super::field(ui, "Name", &mut d.name, "Your Name");
                        super::field(ui, "Email", &mut d.email, "your-email@example.com");
                        ui.add_space(8.0);
                        super::field(ui, "Default branch name for new repositories", &mut d.default_branch, "main");
                        ui.label(egui::RichText::new("These are stored in your global git config (~/.gitconfig).").small());
                        ui.add_space(8.0);
                        ui.checkbox(&mut d.prefs.sign_off_commits, "Add Signed-off-by trailer to commits");
                    }
                    PrefTab::Appearance => {
                        ui.heading("Appearance");
                        ui.label("Theme");
                        ui.horizontal(|ui| {
                            for t in [ApplicationTheme::Light, ApplicationTheme::Dark, ApplicationTheme::System] {
                                ui.radio_value(&mut d.prefs.theme, t, t.label());
                            }
                        });
                        ui.add_space(8.0);
                        ui.label("Diff");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut d.prefs.diff_mode, DiffMode::Unified, "Unified");
                            ui.radio_value(&mut d.prefs.diff_mode, DiffMode::SideBySide, "Split");
                        });
                        ui.add(egui::Slider::new(&mut d.prefs.diff_font_size, 9.0..=20.0).text("Diff font size"));
                        ui.add(egui::Slider::new(&mut d.prefs.tab_size, 1..=8).text("Tab size"));
                        ui.checkbox(&mut d.prefs.syntax_highlighting, "Syntax highlighting in diffs");
                        ui.checkbox(&mut d.prefs.show_diff_check_marks, "Show check marks in the diff");
                        ui.add_space(8.0);
                        ui.add(egui::Slider::new(&mut d.prefs.zoom_factor, 0.67..=2.5).text("Zoom"));
                        ui.add_space(8.0);
                        ui.checkbox(&mut d.prefs.always_show_worktree_list, "Always show the worktree list in the toolbar");
                    }
                    PrefTab::Prompts => {
                        ui.heading("Show a confirmation dialog before…");
                        ui.checkbox(&mut d.prefs.confirm_repository_removal, "Removing repositories");
                        ui.checkbox(&mut d.prefs.confirm_discard_changes, "Discarding changes");
                        ui.checkbox(&mut d.prefs.confirm_discard_stash, "Discarding stash");
                        ui.checkbox(&mut d.prefs.confirm_check_out_commit, "Checking out a commit");
                        ui.checkbox(&mut d.prefs.confirm_force_push, "Force pushing");
                        ui.checkbox(&mut d.prefs.confirm_worktree_removal, "Removing worktrees");
                        ui.checkbox(&mut d.prefs.confirm_undo_commit, "Undo commit");
                        ui.add_space(8.0);
                        ui.label("If I have changes and I switch branches…");
                        ui.radio_value(&mut d.prefs.uncommitted_changes_strategy, UncommittedChangesStrategy::AskForConfirmation, "Ask me where I want the changes to go");
                        ui.radio_value(&mut d.prefs.uncommitted_changes_strategy, UncommittedChangesStrategy::MoveToNewBranch, "Always bring my changes to my new branch");
                        ui.radio_value(&mut d.prefs.uncommitted_changes_strategy, UncommittedChangesStrategy::StashOnCurrentBranch, "Always stash and leave my changes on the current branch");
                    }
                    PrefTab::Advanced => {
                        ui.heading("Advanced");
                        ui.horizontal(|ui| {
                            ui.label("Background fetch every");
                            ui.add(egui::DragValue::new(&mut d.prefs.background_fetch_interval_minutes).range(0..=1440));
                            ui.label("minutes (0 = off)");
                        });
                        ui.checkbox(&mut d.prefs.show_commit_length_warning, "Show commit summary length warning");
                        ui.checkbox(&mut d.prefs.hide_whitespace_in_changes_diff, "Hide whitespace changes in the Changes diff");
                        ui.checkbox(&mut d.prefs.hide_whitespace_in_history_diff, "Hide whitespace changes in the History diff");
                        ui.add_space(8.0);
                        ui.label("Group repositories");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut d.prefs.repository_list_grouping, RepositoryListGrouping::ByRemoteHost, "By remote");
                            ui.radio_value(&mut d.prefs.repository_list_grouping, RepositoryListGrouping::None, "None");
                        });
                        ui.add_space(8.0);
                        ui.label("Updates");
                        ui.checkbox(&mut d.prefs.check_for_updates, "Check for updates automatically");
                        let p = Palette::current(ui.ctx());
                        ui.label(egui::RichText::new("At launch and once a day, the app downloads a small file describing the latest release from github.com. Nothing about you or your repositories is sent.").small().color(p.text_secondary));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(store.update_status != UpdateStatus::Checking, egui::Button::new("Check now")).clicked() {
                                store.check_for_updates(true);
                            }
                            update_status(ui, store, &p);
                        });
                    }
                }
            });
            super::nav_divider(ui, nav_right + 12.0);
        });
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Save", true).clicked() {
                store.preferences = d.prefs.clone();
                store.save_preferences();
                if d.name.trim() != d.orig.0 && !d.name.trim().is_empty() {
                    store.set_global_config("user.name".into(), d.name.trim().into());
                }
                if d.email.trim() != d.orig.1 && !d.email.trim().is_empty() {
                    store.set_global_config("user.email".into(), d.email.trim().into());
                }
                if d.default_branch.trim() != d.orig.2 && !d.default_branch.trim().is_empty() {
                    store.set_global_config("init.defaultBranch".into(), d.default_branch.trim().into());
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

fn integrations_tab(ui: &mut Ui, store: &AppStore, d: &mut PreferencesDialog) {
    let p = Palette::current(ui.ctx());
    ui.heading("Integrations");
    ui.label("External editor");
    let current = d.prefs.external_editor.clone().unwrap_or_else(|| store.editors.first().map(|e| e.name.clone()).unwrap_or_else(|| "None found".into()));
    egui::ComboBox::from_id_salt("pref_editor").selected_text(current).width(300.0).show_ui(ui, |ui| {
        for e in &store.editors {
            ui.selectable_value(&mut d.prefs.external_editor, Some(e.name.clone()), &e.name);
        }
        ui.selectable_value(&mut d.prefs.external_editor, Some("Custom".into()), "Custom…");
    });
    if store.editors.is_empty() {
        ui.label(egui::RichText::new("No supported editors were found. Use a custom command.").small().color(p.text_secondary));
    }
    if d.prefs.external_editor.as_deref() == Some("Custom") {
        let mut cmd = d.prefs.custom_editor_command.clone().unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut cmd).hint_text("\"C:\\path\\editor.exe\" %TARGET_PATH%").desired_width(f32::INFINITY)).changed() {
            d.prefs.custom_editor_command = Some(cmd);
        }
        ui.label(egui::RichText::new("%TARGET_PATH% is replaced with the path to open.").small().color(p.text_secondary));
    }
    ui.add_space(10.0);
    ui.label("Shell");
    let current = d.prefs.shell.clone().unwrap_or_else(|| store.shells.first().map(|e| e.name.clone()).unwrap_or_else(|| "None found".into()));
    egui::ComboBox::from_id_salt("pref_shell").selected_text(current).width(300.0).show_ui(ui, |ui| {
        for s in &store.shells {
            ui.selectable_value(&mut d.prefs.shell, Some(s.name.clone()), &s.name);
        }
        ui.selectable_value(&mut d.prefs.shell, Some("Custom".into()), "Custom…");
    });
    if d.prefs.shell.as_deref() == Some("Custom") {
        let mut cmd = d.prefs.custom_shell_command.clone().unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut cmd).hint_text("wt.exe -d %TARGET_PATH%").desired_width(f32::INFINITY)).changed() {
            d.prefs.custom_shell_command = Some(cmd);
        }
    }
}

/// Port of `generic-git-auth/generic-git-auth.tsx`.
pub fn auth(ctx: &egui::Context, store: &mut AppStore, repo_id: Option<u64>, host: &str, username: &mut String, password: &mut String, retry: &RetryAction) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "Authentication failed", 420.0, |ui| {
        ui.label(format!("We were unable to authenticate with {host}. Please enter your username and password to try again."));
        ui.label(egui::RichText::new("Credentials are kept in memory for this session only. For HTTPS hosts that use tokens, use a personal access token as the password.").small().color(p.text_secondary));
        if host.starts_with("http://") {
            warning_text(ui, "This remote uses unencrypted HTTP: the username and password are sent in clear text.");
        }
        ui.add_space(6.0);
        super::field(ui, "Username", username, "");
        ui.label("Password");
        let resp = ui.add(egui::TextEdit::singleline(password).password(true).desired_width(f32::INFINITY));
        let submit = resp.lost_focus() && enter_pressed(ui);
        footer(ui, |ui| {
            let ok = !username.is_empty() && !password.is_empty();
            if widgets::primary_button(ui, "Save and retry", ok).clicked() || (submit && ok) {
                store.provide_credentials(
                    repo_id,
                    host.to_string(),
                    gd_git::Credentials {
                        username: username.clone(),
                        password: password.clone(),
                        origin: host.to_string(),
                    },
                    retry.clone(),
                );
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn confirm(ctx: &egui::Context, store: &mut AppStore, c: &mut Confirm) -> bool {
    let mut keep = true;
    let (title, body, ok, danger): (String, String, String, bool) = match c {
        Confirm::DiscardFiles { files, all, .. } => {
            let n = files.len();
            (
                if *all { "Confirm discard all changes".into() } else { "Confirm discard changes".into() },
                if n == 1 { format!("Are you sure you want to discard all changes to:\n\n{}", files[0].path()) } else { format!("Are you sure you want to discard all {} changes?", n) } + "\n\nChanges can be restored by retrieving them from the Recycle Bin.",
                if *all { "Discard all changes".into() } else { "Discard changes".into() },
                true,
            )
        }
        Confirm::DiscardLines { path, .. } => ("Confirm discard changes".into(), format!("Are you sure you want to discard the selected lines in {path}?"), "Discard".into(), true),
        Confirm::DiscardStash { .. } => ("Discard stash?".into(), "Are you sure you want to discard these stashed changes?".into(), "Discard".into(), true),
        Confirm::OverwriteStash { .. } => ("Overwrite stash?".into(), "Are you sure you want to proceed? This will overwrite your existing stash with your current changes.".into(), "Overwrite".into(), true),
        Confirm::UndoCommit { commit, .. } => (
            "Undo commit".into(),
            if commit.is_merge_commit {
                "Undoing a merge commit will apply the changes from the merge into your working directory, and committing again will create an entirely new commit. This means you will lose the merge commit and, as a result, commits from the merged branch could disappear from this branch.\n\nAre you sure you want to undo this commit?".into()
            } else {
                format!("Are you sure you want to undo \"{}\"? Its changes will return to your working directory.", commit.summary)
            },
            "Undo".into(),
            false,
        ),
        Confirm::CheckoutCommit { sha, .. } => (
            "Checkout commit?".into(),
            format!("Checking out commit {} will put your repository in a detached HEAD state. You will not be on a branch; commits you make will not belong to any branch.", &sha[..sha.len().min(7)]),
            "Checkout".into(),
            false,
        ),
        Confirm::ResetToCommit { summary, .. } => (
            "Reset to commit".into(),
            format!("Reset the current branch to \"{summary}\"? Commits after it will be removed from the branch and their changes kept in your working directory."),
            "Reset".into(),
            true,
        ),
        Confirm::ForcePush { .. } => (
            "Are you sure you want to force push?".into(),
            "A force push will rewrite history on the remote. Any collaborators working on this branch will need to reset their own local branch to match the history of the remote.".into(),
            "I'm sure".into(),
            true,
        ),
        Confirm::AbortOperation { .. } => ("Abort?".into(), "Are you sure you want to abort? Any conflict resolutions will be lost and the repository restored to its previous state.".into(), "Abort".into(), true),
    };
    let pref = match c {
        Confirm::DiscardFiles { .. } | Confirm::DiscardLines { .. } => Some(&mut store.preferences.confirm_discard_changes),
        Confirm::DiscardStash { .. } => Some(&mut store.preferences.confirm_discard_stash),
        Confirm::UndoCommit { .. } => Some(&mut store.preferences.confirm_undo_commit),
        Confirm::CheckoutCommit { .. } => Some(&mut store.preferences.confirm_check_out_commit),
        Confirm::ForcePush { .. } => Some(&mut store.preferences.confirm_force_push),
        _ => None,
    };
    let mut dont_ask = pref.as_ref().map(|v| !**v).unwrap_or(false);
    let has_pref = pref.is_some();
    let mut accepted = false;
    let open = window(ctx, &title, 440.0, |ui| {
        ui.add(egui::Label::new(&body).wrap());
        if has_pref {
            ui.add_space(6.0);
            ui.checkbox(&mut dont_ask, "Do not show this message again");
        }
        footer(ui, |ui| {
            let clicked = if danger { widgets::danger_button(ui, ok.as_str()).clicked() } else { widgets::primary_button(ui, ok.as_str(), true).clicked() };
            if clicked {
                accepted = true;
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    if accepted {
        if has_pref {
            let v = match c {
                Confirm::DiscardFiles { .. } | Confirm::DiscardLines { .. } => &mut store.preferences.confirm_discard_changes,
                Confirm::DiscardStash { .. } => &mut store.preferences.confirm_discard_stash,
                Confirm::UndoCommit { .. } => &mut store.preferences.confirm_undo_commit,
                Confirm::CheckoutCommit { .. } => &mut store.preferences.confirm_check_out_commit,
                _ => &mut store.preferences.confirm_force_push,
            };
            if *v == dont_ask {
                *v = !dont_ask;
                store.save_preferences();
            }
        }
        match c.clone() {
            Confirm::DiscardFiles { repo_id, files, .. } => store.discard_changes(repo_id, files),
            Confirm::DiscardLines { repo_id, path, diff, selection } => store.discard_lines(repo_id, path, diff, selection),
            Confirm::DiscardStash { repo_id } => store.drop_stash(repo_id),
            Confirm::OverwriteStash { repo_id } => store.stash_changes(repo_id, true),
            Confirm::UndoCommit { repo_id, commit } => store.undo_commit(repo_id, commit),
            Confirm::CheckoutCommit { repo_id, sha } => store.checkout_commit(repo_id, sha),
            Confirm::ResetToCommit { repo_id, sha, .. } => store.reset_to_commit(repo_id, sha),
            Confirm::ForcePush { repo_id } => store.push(repo_id, true),
            Confirm::AbortOperation { repo_id } => store.abort_conflicted_operation(repo_id),
        }
    }
    keep && open
}

/// Port of `push-needs-pull/push-needs-pull-warning.tsx`.
pub fn push_needs_pull(ctx: &egui::Context, store: &mut AppStore, repo_id: u64) -> bool {
    let mut keep = true;
    let open = window(ctx, "Newer commits on remote", 440.0, |ui| {
        ui.add(egui::Label::new("Git Desktop RS is unable to push commits to this branch because there are commits on the remote that are not present on your local branch. Fetch these new commits before pushing in order to reconcile them with your local commits.").wrap());
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Fetch", true).clicked() {
                store.fetch(repo_id, FetchType::UserInitiatedTask);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// Port of `multi-commit-operation/dialog/conflicts-dialog.tsx`.
pub fn conflicts(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, repo_id: u64) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let Some(st) = store.repo_states.get(&repo_id) else { return false };
    let Some(conflict) = st.changes.conflict_state.clone() else {
        // Operation finished or aborted.
        return false;
    };
    let workdir = st.repo.as_ref().map(|r| r.workdir.clone()).unwrap_or_default();
    let (ours, theirs) = match &conflict {
        ConflictState::Merge { current_branch, their_branch, .. } => (current_branch.clone(), their_branch.clone().unwrap_or_else(|| "the incoming branch".into())),
        ConflictState::Rebase { target_branch, .. } => ("the base branch".into(), target_branch.clone()),
        ConflictState::CherryPick { target_branch } => (target_branch.clone().unwrap_or_else(|| "the target branch".into()), "the cherry-picked commit".into()),
        ConflictState::Revert => ("the current branch".into(), "the reverted commit".into()),
    };
    let files: Vec<WorkingDirectoryFileChange> = st.changes.working_directory.conflicted_files().cloned().collect();
    // Files that had conflicts but are now resolved are no longer "conflicted"
    // in status; show what remains.
    let resolutions = st.changes.manual_resolutions.clone();
    let unresolved = files
        .iter()
        .filter(|f| {
            // A chosen ours/theirs version counts as resolved for files with
            // markers too: it's applied when the operation continues.
            if resolutions.contains_key(f.path()) {
                false
            } else if f.status().is_manual_conflict() {
                true
            } else {
                f.status().conflict.as_ref().and_then(|c| c.conflict_marker_count).unwrap_or(0) > 0
            }
        })
        .count();
    let kind = conflict.kind_label();
    let title = if unresolved > 0 { "Resolve conflicts before continuing".to_string() } else { format!("Continue {kind}") };
    let editor = store.preferences.external_editor.clone().or_else(|| store.editors.first().map(|e| e.name.clone())).unwrap_or_else(|| "editor".into());
    let mut actions: Vec<Box<dyn FnOnce(&mut AppStore)>> = Vec::new();
    let open = window(ctx, &title, 520.0, |ui| {
        if unresolved > 0 {
            ui.label(format!("Resolve {unresolved} conflicted file{} to continue the {kind}.", if unresolved == 1 { "" } else { "s" }));
        } else {
            ui.horizontal(|ui| {
                crate::icons::show(ui, crate::icons::Icon::Check, 16.0, p.success);
                ui.label(egui::RichText::new("All conflicts resolved").color(p.success));
            });
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for f in &files {
                let path = f.path().to_string();
                ui.horizontal(|ui| {
                    widgets::status_badge(ui, f.status());
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&path).strong());
                        let markers = f.status().conflict.as_ref().and_then(|c| c.conflict_marker_count);
                        if f.status().is_manual_conflict() {
                            let chosen = resolutions.get(&path).copied();
                            let desc = f.status().conflict.as_ref().map(|c| c.entry.action.describe()).unwrap_or("");
                            ui.label(egui::RichText::new(desc).small().color(p.text_secondary));
                            let label = match chosen {
                                Some(ManualConflictResolution::Ours) => format!("Using the version from {ours}"),
                                Some(ManualConflictResolution::Theirs) => format!("Using the version from {theirs}"),
                                None => "Choose a version…".to_string(),
                            };
                            ui.menu_button(label, |ui| {
                                if ui.button(format!("Use the modified file from {ours}")).clicked() {
                                    let p2 = path.clone();
                                    actions.push(Box::new(move |s| s.set_manual_resolution(repo_id, p2, Some(ManualConflictResolution::Ours))));
                                    ui.close();
                                }
                                if ui.button(format!("Use the modified file from {theirs}")).clicked() {
                                    let p2 = path.clone();
                                    actions.push(Box::new(move |s| s.set_manual_resolution(repo_id, p2, Some(ManualConflictResolution::Theirs))));
                                    ui.close();
                                }
                                if chosen.is_some() && ui.button("Undo choice").clicked() {
                                    let p2 = path.clone();
                                    actions.push(Box::new(move |s| s.set_manual_resolution(repo_id, p2, None)));
                                    ui.close();
                                }
                            });
                        } else {
                            match markers {
                                Some(0) => {
                                    ui.label(egui::RichText::new("No conflicts remaining").small().color(p.success));
                                }
                                Some(n) => {
                                    ui.label(egui::RichText::new(format!("{n} conflict{}", if n == 1 { "" } else { "s" })).small().color(p.status_conflicted));
                                }
                                None => {
                                    ui.label(egui::RichText::new("Conflicted").small().color(p.status_conflicted));
                                }
                            }
                            ui.horizontal(|ui| {
                                if ui.small_button(format!("Open in {editor}")).clicked() {
                                    let abs = workdir.join(&path);
                                    actions.push(Box::new(move |s| s.open_in_editor(abs)));
                                }
                                ui.menu_image_button(crate::icons::Icon::ChevronDown.image(14.0, p.text_secondary), |ui| {
                                    if ui.button(format!("Use the modified file from {ours}")).clicked() {
                                        let p2 = path.clone();
                                        actions.push(Box::new(move |s| s.set_manual_resolution(repo_id, p2, Some(ManualConflictResolution::Ours))));
                                        ui.close();
                                    }
                                    if ui.button(format!("Use the modified file from {theirs}")).clicked() {
                                        let p2 = path.clone();
                                        actions.push(Box::new(move |s| s.set_manual_resolution(repo_id, p2, Some(ManualConflictResolution::Theirs))));
                                        ui.close();
                                    }
                                });
                                if let Some(r) = resolutions.get(&path) {
                                    ui.label(egui::RichText::new(match r {
                                        ManualConflictResolution::Ours => format!("Using {ours}"),
                                        ManualConflictResolution::Theirs => format!("Using {theirs}"),
                                    }).small());
                                }
                            });
                        }
                    });
                });
                ui.separator();
            }
        });
        footer(ui, |ui| {
            if widgets::primary_button(ui, format!("Continue {kind}"), unresolved == 0).clicked() {
                actions.push(Box::new(move |s| s.continue_conflicted_operation(repo_id)));
                keep = false;
            }
            if ui.button(format!("Abort {kind}")).clicked() {
                actions.push(Box::new(move |s| s.abort_conflicted_operation(repo_id)));
                keep = false;
            }
            if ui.button("Close").on_hover_text("Resolve later; the banner in Changes reopens this dialog").clicked() {
                keep = false;
            }
        });
    });
    for a in actions {
        a(store);
    }
    let _ = uis;
    keep && open
}

pub fn squash_dialog(repo_id: u64, commits: Vec<Commit>) -> Dialog {
    // Newest first; the oldest commit's message leads (Desktop squashes onto it).
    let oldest = commits.last().cloned();
    let summary = oldest.as_ref().map(|c| c.summary.clone()).unwrap_or_default();
    let mut description = oldest.as_ref().map(|c| c.body.trim().to_string()).unwrap_or_default();
    for c in commits.iter().rev().skip(1) {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&c.summary);
        if !c.body.trim().is_empty() {
            description.push_str("\n\n");
            description.push_str(c.body.trim());
        }
    }
    Dialog::Squash { repo_id, commits, summary, description }
}

pub fn squash(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, commits: &mut Vec<Commit>, summary: &mut String, description: &mut String) -> bool {
    let mut keep = true;
    let open = window(ctx, &format!("Squash {} commits", commits.len()), 480.0, |ui| {
        super::field(ui, "Summary", summary, "Summary (required)");
        ui.label("Description");
        ui.add(egui::TextEdit::multiline(description).desired_rows(8).desired_width(f32::INFINITY));
        footer(ui, |ui| {
            if widgets::primary_button(ui, format!("Squash {} commits", commits.len()), !summary.trim().is_empty()).clicked() {
                let msg = format_commit_message(&CommitContext {
                    summary: summary.trim().to_string(),
                    description: Some(description.clone()),
                    amend: false,
                    trailers: Vec::new(),
                });
                store.squash_commits(repo_id, std::mem::take(commits), msg);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}
