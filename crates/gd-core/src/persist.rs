//! Persistence of repositories and preferences. Desktop keeps repositories in
//! IndexedDB and preferences in localStorage; we keep both as JSON files in
//! the platform config directory.

use gd_models::{Preferences, Repository};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The application's data directory, e.g. `%APPDATA%\git-desktop-rs`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GIT_DESKTOP_DATA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(std::env::temp_dir))
        .join("git-desktop-rs")
}

fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    match std::fs::read_to_string(path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            // The defaults will be saved over this file later, so keep a copy
            // of what couldn't be read (a hand edit, a newer version's format,
            // a torn write) instead of losing it.
            let backup = path.with_extension("json.corrupt");
            let kept = std::fs::copy(path, &backup).is_ok();
            log::error!("Failed to parse {}: {e}{}", path.display(), if kept { format!(" (kept a copy at {})", backup.display()) } else { String::new() });
            T::default()
        }),
        Err(_) => T::default(),
    }
}

fn save_json<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match serde_json::to_string_pretty(value) {
        Ok(s) => {
            // Write atomically: temp file then rename.
            // Flush the temp file before the rename so a crash or power loss
            // can't leave a renamed-but-empty file behind.
            let tmp = path.with_extension("json.tmp");
            let written = (|| -> std::io::Result<()> {
                use std::io::Write;
                let mut f = std::fs::File::create(&tmp)?;
                f.write_all(s.as_bytes())?;
                f.sync_all()
            })();
            match written {
                Ok(()) => {
                    if let Err(e) = std::fs::rename(&tmp, path) {
                        log::error!("Failed to save {}: {e}", path.display());
                    }
                }
                Err(e) => log::error!("Failed to write {}: {e}", tmp.display()),
            }
        }
        Err(e) => log::error!("Failed to serialize {}: {e}", path.display()),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RepositoriesFile {
    pub next_id: u64,
    pub repositories: Vec<Repository>,
    pub selected: Option<u64>,
    /// Repositories open as tabs, in tab order.
    pub tabs: Vec<u64>,
    /// Pinned tabs, a subset of `tabs`. They come first in the strip.
    pub pinned: Vec<u64>,
}

/// Session state that is persisted between launches.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionFile {
    /// Last time each repository was fetched (repo id → unix seconds).
    pub last_fetched: std::collections::HashMap<u64, u64>,
    /// Paths recently used as clone/create destination.
    pub last_clone_dir: Option<PathBuf>,
    pub has_shown_welcome: bool,
}

pub struct Persistence {
    dir: PathBuf,
}

impl Persistence {
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn load_repositories(&self) -> RepositoriesFile {
        load_json(&self.dir.join("repositories.json"))
    }

    pub fn save_repositories(&self, f: &RepositoriesFile) {
        save_json(&self.dir.join("repositories.json"), f)
    }

    pub fn load_preferences(&self) -> Preferences {
        load_json(&self.dir.join("preferences.json"))
    }

    pub fn save_preferences(&self, p: &Preferences) {
        save_json(&self.dir.join("preferences.json"), p)
    }

    pub fn load_session(&self) -> SessionFile {
        load_json(&self.dir.join("session.json"))
    }

    pub fn save_session(&self, s: &SessionFile) {
        save_json(&self.dir.join("session.json"), s)
    }
}
