//! Repository dialogs. Port of `app/src/ui/{clone-repository,
//! add-repository, remove-repository, repository-settings}` and
//! `untrusted-repository` handling.

use super::{enter_pressed, error_text, field, footer, warning_text, window, Dialog};
use crate::app::UiState;
use crate::theme::Palette;
use crate::widgets;
use gd_core::{AppStore, CreateRepositoryOptions};
use std::path::{Path, PathBuf};

fn default_clone_dir(store: &AppStore) -> PathBuf {
    store
        .session
        .last_clone_dir
        .clone()
        .or_else(|| dirs_documents().map(|d| d.join("GitHub")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn dirs_documents() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join("Documents"))
}

/// Infer the folder name a URL clones into (port of `getDefaultDir` / `parseRepositoryIdentifier`).
fn repo_name_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let name = trimmed.rsplit(['/', ':', '\\']).next()?;
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn clone_dialog(store: &AppStore) -> Dialog {
    Dialog::Clone {
        url: String::new(),
        path: default_clone_dir(store).display().to_string(),
        path_edited: false,
    }
}

pub fn clone(ctx: &egui::Context, store: &mut AppStore, url: &mut String, path: &mut String, path_edited: &mut bool) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let open = window(ctx, "Clone a repository", 480.0, |ui| {
        let resp = field(ui, "Repository URL or local path", url, "https://example.com/owner/repo.git, git@host:owner/repo.git");
        if resp.changed() && !*path_edited {
            let base = default_clone_dir(store);
            *path = match repo_name_from_url(url) {
                Some(n) => base.join(n).display().to_string(),
                None => base.display().to_string(),
            };
        }
        ui.add_space(6.0);
        ui.label("Local path");
        ui.horizontal(|ui| {
            if ui.add(egui::TextEdit::singleline(path).desired_width(ui.available_width() - 80.0)).changed() {
                *path_edited = true;
            }
            if ui.button("Choose…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_directory(default_clone_dir(store)).pick_folder() {
                    let dir = match repo_name_from_url(url) {
                        Some(n) => dir.join(n),
                        None => dir,
                    };
                    *path = dir.display().to_string();
                    *path_edited = true;
                }
            }
        });
        let target = PathBuf::from(path.trim());
        let exists_non_empty = target.exists() && std::fs::read_dir(&target).map(|mut d| d.next().is_some()).unwrap_or(false);
        if exists_non_empty {
            error_text(ui, "This folder contains files. Git can only clone to empty folders.");
        }
        ui.label(egui::RichText::new("Credentials come from your git credential helper; if authentication fails you'll be asked for a username and password.").small().color(p.text_secondary));
        let valid = !url.trim().is_empty() && !path.trim().is_empty() && !exists_non_empty;
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Clone", valid).clicked() || (valid && enter_pressed(ui)) {
                store.clone_repository(url.trim().to_string(), target.clone());
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub struct CreateRepoDialog {
    name: String,
    description: String,
    path: String,
    readme: bool,
    gitignore: Option<String>,
    license: Option<String>,
    templates: Vec<String>,
}

pub fn create_dialog(store: &AppStore, parent: Option<PathBuf>, name: Option<String>) -> Dialog {
    let path = parent.unwrap_or_else(|| default_clone_dir(store));
    Dialog::Create(Box::new(CreateRepoDialog {
        name: name.unwrap_or_default(),
        description: String::new(),
        path: path.display().to_string(),
        readme: false,
        gitignore: None,
        license: None,
        templates: gd_core::templates::gitignore_template_names(store.data_dir()),
    }))
}

/// Port of `sanitizedRepositoryName`: replace characters GitHub wouldn't allow.
fn sanitized_repo_name(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' }).collect();
    s
}

/// Why a (sanitized) folder name can't be used, if it can't. `.`/`..` would
/// resolve to the parent folder itself (and `git add .` everything in it);
/// device names and a trailing dot don't round-trip on Windows.
fn invalid_folder_name_reason(name: &str) -> Option<&'static str> {
    if name.chars().all(|c| c == '.') {
        return Some("The name can't consist only of dots.");
    }
    if name.ends_with('.') {
        return Some("The name can't end with a dot.");
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit() && stem.as_bytes()[3] != b'0');
    if reserved {
        return Some("That name is reserved by Windows.");
    }
    None
}

/// Port of `add-repository/create-repository.tsx`.
pub fn create(ctx: &egui::Context, store: &mut AppStore, d: &mut CreateRepoDialog) -> bool {
    let mut keep = true;
    let open = window(ctx, "Create a new repository", 480.0, |ui| {
        field(ui, "Name", &mut d.name, "repository-name");
        let sanitized = sanitized_repo_name(&d.name);
        let name_error = if sanitized.is_empty() { None } else { invalid_folder_name_reason(&sanitized) };
        if let Some(reason) = name_error {
            error_text(ui, reason);
        } else if !d.name.trim().is_empty() && sanitized != d.name.trim() {
            warning_text(ui, &format!("Will be created as {sanitized}"));
        }
        field(ui, "Description", &mut d.description, "");
        ui.label("Local path");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut d.path).desired_width(ui.available_width() - 80.0));
            if ui.button("Choose…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    d.path = dir.display().to_string();
                }
            }
        });
        let full = PathBuf::from(d.path.trim()).join(&sanitized);
        let already_repo = full.join(".git").exists();
        if already_repo {
            error_text(ui, &format!("{} is already a git repository.", full.display()));
        }
        ui.add_space(4.0);
        ui.checkbox(&mut d.readme, "Initialize this repository with a README");
        ui.horizontal(|ui| {
            ui.label("Git ignore");
            egui::ComboBox::from_id_salt("create_gitignore").selected_text(d.gitignore.clone().unwrap_or_else(|| "None".into())).show_ui(ui, |ui| {
                ui.selectable_value(&mut d.gitignore, None, "None");
                for t in &d.templates {
                    ui.selectable_value(&mut d.gitignore, Some(t.clone()), t);
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label("License");
            egui::ComboBox::from_id_salt("create_license").selected_text(d.license.clone().unwrap_or_else(|| "None".into())).show_ui(ui, |ui| {
                ui.selectable_value(&mut d.license, None, "None");
                for l in gd_core::templates::LICENSES {
                    ui.selectable_value(&mut d.license, Some(l.spdx.to_string()), l.name);
                }
            });
        });
        let valid = !sanitized.is_empty() && name_error.is_none() && !d.path.trim().is_empty() && !already_repo;
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Create repository", valid).clicked() {
                store.create_repository(CreateRepositoryOptions {
                    name: sanitized.clone(),
                    parent_dir: PathBuf::from(d.path.trim()),
                    description: d.description.clone(),
                    readme: d.readme,
                    gitignore_template: d.gitignore.clone(),
                    license: d.license.clone(),
                });
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// Port of `add-repository/add-existing-repository.tsx`.
pub fn add(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, path: &mut String) -> bool {
    let mut keep = true;
    let _ = uis;
    let open = window(ctx, "Add local repository", 460.0, |ui| {
        ui.label("Local path");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(path).hint_text("repository path").desired_width(ui.available_width() - 80.0));
            if ui.button("Choose…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    *path = dir.display().to_string();
                }
            }
        });
        let p = Path::new(path.trim());
        let exists = !path.trim().is_empty() && p.is_dir();
        if !path.trim().is_empty() && !exists {
            error_text(ui, "This directory does not exist.");
        }
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Add repository", exists).clicked() || (exists && enter_pressed(ui)) {
                store.add_repositories(vec![PathBuf::from(path.trim())]);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn not_a_repository(ctx: &egui::Context, store: &mut AppStore, uis: &mut UiState, path: &Path) -> bool {
    let mut keep = true;
    let open = window(ctx, "Not a Git repository", 440.0, |ui| {
        ui.add(egui::Label::new(format!("{} does not appear to be a Git repository.\n\nWould you like to create a repository here instead?", path.display())).wrap());
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Create a repository", true).clicked() {
                let parent = path.parent().map(|p| p.to_path_buf());
                let name = path.file_name().map(|n| n.to_string_lossy().to_string());
                uis.dialogs.push(create_dialog(store, parent, name));
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn unsafe_repo(ctx: &egui::Context, store: &mut AppStore, path: &str) -> bool {
    let mut keep = true;
    let open = window(ctx, "Untrusted repository", 460.0, |ui| {
        ui.add(egui::Label::new(format!("The repository at {path} is owned by another user. Git only works in such repositories if they are added to the safe.directory configuration.\n\nDo you trust the owner of this repository?")).wrap());
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Trust and add", true).clicked() {
                store.trust_repository(path.to_string());
                store.add_repositories(vec![PathBuf::from(path)]);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

/// Port of `remove-repository/confirm-remove-repository.tsx`.
pub fn remove(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, trash: &mut bool) -> bool {
    let mut keep = true;
    let name = store.repository(repo_id).map(|r| r.display_name()).unwrap_or_default();
    let p = Palette::current(ctx);
    let open = window(ctx, "Remove repository", 440.0, |ui| {
        ui.label(format!("Are you sure you want to remove the repository \"{name}\" from git-desktop-rs?"));
        ui.label(egui::RichText::new("The repository will be removed from the app, but its files stay on disk unless you choose otherwise.").small().color(p.text_secondary));
        ui.add_space(6.0);
        ui.checkbox(trash, format!("Also move this repository to the {}", gd_core::integrations::trash_name()));
        footer(ui, |ui| {
            let btn = egui::Button::new(egui::RichText::new("Remove").color(egui::Color32::WHITE)).fill(p.error);
            if ui.add(btn).clicked() {
                store.remove_repository(repo_id, *trash);
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn alias(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, alias: &mut String) -> bool {
    let mut keep = true;
    let open = window(ctx, "Repository alias", 380.0, |ui| {
        let resp = field(ui, "Alias", alias, "");
        resp.request_focus();
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Save", true).clicked() || enter_pressed(ui) {
                store.set_repository_alias(repo_id, Some(alias.trim().to_string()));
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

pub fn group(ctx: &egui::Context, store: &mut AppStore, repo_id: u64, group: &mut String) -> bool {
    let mut keep = true;
    let open = window(ctx, "Change group name", 380.0, |ui| {
        field(ui, "Group", group, "leave empty to group by remote");
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Save", true).clicked() || enter_pressed(ui) {
                store.set_repository_group(repo_id, Some(group.trim().to_string()));
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    keep && open
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Remote,
    IgnoredFiles,
    GitConfig,
}

pub struct RepoSettingsDialog {
    repo_id: u64,
    tab: SettingsTab,
    remote_name: String,
    remote_url: String,
    orig_remote_url: String,
    gitignore: String,
    orig_gitignore: String,
    use_global: bool,
    name: String,
    email: String,
    orig_local: (Option<String>, Option<String>),
}

pub fn settings_dialog(store: &AppStore, id: u64) -> Option<Dialog> {
    let st = store.repo_states.get(&id)?;
    let repo = st.repo.clone()?;
    let remote = st.remote.clone().or_else(|| st.remotes.first().cloned());
    let gitignore = gd_git::misc::read_gitignore(&repo).ok().flatten().unwrap_or_default();
    let local_name = gd_git::config::get_config_value(&repo, "user.name", true).ok().flatten();
    let local_email = gd_git::config::get_config_value(&repo, "user.email", true).ok().flatten();
    let use_global = local_name.is_none() && local_email.is_none();
    Some(Dialog::RepoSettings(Box::new(RepoSettingsDialog {
        repo_id: id,
        tab: SettingsTab::Remote,
        remote_name: remote.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| "origin".into()),
        remote_url: remote.as_ref().map(|r| r.url.clone()).unwrap_or_default(),
        orig_remote_url: remote.as_ref().map(|r| r.url.clone()).unwrap_or_default(),
        orig_gitignore: gitignore.clone(),
        gitignore,
        use_global,
        name: local_name.clone().or_else(|| store.global_identity.name.clone()).unwrap_or_default(),
        email: local_email.clone().or_else(|| store.global_identity.email.clone()).unwrap_or_default(),
        orig_local: (local_name, local_email),
    })))
}

/// Port of `repository-settings/repository-settings.tsx` (Fork behavior tab omitted).
pub fn settings(ctx: &egui::Context, store: &mut AppStore, d: &mut RepoSettingsDialog) -> bool {
    let mut keep = true;
    let p = Palette::current(ctx);
    let remotes = store.repo_states.get(&d.repo_id).map(|s| s.remotes.clone()).unwrap_or_default();
    let preferred = store.repository(d.repo_id).and_then(|r| r.workflow_preferences.preferred_remote.clone());
    let open = window(ctx, "Repository settings", 560.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(120.0);
                for (t, label) in [(SettingsTab::Remote, "Remote"), (SettingsTab::IgnoredFiles, "Ignored files"), (SettingsTab::GitConfig, "Git config")] {
                    if ui.add_sized([110.0, 26.0], egui::Button::selectable(d.tab == t, label)).clicked() {
                        d.tab = t;
                    }
                }
            });
            let nav_right = ui.min_rect().right();
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_min_height(280.0);
                ui.set_width(400.0);
                match d.tab {
                    SettingsTab::Remote => {
                        field(ui, &format!("Primary remote repository ({})", d.remote_name), &mut d.remote_url, "https://example.com/owner/repo.git");
                        ui.label(egui::RichText::new("Leave empty to remove the remote.").small().color(p.text_secondary));
                        if remotes.len() > 1 {
                            ui.add_space(8.0);
                            ui.label("Remote used for fetch/pull/push");
                            let current = preferred.clone().unwrap_or_else(|| "Automatic".into());
                            egui::ComboBox::from_id_salt("preferred_remote").selected_text(current).show_ui(ui, |ui| {
                                if ui.selectable_label(preferred.is_none(), "Automatic").clicked() {
                                    store.set_preferred_remote(d.repo_id, None);
                                }
                                for r in &remotes {
                                    if ui.selectable_label(preferred.as_deref() == Some(r.name.as_str()), format!("{} ({})", r.name, r.url)).clicked() {
                                        store.set_preferred_remote(d.repo_id, Some(r.name.clone()));
                                        d.remote_name = r.name.clone();
                                        d.remote_url = r.url.clone();
                                        d.orig_remote_url = r.url.clone();
                                    }
                                }
                            });
                        }
                    }
                    SettingsTab::IgnoredFiles => {
                        ui.label("Editing .gitignore. This file specifies intentionally untracked files that Git should ignore. Files already tracked by Git are not affected.");
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            ui.add(egui::TextEdit::multiline(&mut d.gitignore).code_editor().desired_rows(14).desired_width(f32::INFINITY));
                        });
                    }
                    SettingsTab::GitConfig => {
                        ui.radio_value(&mut d.use_global, true, "Use my global Git config");
                        ui.radio_value(&mut d.use_global, false, "Use a local Git config");
                        ui.add_space(6.0);
                        ui.add_enabled_ui(!d.use_global, |ui| {
                            field(ui, "Name", &mut d.name, "");
                            field(ui, "Email", &mut d.email, "");
                        });
                    }
                }
            });
            super::nav_divider(ui, nav_right + 12.0);
        });
        footer(ui, |ui| {
            if widgets::primary_button(ui, "Save", true).clicked() {
                let id = d.repo_id;
                if d.remote_url.trim() != d.orig_remote_url {
                    let url = d.remote_url.trim().to_string();
                    store.set_remote(id, d.remote_name.clone(), if url.is_empty() { None } else { Some(url) });
                }
                if d.gitignore != d.orig_gitignore {
                    store.save_gitignore(id, d.gitignore.clone());
                }
                if d.use_global {
                    if d.orig_local.0.is_some() {
                        store.set_local_config(id, "user.name".into(), None);
                    }
                    if d.orig_local.1.is_some() {
                        store.set_local_config(id, "user.email".into(), None);
                    }
                } else {
                    if d.orig_local.0.as_deref() != Some(d.name.trim()) {
                        store.set_local_config(id, "user.name".into(), Some(d.name.clone()));
                    }
                    if d.orig_local.1.as_deref() != Some(d.email.trim()) {
                        store.set_local_config(id, "user.email".into(), Some(d.email.clone()));
                    }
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
