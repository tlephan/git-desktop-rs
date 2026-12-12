//! Watches the selected repository's working directory so the Changes list
//! updates when files change on disk (Desktop refreshes on window focus;
//! we also watch the file system).

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct RepoWatcher {
    _watcher: RecommendedWatcher,
    pub path: PathBuf,
    dirty: Arc<AtomicBool>,
}

/// What a changed path means for `git status`.
#[derive(Debug, PartialEq, Eq)]
enum Relevance {
    /// Cannot change the status (git internals, a lock file).
    Ignore,
    /// Inside the working directory: relevant unless it is in an ignored
    /// directory.
    WorkingTree(PathBuf),
    /// Relevant, and the ignore rules may have changed.
    IgnoreRules,
    Relevant,
}

fn classify(path: &Path, workdir: &Path, git_dir: &Path) -> Relevance {
    if let Ok(rel) = path.strip_prefix(git_dir) {
        // Inside .git only HEAD, refs, index (not its lock) and operation
        // state files matter.
        let s = rel.to_string_lossy().replace('\\', "/");
        if s.ends_with(".lock") || s.starts_with("objects") || s.starts_with("logs") {
            return Relevance::Ignore;
        }
        if s == "info/exclude" {
            return Relevance::IgnoreRules;
        }
        let relevant = s == "HEAD"
            || s == "index"
            || s.starts_with("refs")
            || s == "MERGE_HEAD"
            || s == "CHERRY_PICK_HEAD"
            || s == "REVERT_HEAD"
            || s.starts_with("rebase-")
            || s == "FETCH_HEAD";
        return if relevant { Relevance::Relevant } else { Relevance::Ignore };
    }
    if path.file_name().is_some_and(|n| n == ".gitignore") {
        return Relevance::IgnoreRules;
    }
    match path.strip_prefix(workdir) {
        Ok(rel) if !rel.as_os_str().is_empty() => Relevance::WorkingTree(rel.to_path_buf()),
        _ => Relevance::Relevant,
    }
}

/// Remembers which directories git ignores, so changes under build output
/// (`target/`, `node_modules/`, `bin/`, `obj/`) don't refresh the status.
/// A cargo or npm build writes thousands of files there; each burst used to
/// run a full `git status --untracked-files=all` every 1.2 seconds.
struct IgnoredDirs {
    workdir: PathBuf,
    /// Directory (relative, `/` separated) -> ignored with no tracked files.
    known: HashMap<String, bool>,
}

impl IgnoredDirs {
    /// Whether `rel` lies in (or is) an ignored directory. Directories are
    /// checked from the top down and each is asked about once, so a burst of
    /// events in `target/` costs one lookup.
    fn contains(&mut self, rel: &Path, is_dir: bool) -> bool {
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let dirs = if is_dir { parts.len() } else { parts.len().saturating_sub(1) };
        let mut prefix = String::new();
        for part in parts.iter().take(dirs) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            let ignored = match self.known.get(&prefix) {
                Some(v) => *v,
                None => {
                    if self.known.len() > 4096 {
                        self.known.clear();
                    }
                    let v = gd_git::misc::is_ignored_untracked_dir(&self.workdir, &prefix);
                    self.known.insert(prefix.clone(), v);
                    v
                }
            };
            if ignored {
                return true;
            }
        }
        false
    }
}

impl RepoWatcher {
    /// Start watching. `on_change` is called (from a background thread) the
    /// first time something changes after the last `take_dirty`.
    ///
    /// notify's callback only forwards the changed paths: deciding whether
    /// they matter can run git (`check-ignore`), and on Windows a git call
    /// made inside the callback never returns, which stopped the watcher
    /// after the first change in a subfolder. The paths are classified on a
    /// thread of our own, which ends when the watcher is dropped.
    pub fn new(workdir: &Path, git_dir: &Path, on_change: Arc<dyn Fn() + Send + Sync>) -> notify::Result<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty2 = dirty.clone();
        let git_dir = git_dir.to_path_buf();
        let root = workdir.to_path_buf();
        let (tx, rx) = crossbeam_channel::unbounded::<Vec<PathBuf>>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if !matches!(event.kind, notify::EventKind::Access(_)) {
                let _ = tx.send(event.paths);
            }
        })?;
        std::thread::Builder::new()
            .name("repo-watcher".into())
            .spawn(move || {
                let mut ignored = IgnoredDirs { workdir: root.clone(), known: HashMap::new() };
                for paths in rx {
                    let mut relevant = false;
                    for p in &paths {
                        match classify(p, &root, &git_dir) {
                            Relevance::Ignore => {}
                            Relevance::IgnoreRules => {
                                ignored.known.clear();
                                relevant = true;
                            }
                            Relevance::Relevant => relevant = true,
                            // Already marked: a refresh is pending anyway, so don't
                            // spend git calls on the rest of the burst.
                            Relevance::WorkingTree(_) if relevant || dirty2.load(Ordering::SeqCst) => relevant = true,
                            Relevance::WorkingTree(rel) => {
                                if !ignored.contains(&rel, p.is_dir()) {
                                    relevant = true;
                                }
                            }
                        }
                    }
                    if relevant && !dirty2.swap(true, Ordering::SeqCst) {
                        on_change();
                    }
                }
            })
            .map_err(notify::Error::io)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_paths() {
        let wd = Path::new("/r");
        let gd = Path::new("/r/.git");
        assert_eq!(classify(Path::new("/r/.git/objects/ab/cd"), wd, gd), Relevance::Ignore);
        assert_eq!(classify(Path::new("/r/.git/index.lock"), wd, gd), Relevance::Ignore);
        assert_eq!(classify(Path::new("/r/.git/index"), wd, gd), Relevance::Relevant);
        assert_eq!(classify(Path::new("/r/.git/info/exclude"), wd, gd), Relevance::IgnoreRules);
        assert_eq!(classify(Path::new("/r/sub/.gitignore"), wd, gd), Relevance::IgnoreRules);
        assert_eq!(classify(Path::new("/r/src/a.rs"), wd, gd), Relevance::WorkingTree(PathBuf::from("src/a.rs")));
    }
}
