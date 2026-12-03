//! Watches the selected repository's working directory so the Changes list
//! updates when files change on disk (Desktop refreshes on window focus;
//! we also watch the file system).

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct RepoWatcher {
    _watcher: RecommendedWatcher,
    pub path: PathBuf,
    dirty: Arc<AtomicBool>,
}

fn is_relevant(path: &Path, git_dir: &Path) -> bool {
    if let Ok(rel) = path.strip_prefix(git_dir) {
        // Inside .git only HEAD, refs, index (not its lock) and operation
        // state files matter.
        let s = rel.to_string_lossy().replace('\\', "/");
        if s.ends_with(".lock") || s.starts_with("objects") || s.starts_with("logs") {
            return false;
        }
        return s == "HEAD"
            || s == "index"
            || s.starts_with("refs")
            || s == "MERGE_HEAD"
            || s == "CHERRY_PICK_HEAD"
            || s == "REVERT_HEAD"
            || s.starts_with("rebase-")
            || s == "FETCH_HEAD";
    }
    true
}

impl RepoWatcher {
    /// Start watching. `on_change` is called (from a background thread) the
    /// first time something changes after the last `take_dirty`.
    pub fn new(workdir: &Path, git_dir: &Path, on_change: Arc<dyn Fn() + Send + Sync>) -> notify::Result<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty2 = dirty.clone();
        let git_dir = git_dir.to_path_buf();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if matches!(event.kind, notify::EventKind::Access(_)) {
                    return;
                }
                if event.paths.iter().any(|p| is_relevant(p, &git_dir)) && !dirty2.swap(true, Ordering::SeqCst) {
                    on_change();
                }
            }
        })?;
        watcher.watch(workdir, RecursiveMode::Recursive)?;
        Ok(Self {
            _watcher: watcher,
            path: workdir.to_path_buf(),
            dirty,
        })
    }

    /// Returns whether something changed since the last call, resetting the flag.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::SeqCst)
    }

    /// Whether something changed since the last `take_dirty`, without
    /// resetting the flag.
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::SeqCst)
    }
}
