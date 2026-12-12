//! The application store. Port of `lib/stores/app-store.ts`,
//! `git-store.ts`, `repositories-store.ts` and the action surface of
//! `ui/dispatcher/dispatcher.ts`.
//!
//! The store lives on the UI thread. Actions enqueue jobs on per-repository
//! worker threads; jobs return `Update` closures which are applied in
//! [`AppStore::process_updates`].

use crate::integrations::{self, FoundEditor, FoundShell};
use crate::persist::{data_dir, Persistence, RepositoriesFile, SessionFile};
use crate::repo_state::*;
use crate::updater::{self, UpdateInfo};
use crate::watcher::RepoWatcher;
use crate::worker::{spawn_detached, spawn_worker, Job, Queue, Update, Waker};
use crossbeam_channel::{unbounded, Receiver, Sender};
use gd_git::log::ChangesetData;
use gd_git::network::{NetworkOptions, PushOptions};
use gd_git::progress::ProgressSink;
use gd_git::status::StatusResult;
use gd_git::{Credentials, GitError, Repo, RepositoryType};
use gd_models::*;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Number of commits loaded per history page.
pub const COMMIT_BATCH_SIZE: usize = 100;

/// A network action that can be retried after the user provides credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryAction {
    Fetch,
    Pull,
    Push { force: bool },
    PushTags,
    Clone { url: String, path: PathBuf },
}

/// Something the UI must show to the user (modal popups requested by the
/// store). Port of the store-initiated `PopupType`s.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Error { title: String, message: String },
    /// A multi-commit operation hit conflicts; show the conflicts dialog.
    ConflictsFound { repo_id: u64 },
    /// Checkout failed because local changes would be overwritten.
    LocalChangesOverwritten { repo_id: u64, branch: Branch },
    /// The remote has commits we don't have.
    PushNeedsPull { repo_id: u64 },
    /// HTTPS authentication failed; ask for username/password. `host` is the
    /// remote's credential origin (`scheme://host[:port]`).
    AuthenticationRequired { repo_id: Option<u64>, host: String, retry: RetryAction },
    /// The folder the user tried to add isn't a git repository.
    NotARepository { path: PathBuf },
    /// The repository is owned by someone else.
    UnsafeRepository { path: String },
    /// A stash already exists for the branch being stashed.
    OverwriteStash { repo_id: u64 },
    /// `git worktree remove` failed; offer to force it. Port of
    /// `PopupType.DeleteWorktreeFailed`.
    DeleteWorktreeFailed { repo_id: u64, path: PathBuf, error: String, checkout: Option<DeferredCheckout> },
}

/// A checkout to run once the worktree holding its branch has been removed.
/// Port of `IDeferredCheckout`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeferredCheckout {
    pub branch: Branch,
    pub strategy: UncommittedChangesStrategy,
}

/// A short-lived informational message.
#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub created: Instant,
    pub is_error: bool,
}

/// Where the update check stands. Port of `UpdateStatus` in
/// `ui/lib/update-store.ts`, without the download and install states.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpdateStatus {
    #[default]
    NotChecked,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Failed(String),
}

/// A repository being cloned.
#[derive(Debug, Clone)]
pub struct CloningRepository {
    pub id: u64,
    pub url: String,
    pub path: PathBuf,
    pub progress: Option<Progress>,
}

/// Options for "Create a new repository".
#[derive(Debug, Clone, Default)]
pub struct CreateRepositoryOptions {
    pub name: String,
    pub parent_dir: PathBuf,
    pub description: String,
    pub readme: bool,
    pub gitignore_template: Option<String>,
    pub license: Option<String>,
}

pub struct AppStore {
    pub repositories: Vec<Repository>,
    next_repo_id: u64,
    pub selected_repository: Option<u64>,
    /// Repositories open as tabs, in tab order. The selected repository is
    /// always one of them; the others keep their state and worker queues, so
    /// operations started there carry on while another tab is shown.
    pub open_tabs: Vec<u64>,
    /// Pinned tabs, a subset of `open_tabs`. They always come first in
    /// `open_tabs` and can't be closed until they are unpinned.
    pub pinned_tabs: Vec<u64>,
    pub repo_states: HashMap<u64, RepositoryState>,
    pub preferences: Preferences,
    pub session: SessionFile,
    pub cloning: Vec<CloningRepository>,
    pub notices: VecDeque<Notice>,
    pub toasts: Vec<Toast>,
    pub editors: Vec<FoundEditor>,
    pub shells: Vec<FoundShell>,
    pub git_version: Option<String>,
    /// The startup check ran and `git --version` failed: git is not
    /// installed, not on PATH, or cannot run.
    pub git_missing: bool,
    pub global_identity: gd_git::config::Identity,
    pub update_status: UpdateStatus,
    /// Show the "update available" banner. Cleared when the user dismisses
    /// it or skips the release.
    pub show_update_banner: bool,
    /// When the last update check finished this session.
    last_update_check: Option<Instant>,
    /// Credentials entered by the user this session, keyed by origin
    /// (`scheme://host[:port]`, see `gd_git::askpass::credential_origin`).
    credentials: HashMap<String, Credentials>,
    persistence: Persistence,
    updates_tx: Sender<Update>,
    updates_rx: Receiver<Update>,
    workers: HashMap<(u64, Queue), Sender<Job>>,
    waker: Waker,
    watcher: Option<RepoWatcher>,
    last_watch_refresh: Instant,
    last_background_check: Instant,
    /// Bumped when a repository record starts pointing at another working
    /// directory (worktree switch, relocation); results of jobs started
    /// before that are dropped instead of overwriting the new state.
    generations: HashMap<u64, u64>,
    /// Finding git's version, editors, shells and the identity waits until
    /// the repository restored at startup has loaded, so its git processes
    /// don't compete with that load and with window creation.
    environment_pending: bool,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A unique key for a loaded diff: `<base>#<generation>`. The generation
/// changes on every load so caches keyed on it (syntax highlighting) never
/// show stale content.
fn diff_key(base: &str) -> String {
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!("{base}#{}", GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// Everything [`AppStore::full_refresh`] reads, gathered on a worker thread.
struct RefreshData {
    status: gd_git::Result<Option<StatusResult>>,
    branches: Vec<Branch>,
    tip: Tip,
    remotes: Vec<Remote>,
    remote: Option<Remote>,
    default_branch: Option<Branch>,
    recent: Vec<String>,
    tags: Vec<Tag>,
    stash: Option<StashEntry>,
    worktrees: Vec<Worktree>,
    uses_lfs: bool,
}

/// Each git command costs a process start (tens of ms on Windows), so they
/// all run side by side and the refresh takes as long as its slowest command
/// instead of their sum. Nothing waits on another command: HEAD is read apart
/// from the branch list, the remote HEAD comes from the branch listing, and
/// the stash list is filtered by branch afterwards.
fn gather_refresh(repo: &Repo, preferred: Option<&str>) -> RefreshData {
    fn join<T>(h: std::thread::ScopedJoinHandle<'_, T>) -> T {
        h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    }
    std::thread::scope(|sc| {
        let status = sc.spawn(|| gd_git::status::get_status(repo, true));
        let head = sc.spawn(|| gd_git::refs::read_head(repo));
        let remotes = sc.spawn(|| gd_git::refs::get_remotes(repo).unwrap_or_default());
        let recent = sc.spawn(|| gd_git::refs::get_recent_branches(repo, 5).unwrap_or_default());
        let tags = sc.spawn(|| gd_git::refs::get_all_tags(repo).unwrap_or_default());
        let worktrees = sc.spawn(|| gd_git::misc::list_worktrees(repo).unwrap_or_default());
        let stashes = sc.spawn(|| gd_git::stash::get_stashes(repo).map(|r| r.desktop_entries).unwrap_or_default());
        let (branches, symrefs) = gd_git::refs::get_branches_and_symrefs(repo, &[]).unwrap_or_default();
        let tip = join(head).map(|h| gd_git::refs::tip_from_head(h, &branches)).unwrap_or_default();
        let remotes = join(remotes);
        let remote = gd_git::refs::pick_remote(&remotes, &tip, preferred);
        let remote_name = remote.as_ref().map(|r| r.name.as_str()).unwrap_or("origin");
        let remote_head = format!("refs/remotes/{remote_name}/HEAD");
        let target = symrefs.iter().find(|(r, _)| *r == remote_head).map(|(_, t)| t.as_str());
        let default_branch = gd_git::refs::find_default_branch_from(repo, &branches, Some(remote_name), target);
        let stash = tip.branch().and_then(|b| join(stashes).into_iter().find(|e| e.branch_name == b.name));
        RefreshData {
            status: join(status),
            branches,
            tip,
            remotes,
            remote,
            default_branch,
            recent: join(recent),
            tags: join(tags),
            stash,
            worktrees: join(worktrees),
            uses_lfs: gd_git::misc::is_using_lfs(repo),
        }
    })
}

fn err_string(e: &gd_git::Error) -> String {
    e.to_string()
}

impl AppStore {
    /// Load persisted state. `waker` is called from background threads when
    /// updates are ready (it should request a UI repaint).
    pub fn new(waker: Waker) -> Self {
        let persistence = Persistence::new(data_dir());
        let repos: RepositoriesFile = persistence.load_repositories();
        let preferences = persistence.load_preferences();
        let session = persistence.load_session();
        let (updates_tx, updates_rx) = unbounded();
        let next_repo_id = repos.next_id.max(repos.repositories.iter().map(|r| r.id + 1).max().unwrap_or(1));
        let mut store = Self {
            repositories: repos.repositories,
            next_repo_id,
            selected_repository: None,
            open_tabs: Vec::new(),
            pinned_tabs: Vec::new(),
            repo_states: HashMap::new(),
            preferences,
            session,
            cloning: Vec::new(),
            notices: VecDeque::new(),
            toasts: Vec::new(),
            editors: Vec::new(),
            shells: Vec::new(),
            git_version: None,
            git_missing: false,
            global_identity: Default::default(),
            update_status: UpdateStatus::NotChecked,
            show_update_banner: false,
            last_update_check: None,
            credentials: HashMap::new(),
            persistence,
            updates_tx,
            updates_rx,
            workers: HashMap::new(),
            waker,
            watcher: None,
            last_watch_refresh: Instant::now(),
            last_background_check: Instant::now(),
            generations: HashMap::new(),
            environment_pending: true,
        };
        let mut tabs: Vec<u64> = Vec::new();
        for id in repos.tabs {
            if store.repositories.iter().any(|r| r.id == id) && !tabs.contains(&id) {
                tabs.push(id);
            }
        }
        // Pinned tabs first, keeping the saved order within each group.
        let pinned: Vec<u64> = repos.pinned.into_iter().filter(|id| tabs.contains(id)).fold(Vec::new(), |mut v, id| {
            if !v.contains(&id) {
                v.push(id);
            }
            v
        });
        tabs.sort_by_key(|id| !pinned.contains(id));
        store.open_tabs = tabs;
        store.pinned_tabs = pinned;
        let selected = repos.selected.filter(|id| store.repositories.iter().any(|r| r.id == *id)).or_else(|| store.repositories.first().map(|r| r.id));
        match selected {
            Some(id) => store.select_repository(id),
            None => store.start_deferred_environment(),
        }
        store
    }

    fn start_deferred_environment(&mut self) {
        if std::mem::take(&mut self.environment_pending) {
            self.detect_environment();
        }
    }

    pub fn data_dir(&self) -> &Path {
        self.persistence.dir()
    }

    // -----------------------------------------------------------------------
    // Plumbing
    // -----------------------------------------------------------------------

    fn worker(&mut self, repo_id: u64, queue: Queue) -> Sender<Job> {
        let tx = self.updates_tx.clone();
        let waker = self.waker.clone();
        self.workers
            .entry((repo_id, queue))
            .or_insert_with(|| spawn_worker(format!("repo-{repo_id}-{queue:?}"), tx, waker))
            .clone()
    }

    fn run(&mut self, repo_id: u64, queue: Queue, job: impl FnOnce() -> Update + Send + 'static) {
        let w = self.worker(repo_id, queue);
        let gen = self.generation(repo_id);
        let _ = w.send(Box::new(move || {
            // Catch panics here (not only in the worker) so the busy flags the
            // caller set before queueing the job are cleared; otherwise one
            // panic would leave the repository stuck "in progress" for the
            // rest of the session.
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                Ok(update) => Box::new(move |s: &mut AppStore| {
                    if s.generation(repo_id) == gen {
                        update(s);
                    }
                }) as Update,
                Err(panic) => {
                    let msg = panic
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "unknown panic".into());
                    log::error!("background job for repository {repo_id} panicked: {msg}");
                    Box::new(move |s: &mut AppStore| {
                        if s.generation(repo_id) == gen {
                            s.clear_busy_state(repo_id);
                        }
                        s.push_error("Unexpected error", &msg);
                    }) as Update
                }
            }
        }));
    }

    /// Reset every "in progress" flag of a repository after a background job
    /// died without running its own completion code.
    fn clear_busy_state(&mut self, repo_id: u64) {
        if let Some(st) = self.repo_states.get_mut(&repo_id) {
            st.operation = None;
            st.changes.is_committing = false;
            st.changes.diff_loading = false;
            st.status_refresh_pending = false;
            st.status_refresh_requested_again = false;
            st.history.loading = false;
            st.history.reload_requested = false;
            st.history.changeset_loading = false;
            st.history.diff_loading = false;
        }
    }

    fn generation(&self, repo_id: u64) -> u64 {
        self.generations.get(&repo_id).copied().unwrap_or(0)
    }

    /// The record now points at a different working directory: drop the old
    /// state, workers and in-flight results.
    fn reset_repository_state(&mut self, id: u64) {
        *self.generations.entry(id).or_insert(0) += 1;
        let section = self.repo_states.get(&id).map(|s| s.section).unwrap_or_default();
        let last_fetched = self.repo_states.get(&id).and_then(|s| s.last_fetched);
        self.repo_states.insert(
            id,
            RepositoryState {
                section,
                last_fetched,
                ..Default::default()
            },
        );
        for q in Queue::ALL {
            self.workers.remove(&(id, q));
        }
        if self.selected_repository == Some(id) {
            self.watcher = None;
        }
    }

    fn run_detached(&self, job: impl FnOnce() -> Update + Send + 'static) {
        spawn_detached(Box::new(job), self.updates_tx.clone(), self.waker.clone());
    }

    /// A progress sink for a repository operation.
    fn progress_sink(&self, repo_id: u64) -> Arc<ProgressSink> {
        let tx = self.updates_tx.clone();
        let waker = self.waker.clone();
        Arc::new(move |p: Progress| {
            let _ = tx.send(Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&repo_id) {
                    if let Some(op) = st.operation.as_mut() {
                        if p.value >= 0.0 {
                            op.progress = Some(p);
                        } else if let Some(existing) = op.progress.as_mut() {
                            existing.description = p.description;
                        } else {
                            op.progress = Some(Progress { value: 0.0, ..p });
                        }
                    }
                }
            }));
            waker();
        })
    }

    /// Apply pending background results. Call once per frame.
    pub fn process_updates(&mut self) -> bool {
        let mut any = false;
        while let Ok(update) = self.updates_rx.try_recv() {
            update(self);
            any = true;
        }
        self.toasts.retain(|t| t.created.elapsed() < Duration::from_secs(6));
        any
    }

    /// How long until `tick` or `process_updates` has time-based work to do:
    /// a debounced watcher refresh, the background-fetch check, or a toast
    /// expiring. Background results and new watcher events wake the UI
    /// through the waker, so the UI need not repaint any sooner when idle.
    pub fn next_tick_in(&self) -> Duration {
        let mut next = Duration::from_secs(60).saturating_sub(self.last_background_check.elapsed());
        if self.selected_repository.is_some() && self.watcher.as_ref().is_some_and(|w| w.is_dirty()) {
            next = next.min(Duration::from_millis(1200).saturating_sub(self.last_watch_refresh.elapsed()));
        }
        if let Some(created) = self.toasts.iter().map(|t| t.created).min() {
            next = next.min(Duration::from_secs(6).saturating_sub(created.elapsed()));
        }
        // `tick` compares with `>`: land just past the deadline, not on it.
        next + Duration::from_millis(10)
    }

    /// Periodic housekeeping: file watcher refreshes and background fetch.
    pub fn tick(&mut self) {
        // Fallback when the startup repository's load never reported back
        // (tab closed, repository replaced); the clock starts at creation.
        if self.environment_pending && self.last_background_check.elapsed() > Duration::from_secs(3) {
            self.start_deferred_environment();
        }
        if let (Some(w), Some(id)) = (&self.watcher, self.selected_repository) {
            if self.last_watch_refresh.elapsed() > Duration::from_millis(1200) && w.take_dirty() {
                self.last_watch_refresh = Instant::now();
                self.refresh_status(id);
            }
        }
        if self.last_background_check.elapsed() > Duration::from_secs(60) {
            self.last_background_check = Instant::now();
            // Opt-in: the first check comes about a minute after launch, so
            // it doesn't compete with loading the startup repository.
            let update_due = self.last_update_check.is_none_or(|t| t.elapsed() >= updater::CHECK_INTERVAL);
            if self.preferences.check_for_updates && !self.environment_pending && update_due && self.update_status != UpdateStatus::Checking {
                self.check_for_updates(false);
            }
            let interval = self.preferences.background_fetch_interval_minutes;
            // Every open tab is kept up to date, not only the one shown.
            let tabs = if interval > 0 { self.open_tabs.clone() } else { Vec::new() };
            for id in tabs {
                let due = self
                    .repo_states
                    .get(&id)
                    .map(|s| {
                        s.repo.is_some()
                            && !s.is_busy()
                            && !s.remotes.is_empty()
                            && s.last_fetched
                                .map(|t| t.elapsed().map(|e| e > Duration::from_secs(interval * 60)).unwrap_or(true))
                                .unwrap_or(true)
                    })
                    .unwrap_or(false);
                if due {
                    self.fetch(id, FetchType::BackgroundTask);
                }
            }
        }
    }

    pub fn push_error(&mut self, title: &str, message: &str) {
        self.notices.push_back(Notice::Error {
            title: title.into(),
            message: message.into(),
        });
    }

    pub fn toast(&mut self, message: impl Into<String>) {
        self.toasts.push(Toast {
            message: message.into(),
            created: Instant::now(),
            is_error: false,
        });
    }

    fn save_repositories(&self) {
        self.persistence.save_repositories(&RepositoriesFile {
            next_id: self.next_repo_id,
            repositories: self.repositories.clone(),
            selected: self.selected_repository,
            tabs: self.open_tabs.clone(),
            pinned: self.pinned_tabs.clone(),
        });
    }

    pub fn save_preferences(&self) {
        self.persistence.save_preferences(&self.preferences);
    }

    fn save_session(&self) {
        self.persistence.save_session(&self.session);
    }

    fn detect_environment(&mut self) {
        self.run_detached(|| {
            let version = gd_git::core::git_version().ok();
            let editors = integrations::find_editors();
            let shells = integrations::find_shells();
            let identity = gd_git::config::get_identity(None);
            Box::new(move |s: &mut AppStore| {
                s.git_missing = version.is_none();
                s.git_version = version;
                s.editors = editors;
                s.shells = shells;
                s.global_identity = identity;
            })
        });
    }

    pub fn refresh_global_identity(&mut self) {
        self.run_detached(|| {
            let identity = gd_git::config::get_identity(None);
            Box::new(move |s: &mut AppStore| s.global_identity = identity)
        });
    }

    // -----------------------------------------------------------------------
    // Accessors
    // -----------------------------------------------------------------------

    pub fn repository(&self, id: u64) -> Option<&Repository> {
        self.repositories.iter().find(|r| r.id == id)
    }

    pub fn selected(&self) -> Option<(&Repository, &RepositoryState)> {
        let id = self.selected_repository?;
        Some((self.repository(id)?, self.repo_states.get(&id)?))
    }

    pub fn state(&self, id: u64) -> Option<&RepositoryState> {
        self.repo_states.get(&id)
    }

    pub fn state_mut(&mut self, id: u64) -> Option<&mut RepositoryState> {
        self.repo_states.get_mut(&id)
    }

    fn handle(&self, id: u64) -> Option<Repo> {
        self.repo_states.get(&id).and_then(|s| s.repo.clone())
    }

    fn network_options(&self, id: u64) -> NetworkOptions {
        let host = self
            .repo_states
            .get(&id)
            .and_then(|s| s.remote.as_ref())
            .and_then(|r| gd_git::askpass::credential_origin(&r.url));
        NetworkOptions {
            credentials: host.and_then(|h| self.credentials.get(&h).cloned()),
            cancel: None,
        }
    }

    // -----------------------------------------------------------------------
    // Repositories
    // -----------------------------------------------------------------------

    /// Add one or more local repositories. Port of `addRepositories`.
    pub fn add_repositories(&mut self, paths: Vec<PathBuf>) {
        self.run_detached(move || {
            let mut results = Vec::new();
            for p in paths {
                let t = gd_git::get_repository_type(&p);
                results.push((p, t));
            }
            Box::new(move |s: &mut AppStore| {
                let mut last = None;
                for (path, t) in results {
                    match t {
                        Ok(RepositoryType::Regular { top_level }) => {
                            last = Some(s.add_repository_record(top_level));
                        }
                        Ok(RepositoryType::Unsafe { path }) => s.notices.push_back(Notice::UnsafeRepository { path }),
                        Ok(RepositoryType::Bare) => s.push_error("Cannot add repository", &format!("{} is a bare repository; bare repositories are not supported.", path.display())),
                        Ok(RepositoryType::Missing) => s.notices.push_back(Notice::NotARepository { path }),
                        Err(e) => s.push_error("Cannot add repository", &err_string(&e)),
                    }
                }
                if let Some(id) = last {
                    s.select_repository(id);
                }
            })
        });
    }

    /// Insert a repository record (or return the existing one with that path).
    pub fn add_repository_record(&mut self, path: PathBuf) -> u64 {
        let normalized = path.to_string_lossy().to_lowercase().replace('\\', "/");
        if let Some(existing) = self
            .repositories
            .iter()
            .find(|r| r.path.to_string_lossy().to_lowercase().replace('\\', "/").trim_end_matches('/') == normalized.trim_end_matches('/'))
        {
            return existing.id;
        }
        let id = self.next_repo_id;
        self.next_repo_id += 1;
        self.repositories.push(Repository::new(id, path));
        self.save_repositories();
        id
    }

    /// Remove a repository from the app, optionally moving it to the trash.
    pub fn remove_repository(&mut self, id: u64, move_to_trash: bool) {
        let path = self.repository(id).map(|r| r.path.clone());
        self.repositories.retain(|r| r.id != id);
        self.repo_states.remove(&id);
        for q in Queue::ALL {
            self.workers.remove(&(id, q));
        }
        let tab = self.open_tabs.iter().position(|t| *t == id);
        self.open_tabs.retain(|t| *t != id);
        self.pinned_tabs.retain(|t| *t != id);
        if self.selected_repository == Some(id) {
            self.selected_repository = None;
            self.watcher = None;
            let next = tab.and_then(|i| self.open_tabs.get(i.min(self.open_tabs.len().saturating_sub(1))).copied()).or_else(|| self.repositories.first().map(|r| r.id));
            if let Some(next) = next {
                self.select_repository(next);
            }
        }
        self.save_repositories();
        if move_to_trash {
            if let Some(p) = path {
                self.run_detached(move || {
                    let res = trash::delete(&p);
                    Box::new(move |s: &mut AppStore| {
                        if let Err(e) = res {
                            s.push_error("Could not move repository to trash", &e.to_string());
                        }
                    })
                });
            }
        }
    }

    pub fn set_repository_alias(&mut self, id: u64, alias: Option<String>) {
        if let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) {
            r.alias = alias.filter(|a| !a.trim().is_empty());
        }
        self.save_repositories();
    }

    pub fn set_repository_group(&mut self, id: u64, group: Option<String>) {
        if let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) {
            r.group = group.filter(|a| !a.trim().is_empty());
        }
        self.save_repositories();
    }

    /// Select a repository and start loading it.
    pub fn select_repository(&mut self, id: u64) {
        if self.repository(id).is_none() {
            return;
        }
        if !self.open_tabs.contains(&id) {
            // A new tab opens next to the current one, as in a browser, but
            // never among the pinned tabs.
            let at = self.selected_repository.and_then(|cur| self.open_tabs.iter().position(|t| *t == cur)).map(|i| i + 1).unwrap_or(self.open_tabs.len()).max(self.pinned_tabs.len());
            self.open_tabs.insert(at, id);
        }
        self.selected_repository = Some(id);
        if let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) {
            r.last_opened = Some(chrono::Utc::now().timestamp_millis());
        }
        self.save_repositories();
        let first_load = !self.repo_states.contains_key(&id);
        let st = self.repo_states.entry(id).or_default();
        if first_load {
            if let Some(ts) = self.session.last_fetched.get(&id) {
                st.last_fetched = Some(UNIX_EPOCH + Duration::from_secs(*ts));
            }
        }
        self.watcher = None;
        // Switching back to a loaded tab: its state is still current, so skip
        // resolving the repository again and reloading history. The refresh
        // still notices a deleted repository (status reports it missing) and
        // a moved HEAD (which reloads history).
        let loaded = !first_load && st.load_state == RepoLoadState::Ready && st.status_loaded;
        if let (true, Some(repo)) = (loaded, st.repo.clone()) {
            self.watcher = RepoWatcher::new(&repo.workdir, &repo.git_dir, self.waker.clone()).ok();
            self.full_refresh(id);
            return;
        }
        self.open_repository(id);
    }

    /// Close a repository's tab. The repository stays in the list. Closing the
    /// selected tab selects its right neighbour (or the left one at the end).
    /// An idle repository's loaded state is dropped to free memory; a busy
    /// one keeps it so the running operation can still report its result.
    /// A pinned tab is not closed; unpin it first.
    pub fn close_tab(&mut self, id: u64) {
        if self.is_tab_pinned(id) {
            return;
        }
        let Some(i) = self.open_tabs.iter().position(|t| *t == id) else { return };
        self.open_tabs.remove(i);
        if !self.repo_states.get(&id).is_some_and(|s| s.is_busy()) {
            self.repo_states.remove(&id);
            for q in Queue::ALL {
                self.workers.remove(&(id, q));
            }
        }
        if self.selected_repository == Some(id) {
            self.selected_repository = None;
            self.watcher = None;
            if let Some(next) = self.open_tabs.get(i.min(self.open_tabs.len().saturating_sub(1))).copied() {
                self.select_repository(next);
                return;
            }
        }
        self.save_repositories();
    }

    /// Close every tab except `id`'s and the pinned ones.
    pub fn close_other_tabs(&mut self, id: u64) {
        let others: Vec<u64> = self.open_tabs.iter().copied().filter(|t| *t != id).collect();
        for t in others {
            self.close_tab(t);
        }
        if self.selected_repository != Some(id) {
            self.select_repository(id);
        }
    }

    /// Select the next (`forward`) or previous tab, wrapping around.
    pub fn cycle_tab(&mut self, forward: bool) {
        let n = self.open_tabs.len();
        if n < 2 {
            return;
        }
        let cur = self.selected_repository.and_then(|c| self.open_tabs.iter().position(|t| *t == c)).unwrap_or(0);
        let next = if forward { (cur + 1) % n } else { (cur + n - 1) % n };
        self.select_repository(self.open_tabs[next]);
    }

    pub fn is_tab_pinned(&self, id: u64) -> bool {
        self.pinned_tabs.contains(&id)
    }

    /// Pin an open tab: it moves to the end of the pinned tabs at the left
    /// of the strip and loses its close button.
    pub fn pin_tab(&mut self, id: u64) {
        if self.is_tab_pinned(id) || !self.open_tabs.contains(&id) {
            return;
        }
        self.open_tabs.retain(|t| *t != id);
        self.open_tabs.insert(self.pinned_tabs.len(), id);
        self.pinned_tabs.push(id);
        self.save_repositories();
    }

    /// Unpin a tab: it moves to the first place after the pinned tabs.
    pub fn unpin_tab(&mut self, id: u64) {
        if !self.is_tab_pinned(id) {
            return;
        }
        self.pinned_tabs.retain(|t| *t != id);
        self.open_tabs.retain(|t| *t != id);
        self.open_tabs.insert(self.pinned_tabs.len(), id);
        self.save_repositories();
    }

    /// The place `move_tab(from, to)` would put the tab: a pinned tab stays
    /// among the pinned ones, an unpinned tab stays after them.
    pub fn tab_move_target(&self, from: usize, to: usize) -> usize {
        let pinned = self.pinned_tabs.len();
        if from < pinned {
            to.min(pinned - 1)
        } else {
            to.max(pinned).min(self.open_tabs.len().saturating_sub(1))
        }
    }

    /// Move the tab at `from` to position `to` (drag to reorder). Pinned and
    /// unpinned tabs stay in their own groups.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.open_tabs.len() {
            return;
        }
        let to = self.tab_move_target(from, to);
        if from == to {
            return;
        }
        let id = self.open_tabs.remove(from);
        self.open_tabs.insert(to.min(self.open_tabs.len()), id);
        self.pinned_tabs = self.open_tabs[..self.pinned_tabs.len()].to_vec();
        self.save_repositories();
    }

    /// Resolve the repository on disk and do a full refresh.
    fn open_repository(&mut self, id: u64) {
        let Some(path) = self.repository(id).map(|r| r.path.clone()) else { return };
        let preferred = self.repository(id).and_then(|r| r.workflow_preferences.preferred_remote.clone());
        self.run(id, Queue::Read, move || {
            let (t, opened) = match gd_git::repo::open_repository(&path) {
                Ok((t, repo)) => (Ok(t), repo.map(Ok)),
                Err(e) => (Err(e), None),
            };
            // Load the repository in this same job rather than from the
            // update: at startup the update only runs on the first frame,
            // after the window and GL context exist, so this lets git work
            // overlap window creation.
            let loaded = match &opened {
                Some(Ok(repo)) => Some(std::thread::scope(|sc| {
                    let history = sc.spawn(|| gd_git::log::get_commits(repo, Some("HEAD"), Some(COMMIT_BATCH_SIZE), Some(0), &[]));
                    let data = gather_refresh(repo, preferred.as_deref());
                    (data, history.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                })),
                _ => None,
            };
            Box::new(move |s: &mut AppStore| {
                let missing = !matches!(t, Ok(RepositoryType::Regular { .. }));
                if let Some(r) = s.repositories.iter_mut().find(|r| r.id == id) {
                    if r.missing != missing {
                        r.missing = missing;
                        s.save_repositories();
                    }
                }
                let Some(st) = s.repo_states.get_mut(&id) else { return };
                match (t, opened) {
                    (Ok(RepositoryType::Regular { .. }), Some(Ok(repo))) => {
                        st.repo = Some(repo.clone());
                        st.load_state = RepoLoadState::Ready;
                        if s.selected_repository == Some(id) {
                            let waker = s.waker.clone();
                            s.watcher = RepoWatcher::new(&repo.workdir, &repo.git_dir, waker).ok();
                        }
                        let history_busy = st.history.loading;
                        match loaded {
                            Some((data, history)) => {
                                s.apply_refresh(id, data);
                                // A load already in flight delivers its own page.
                                if !history_busy {
                                    s.apply_history_page(id, false, history);
                                }
                            }
                            None => {
                                s.full_refresh(id);
                                s.load_history(id, false);
                            }
                        }
                    }
                    (Ok(RepositoryType::Unsafe { path }), _) => st.load_state = RepoLoadState::Unsafe(path),
                    (Ok(RepositoryType::Missing | RepositoryType::Bare), _) => st.load_state = RepoLoadState::Missing,
                    (_, Some(Err(e))) | (Err(e), _) => st.load_state = RepoLoadState::Error(err_string(&e)),
                    _ => st.load_state = RepoLoadState::Missing,
                }
                s.start_deferred_environment();
            })
        });
    }

    /// Re-check a missing repository (e.g. after the user restored it).
    pub fn retry_open_repository(&mut self, id: u64) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.load_state = RepoLoadState::Loading;
        }
        self.open_repository(id);
    }

    /// Point a missing repository at a new location.
    pub fn relocate_repository(&mut self, id: u64, new_path: PathBuf) {
        if let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) {
            r.path = new_path;
            r.missing = false;
        }
        self.save_repositories();
        self.reset_repository_state(id);
        self.select_repository(id);
    }

    // -----------------------------------------------------------------------
    // Worktrees. Port of the worktree parts of `app-store.ts`: a repository
    // record points at one worktree at a time and switching changes its path.
    // -----------------------------------------------------------------------

    pub fn refresh_worktrees(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Read, move || {
            let worktrees = gd_git::misc::list_worktrees(&repo);
            Box::new(move |s: &mut AppStore| {
                if let (Ok(w), Some(st)) = (worktrees, s.repo_states.get_mut(&id)) {
                    st.worktrees = w;
                }
            })
        })
    }

    /// The worktree the repository currently points at.
    pub fn current_worktree(&self, id: u64) -> Option<&Worktree> {
        let st = self.repo_states.get(&id)?;
        let workdir = &st.repo.as_ref()?.workdir;
        st.worktrees.iter().find(|w| w.is_at(workdir))
    }

    fn main_worktree_path(&self, id: u64) -> Option<PathBuf> {
        let from_list = self.repo_states.get(&id).and_then(|s| s.worktrees.iter().find(|w| w.is_main)).map(|w| PathBuf::from(&w.path));
        from_list.or_else(|| self.repository(id).and_then(|r| r.main_worktree_path.clone()))
    }

    /// Point the repository at another of its worktrees. If another
    /// repository record already has that path, select it instead. Port of
    /// `_switchWorktree`.
    pub fn switch_worktree(&mut self, id: u64, path: PathBuf) {
        if let Some(other) = self.repositories.iter().find(|r| r.id != id && paths_equal(&r.path, &path)).map(|r| r.id) {
            self.select_repository(other);
            return;
        }
        let main = self.main_worktree_path(id);
        let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) else { return };
        if paths_equal(&r.path, &path) {
            return;
        }
        if main.is_some() {
            r.main_worktree_path = main;
        }
        r.path = path;
        r.missing = false;
        self.save_repositories();
        self.reset_repository_state(id);
        self.select_repository(id);
    }

    /// Create a worktree and switch to it. `commitish` checks out an existing
    /// branch or commit; `new_branch` creates a branch (`-b`). Port of
    /// `_addWorktreeAndSwitch`.
    pub fn add_worktree(&mut self, id: u64, path: PathBuf, commitish: Option<String>, new_branch: Option<String>) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::add_worktree(&repo, &path, commitish.as_deref(), new_branch.as_deref()).and_then(|_| gd_git::misc::list_worktrees(&repo));
            Box::new(move |s: &mut AppStore| match res {
                Ok(worktrees) => {
                    let created = worktrees.iter().find(|w| w.is_at(&path)).map(|w| PathBuf::from(&w.path));
                    if let Some(st) = s.repo_states.get_mut(&id) {
                        st.worktrees = worktrees;
                    }
                    match created {
                        Some(p) => s.switch_worktree(id, p),
                        None => s.push_error("Could not add worktree", "Failed to find the newly created worktree."),
                    }
                }
                Err(e) => s.push_error("Could not add worktree", &err_string(&e)),
            })
        });
    }

    /// Remove a linked worktree. Deleting the current worktree switches to
    /// the main worktree first. A worktree whose folder is gone is pruned.
    /// `checkout` runs once the worktree is gone (its branch was held by it).
    /// Port of `_deleteWorktree`.
    pub fn delete_worktree(&mut self, id: u64, path: PathBuf, force: bool, checkout: Option<DeferredCheckout>) {
        let Some(main) = self.main_worktree_path(id) else {
            self.push_error("Could not delete worktree", "Could not find the main worktree.");
            return;
        };
        if paths_equal(&main, &path) {
            self.push_error("Could not delete worktree", "The main worktree cannot be deleted.");
            return;
        }
        let is_current = self.handle(id).map(|r| paths_equal(&r.workdir, &path)).unwrap_or(false);
        if is_current {
            self.switch_worktree(id, main.clone());
        }
        let main_repo = Repo::assume(&main);
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::remove_worktree(&main_repo, &path, force);
            Box::new(move |s: &mut AppStore| match res {
                Ok(()) => {
                    s.toast(format!("Deleted worktree {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                    s.refresh_worktrees(id);
                    if let Some(c) = checkout {
                        s.checkout_branch(id, c.branch, c.strategy);
                    }
                }
                Err(e) => s.notices.push_back(Notice::DeleteWorktreeFailed {
                    repo_id: id,
                    path,
                    error: err_string(&e),
                    checkout,
                }),
            })
        });
    }

    /// Rename a linked worktree (moves its folder). Port of `_moveWorktree`.
    pub fn rename_worktree(&mut self, id: u64, path: PathBuf, new_name: String) {
        let Some(main) = self.main_worktree_path(id) else { return };
        let Some(parent) = path.parent() else { return };
        let new_path = parent.join(new_name.trim());
        let is_current = self.handle(id).map(|r| paths_equal(&r.workdir, &path)).unwrap_or(false);
        if is_current {
            if self.repo_states.get(&id).map(|s| s.is_busy()).unwrap_or(false) {
                self.push_error("Could not rename worktree", "The worktree cannot be renamed while an operation is in progress. Please try again once it has finished.");
                return;
            }
            // The file watcher holds the folder open; Windows refuses to
            // rename it until it's released.
            self.watcher = None;
        }
        let main_repo = Repo::assume(&main);
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::move_worktree(&main_repo, &path, &new_path);
            Box::new(move |s: &mut AppStore| {
                match res {
                    Ok(()) if is_current => s.switch_worktree(id, new_path),
                    Ok(()) => s.refresh_worktrees(id),
                    Err(e) => {
                        s.push_error("Could not rename worktree", &err_string(&e));
                        if is_current {
                            s.select_repository(id);
                        }
                    }
                }
            })
        });
    }

    pub fn trust_repository(&mut self, path: String) {
        self.run_detached(move || {
            let res = gd_git::repo::add_safe_directory(&path);
            Box::new(move |s: &mut AppStore| match res {
                Ok(()) => {
                    if let Some(id) = s.selected_repository {
                        s.retry_open_repository(id);
                    }
                }
                Err(e) => s.push_error("Could not trust repository", &err_string(&e)),
            })
        });
    }

    /// Create a new repository. Port of `CreateRepository.createRepository`.
    pub fn create_repository(&mut self, opts: CreateRepositoryOptions) {
        let data_dir = self.data_dir().to_path_buf();
        let fullname = self.global_identity.name.clone().unwrap_or_default();
        self.run_detached(move || {
            let result = (|| -> Result<PathBuf, String> {
                let path = opts.parent_dir.join(&opts.name);
                if path.exists() && std::fs::read_dir(&path).map(|mut d| d.next().is_some()).unwrap_or(false) && gd_git::repo::is_git_repository(&path) {
                    return Err(format!("{} is already a git repository.", path.display()));
                }
                let default_branch = gd_git::config::get_default_branch();
                gd_git::misc::init(&path, &default_branch).map_err(|e| e.to_string())?;
                let mut wrote_any = false;
                if opts.readme {
                    let mut readme = format!("# {}\n", opts.name);
                    if !opts.description.trim().is_empty() {
                        readme.push_str(&format!("\n{}\n", opts.description.trim()));
                    }
                    std::fs::write(path.join("README.md"), readme).map_err(|e| e.to_string())?;
                    wrote_any = true;
                }
                if let Some(t) = &opts.gitignore_template {
                    if let Some(text) = crate::templates::gitignore_template_text(&data_dir, t) {
                        std::fs::write(path.join(".gitignore"), text).map_err(|e| e.to_string())?;
                        wrote_any = true;
                    }
                }
                if let Some(l) = &opts.license {
                    if let Some(text) = crate::templates::license_text(l, &fullname) {
                        std::fs::write(path.join("LICENSE"), text).map_err(|e| e.to_string())?;
                        wrote_any = true;
                    }
                }
                if !path.join(".gitattributes").exists() {
                    std::fs::write(path.join(".gitattributes"), crate::templates::DEFAULT_GITATTRIBUTES).map_err(|e| e.to_string())?;
                    wrote_any = true;
                }
                if wrote_any {
                    let repo = Repo::open(&path).map_err(|e| e.to_string())?;
                    gd_git::misc::create_initial_commit(&repo, "Initial commit").map_err(|e| e.to_string())?;
                }
                Ok(gd_git::repo::strip_verbatim(std::fs::canonicalize(&path).unwrap_or(path)))
            })();
            Box::new(move |s: &mut AppStore| match result {
                Ok(path) => {
                    let id = s.add_repository_record(path);
                    s.select_repository(id);
                }
                Err(e) => s.push_error("Failed to create repository", &e),
            })
        });
    }

    /// Clone a repository by URL. Port of `CloningRepositoriesStore.clone`.
    pub fn clone_repository(&mut self, url: String, path: PathBuf) {
        // Unique per clone, even while others are in flight or after one
        // finished (a length-based id could repeat and merge two entries).
        // Kept far above repository ids.
        static NEXT_CLONE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 40);
        let clone_id = NEXT_CLONE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.cloning.push(CloningRepository {
            id: clone_id,
            url: url.clone(),
            path: path.clone(),
            progress: None,
        });
        self.session.last_clone_dir = path.parent().map(|p| p.to_path_buf());
        self.save_session();
        let host = gd_git::askpass::credential_origin(&url);
        let opts = NetworkOptions {
            credentials: host.as_ref().and_then(|h| self.credentials.get(h).cloned()),
            cancel: None,
        };
        let tx = self.updates_tx.clone();
        let waker = self.waker.clone();
        let sink: Arc<ProgressSink> = Arc::new(move |p: Progress| {
            let _ = tx.send(Box::new(move |s: &mut AppStore| {
                if let Some(c) = s.cloning.iter_mut().find(|c| c.id == clone_id) {
                    if p.value >= 0.0 {
                        c.progress = Some(p);
                    }
                }
            }));
            waker();
        });
        self.run_detached(move || {
            let res = gd_git::network::clone(&url, &path, &Default::default(), Some(&*sink), &opts);
            Box::new(move |s: &mut AppStore| {
                s.cloning.retain(|c| c.id != clone_id);
                match res {
                    Ok(()) => {
                        let id = s.add_repository_record(path);
                        s.select_repository(id);
                        s.session.last_fetched.insert(id, now_secs());
                        s.save_session();
                    }
                    Err(e) => {
                        if matches!(e.kind(), Some(GitError::HTTPSAuthenticationFailed)) {
                            s.notices.push_back(Notice::AuthenticationRequired {
                                repo_id: None,
                                host: host.unwrap_or_default(),
                                retry: RetryAction::Clone { url, path },
                            });
                        } else {
                            s.push_error("Clone failed", &err_string(&e));
                        }
                    }
                }
            })
        });
    }

    /// Store credentials for an origin (`scheme://host[:port]`) and retry the
    /// failed action.
    pub fn provide_credentials(&mut self, repo_id: Option<u64>, host: String, creds: Credentials, retry: RetryAction) {
        self.credentials.insert(host, creds);
        match (retry, repo_id) {
            (RetryAction::Clone { url, path }, _) => self.clone_repository(url, path),
            (RetryAction::Fetch, Some(id)) => self.fetch(id, FetchType::UserInitiatedTask),
            (RetryAction::Pull, Some(id)) => self.pull(id),
            (RetryAction::Push { force }, Some(id)) => self.push(id, force),
            (RetryAction::PushTags, Some(id)) => self.push_tags(id),
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Refreshing
    // -----------------------------------------------------------------------

    /// Refresh status, branches, remotes, tip, stash, tags. Port of
    /// `_refreshRepository`.
    pub fn full_refresh(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.status_refresh_pending = true;
        }
        let preferred = self.repository(id).and_then(|r| r.workflow_preferences.preferred_remote.clone());
        self.run(id, Queue::Read, move || {
            let data = gather_refresh(&repo, preferred.as_deref());
            Box::new(move |s: &mut AppStore| s.apply_refresh(id, data))
        });
    }

    fn apply_refresh(&mut self, id: u64, data: RefreshData) {
        let RefreshData { status, branches, tip, remotes, remote, default_branch, recent, tags, stash, worktrees, uses_lfs } = data;
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.default_branch = default_branch;
            st.branches = branches;
            st.tip = tip;
            st.remotes = remotes;
            st.remote = remote;
            st.recent_branches = recent;
            st.tags = tags;
            st.worktrees = worktrees;
            st.uses_lfs = uses_lfs;
            let stash_changed = st.changes.stash_entry.as_ref().map(|e| &e.stash_sha) != stash.as_ref().map(|e| &e.stash_sha);
            st.changes.stash_entry = stash;
            if stash_changed {
                st.changes.stash_files.clear();
                if st.changes.selection == ChangesSelection::Stash {
                    st.changes.selection = ChangesSelection::WorkingDirectory;
                }
            }
        }
        self.apply_status(id, status);
    }

    /// Refresh only `git status` (coalesced).
    pub fn refresh_status(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        if st.status_refresh_pending {
            st.status_refresh_requested_again = true;
            return;
        }
        st.status_refresh_pending = true;
        self.run(id, Queue::Read, move || {
            let status = gd_git::status::get_status(&repo, true);
            Box::new(move |s: &mut AppStore| s.apply_status(id, status))
        });
    }

    fn apply_status(&mut self, id: u64, status: gd_git::Result<Option<StatusResult>>) {
        let mut reload_diff = None;
        let mut again = false;
        let mut head_moved = false;
        let mut tip_moved = false;
        {
            let Some(st) = self.repo_states.get_mut(&id) else { return };
            st.status_refresh_pending = false;
            again = std::mem::take(&mut st.status_refresh_requested_again) || again;
            match status {
                Ok(Some(status)) => {
                    st.status_loaded = true;
                    // HEAD now points somewhere else than the stored tip (e.g.
                    // `git checkout` in a terminal): patching the SHA would
                    // pair the old branch name with the new commit, so reload
                    // branches/tip/history instead.
                    head_moved = match &st.tip {
                        Tip::Valid { branch } => status.current_branch.as_deref() != Some(branch.name.as_str()),
                        Tip::Detached { current_sha } => status.current_branch.is_some() || status.current_tip.as_deref() != Some(current_sha.as_str()),
                        Tip::Unborn { .. } => status.current_tip.is_some(),
                        Tip::Unknown => false,
                    };
                    // Fast-path tip info from status headers.
                    if let Tip::Valid { branch } = &mut st.tip {
                        if let Some(sha) = &status.current_tip {
                            if !head_moved && branch.tip_sha != *sha {
                                tip_moved = !branch.tip_sha.is_empty();
                                branch.tip_sha = sha.clone();
                            }
                        }
                    }
                    st.ahead_behind = status.branch_ahead_behind;
                    st.upstream = status.current_upstream_branch.clone();

                    // Preserve the user's include/exclude selection.
                    // Indexed by id: a linear lookup per file made each
                    // refresh O(n²) on the UI thread for large change sets.
                    let old = std::mem::take(&mut st.changes.working_directory);
                    let mut previous: HashMap<String, DiffSelection> = old.files.into_iter().map(|f| (f.id().to_string(), f.selection)).collect();
                    let mut files = status.working_directory.files;
                    for f in files.iter_mut() {
                        if let Some(selection) = previous.remove(f.id()) {
                            f.selection = selection;
                        }
                    }
                    st.changes.working_directory = WorkingDirectoryStatus::from_files(files);

                    // Conflict state.
                    st.changes.conflict_state = if let Some(rs) = status.rebase_internal_state {
                        Some(ConflictState::Rebase {
                            target_branch: rs.target_branch,
                            original_branch_tip: rs.original_branch_tip,
                            base_branch_tip: rs.base_branch_tip,
                        })
                    } else if status.merge_head_found {
                        Some(ConflictState::Merge {
                            current_branch: status.current_branch.clone().unwrap_or_default(),
                            current_tip: status.current_tip.clone().unwrap_or_default(),
                            their_branch: st.repo.as_ref().and_then(gd_git::multi::get_merge_their_branch),
                        })
                    } else if status.is_cherry_picking_head_found {
                        Some(ConflictState::CherryPick {
                            target_branch: status.current_branch.clone(),
                        })
                    } else if status.is_reverting_head_found {
                        Some(ConflictState::Revert)
                    } else {
                        None
                    };
                    if st.changes.conflict_state.is_none() {
                        st.changes.manual_resolutions.clear();
                    }

                    // Drop selections of files that no longer exist.
                    let wd = &st.changes.working_directory;
                    let ids: std::collections::HashSet<&str> = wd.files.iter().map(|f| f.id()).collect();
                    st.changes.selected_file_ids.retain(|fid| ids.contains(fid.as_str()));
                    if st.changes.selected_file_ids.is_empty() {
                        if let Some(first) = wd.files.first() {
                            st.changes.selected_file_ids.push(first.id().to_string());
                        }
                    }
                    if st.changes.selection == ChangesSelection::WorkingDirectory {
                        reload_diff = st.changes.selected_file().cloned();
                        if reload_diff.is_none() {
                            st.changes.diff = None;
                        }
                    }
                }
                Ok(None) => {
                    st.load_state = RepoLoadState::Missing;
                }
                Err(e) => {
                    log::error!("status failed: {e}");
                }
            }
        }
        if let Some(file) = reload_diff {
            self.load_working_diff(id, file);
        }
        if head_moved {
            if let Some(st) = self.repo_states.get_mut(&id) {
                st.history.compare = None;
                st.history.compare_request += 1;
            }
            self.full_refresh(id);
            self.load_history(id, false);
        } else {
            if tip_moved {
                // A commit, reset or pull made outside the app.
                self.load_history(id, false);
            }
            if again {
                self.refresh_status(id);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Changes
    // -----------------------------------------------------------------------

    pub fn set_section(&mut self, id: u64, section: RepositorySection) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.section = section;
        }
        if section == RepositorySection::History {
            let needs = self.repo_states.get(&id).map(|s| s.history.commits.is_empty() && !s.history.loading).unwrap_or(false);
            if needs {
                self.load_history(id, false);
            }
        }
    }

    /// Select files in the changes list; loads the diff for a single selection.
    pub fn select_changed_files(&mut self, id: u64, ids: Vec<String>) {
        let file = {
            let Some(st) = self.repo_states.get_mut(&id) else { return };
            st.changes.selection = ChangesSelection::WorkingDirectory;
            st.changes.selected_file_ids = ids;
            st.changes.selected_file().cloned()
        };
        match file {
            Some(f) => self.load_working_diff(id, f),
            None => {
                if let Some(st) = self.repo_states.get_mut(&id) {
                    st.changes.diff = None;
                }
            }
        }
    }

    fn load_working_diff(&mut self, id: u64, file: WorkingDirectoryFileChange) {
        let Some(repo) = self.handle(id) else { return };
        let hide_ws = self.preferences.hide_whitespace_in_changes_diff;
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.diff_loading = true;
        }
        self.run(id, Queue::Read, move || {
            let res = gd_git::diff::get_working_directory_diff(&repo, &file, hide_ws);
            Box::new(move |s: &mut AppStore| {
                let Some(st) = s.repo_states.get_mut(&id) else { return };
                st.changes.diff_loading = false;
                if st.changes.selected_file_ids.first().map(|x| x.as_str()) != Some(file.id()) {
                    return; // stale
                }
                match res {
                    Ok(diff) => {
                        // Make sure the selection knows which lines are selectable.
                        if let Some(text) = diff.as_text() {
                            let selectable = text.selectable_lines();
                            if let Some(idx) = st.changes.working_directory.find_file_index_by_id(file.id()) {
                                let f = &mut st.changes.working_directory.files[idx];
                                f.selection = f.selection.with_selectable_lines(selectable);
                            }
                        }
                        st.changes.diff = Some(LoadedDiff {
                            key: diff_key(file.id()),
                            diff: Arc::new(diff),
                        });
                    }
                    Err(e) => {
                        st.changes.diff = None;
                        log::error!("diff failed: {e}");
                    }
                }
            })
        });
    }

    /// Include/exclude a file from the next commit.
    pub fn set_file_included(&mut self, id: u64, file_id: &str, include: bool) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            if let Some(idx) = st.changes.working_directory.find_file_index_by_id(file_id) {
                let f = &mut st.changes.working_directory.files[idx];
                *f = f.with_include_all(include);
                st.changes.working_directory.refresh_include_all();
            }
        }
    }

    pub fn set_all_included(&mut self, id: u64, include: bool) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.working_directory = st.changes.working_directory.with_include_all_files(include);
        }
    }

    /// Update the line selection of a file (partial commits).
    pub fn set_file_selection(&mut self, id: u64, file_id: &str, selection: DiffSelection) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            if let Some(idx) = st.changes.working_directory.find_file_index_by_id(file_id) {
                st.changes.working_directory.files[idx].selection = selection;
                st.changes.working_directory.refresh_include_all();
            }
        }
    }

    pub fn set_commit_message(&mut self, id: u64, summary: String, description: String) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.commit_summary = summary;
            st.changes.commit_description = description;
        }
    }

    /// Discard changes to files (moving their contents to the trash).
    pub fn discard_changes(&mut self, id: u64, files: Vec<WorkingDirectoryFileChange>) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::stage::discard_changes(&repo, &files, true);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to discard changes", &err_string(&e));
                }
                s.refresh_status(id);
            })
        });
    }

    /// Discard the selected lines of a file.
    pub fn discard_lines(&mut self, id: u64, path: String, diff: TextDiff, selection: DiffSelection) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::stage::discard_changes_from_selection(&repo, &path, &diff, &selection);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to discard changes", &err_string(&e));
                }
                s.refresh_status(id);
            })
        });
    }

    pub fn ignore_path(&mut self, id: u64, path: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::ignore_path(&repo, &path);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to update .gitignore", &err_string(&e));
                }
                s.refresh_status(id);
            })
        });
    }

    pub fn ignore_extension(&mut self, id: u64, ext: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::ignore_extension(&repo, &ext);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to update .gitignore", &err_string(&e));
                }
                s.refresh_status(id);
            })
        });
    }

    /// Create a commit from the included changes. Port of `_commitIncludedChanges`.
    pub fn commit(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let sign_off = self.preferences.sign_off_commits;
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        if st.changes.is_committing {
            return;
        }
        let files = st.changes.included_files();
        let amend = st.changes.amend;
        let trailers: Vec<Trailer> = if st.changes.show_co_authors {
            st.changes
                .co_authors
                .iter()
                .map(|a| Trailer {
                    token: "Co-authored-by".into(),
                    value: a.to_string(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let context = CommitContext {
            summary: st.changes.commit_summary.clone(),
            description: Some(st.changes.commit_description.clone()),
            amend,
            trailers,
        };
        if context.summary.trim().is_empty() {
            return;
        }
        let in_merge = matches!(st.changes.conflict_state, Some(ConflictState::Merge { .. }));
        let resolutions = st.changes.manual_resolutions.clone();
        st.changes.is_committing = true;
        let message = format_commit_message(&context);
        self.run(id, Queue::Write, move || {
            let res = if in_merge {
                gd_git::stage::create_merge_commit(&repo, &files, &resolutions)
            } else {
                gd_git::stage::create_commit(
                    &repo,
                    &message,
                    &files,
                    &gd_git::stage::CommitOptions {
                        amend,
                        sign_off,
                        allow_empty: amend && files.is_empty(),
                        ..Default::default()
                    },
                )
            };
            let commit = res.as_ref().ok().and_then(|_| gd_git::log::get_commit(&repo, "HEAD").ok().flatten());
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.is_committing = false;
                    match &res {
                        Ok(_) => {
                            st.changes.commit_summary.clear();
                            st.changes.commit_description.clear();
                            st.changes.amend = false;
                            st.changes.co_authors.clear();
                            st.changes.show_co_authors = false;
                            st.last_commit_undoable = commit;
                        }
                        Err(_) => {}
                    }
                }
                if let Err(e) = res {
                    s.push_error("Commit failed", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Start amending the last commit: load its message into the commit box.
    pub fn start_amend(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Read, move || {
            let commit = gd_git::log::get_commit(&repo, "HEAD");
            Box::new(move |s: &mut AppStore| {
                if let (Some(st), Ok(Some(c))) = (s.repo_states.get_mut(&id), commit) {
                    st.changes.amend = true;
                    st.changes.commit_summary = c.summary.clone();
                    st.changes.commit_description = c.body_no_co_authors.clone();
                    st.changes.co_authors = c.co_authors.clone();
                    st.changes.show_co_authors = !c.co_authors.is_empty();
                    st.section = RepositorySection::Changes;
                }
            })
        });
    }

    pub fn cancel_amend(&mut self, id: u64) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.amend = false;
            st.changes.commit_summary.clear();
            st.changes.commit_description.clear();
        }
    }

    /// Undo the most recent commit, restoring its message. Port of `_undoCommit`.
    pub fn undo_commit(&mut self, id: u64, commit: Commit) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::undo_commit(&repo, &commit);
            Box::new(move |s: &mut AppStore| {
                match res {
                    Ok(()) => {
                        if let Some(st) = s.repo_states.get_mut(&id) {
                            st.changes.commit_summary = commit.summary.clone();
                            st.changes.commit_description = commit.body_no_co_authors.clone();
                            st.changes.co_authors = commit.co_authors.clone();
                            st.changes.show_co_authors = !commit.co_authors.is_empty();
                            st.last_commit_undoable = None;
                            st.section = RepositorySection::Changes;
                        }
                    }
                    Err(e) => s.push_error("Failed to undo commit", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    // -----------------------------------------------------------------------
    // Conflicts
    // -----------------------------------------------------------------------

    pub fn set_manual_resolution(&mut self, id: u64, path: String, resolution: Option<ManualConflictResolution>) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            match resolution {
                Some(r) => {
                    st.changes.manual_resolutions.insert(path, r);
                }
                None => {
                    st.changes.manual_resolutions.remove(&path);
                }
            }
        }
    }

    /// Complete the in-progress merge/rebase/cherry-pick/revert after the
    /// user resolved all conflicts.
    pub fn continue_conflicted_operation(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        let Some(conflict) = st.changes.conflict_state.clone() else { return };
        let files = st.changes.working_directory.files.clone();
        let resolutions = st.changes.manual_resolutions.clone();
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Generic);
        self.run(id, Queue::Write, move || {
            // Apply manual resolutions first.
            let mut res: gd_git::Result<OperationResult> = Ok(OperationResult::CompletedWithoutError);
            for (path, r) in &resolutions {
                if let Some(f) = files.iter().find(|f| f.path() == path) {
                    if let Err(e) = gd_git::stage::stage_manual_conflict_resolution(&repo, f, *r) {
                        res = Err(e);
                    }
                }
            }
            let others: Vec<WorkingDirectoryFileChange> = files.iter().filter(|f| !resolutions.contains_key(f.path())).cloned().collect();
            if res.is_ok() {
                res = match &conflict {
                    ConflictState::Merge { .. } => gd_git::stage::create_merge_commit(&repo, &others, &HashMap::new()).map(|_| OperationResult::CompletedWithoutError),
                    ConflictState::Rebase { .. } => gd_git::multi::continue_rebase(&repo, &others, Some(&*sink)),
                    ConflictState::CherryPick { .. } => gd_git::multi::continue_cherry_pick(&repo, &others),
                    ConflictState::Revert => gd_git::stage::stage_files(&repo, &others).and_then(|_| {
                        gd_git::git_with(
                            ["revert", "--continue"],
                            &repo.workdir,
                            "continueRevert",
                            gd_git::GitOptions {
                                env: vec![("GIT_EDITOR".into(), ":".into())],
                                ..Default::default()
                            },
                        )
                        .map(|_| OperationResult::CompletedWithoutError)
                    }),
                };
            }
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(OperationResult::OutstandingFilesNotStaged) => s.push_error("Unresolved conflicts", "There are still unresolved conflicts in the working directory."),
                    Ok(_) => s.toast(format!("Successfully completed {}", conflict.kind_label())),
                    Err(e) => s.push_error(&format!("Failed to continue {}", conflict.kind_label()), &err_string(&e)),
                }
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.manual_resolutions.clear();
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    pub fn abort_conflicted_operation(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(conflict) = self.repo_states.get(&id).and_then(|s| s.changes.conflict_state.clone()) else { return };
        self.run(id, Queue::Write, move || {
            let res = match conflict {
                ConflictState::Merge { .. } => gd_git::multi::abort_merge(&repo),
                ConflictState::Rebase { .. } => gd_git::multi::abort_rebase(&repo),
                ConflictState::CherryPick { .. } => gd_git::multi::abort_cherry_pick(&repo),
                ConflictState::Revert => gd_git::multi::abort_revert(&repo),
            };
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to abort", &err_string(&e));
                }
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.manual_resolutions.clear();
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    // -----------------------------------------------------------------------
    // Stash
    // -----------------------------------------------------------------------

    /// Stash all changes on the current branch. Port of
    /// `_stashAllChanges`.
    pub fn stash_changes(&mut self, id: u64, overwrite_existing: bool) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        let Some(branch) = st.current_branch().map(|b| b.name.clone()) else {
            self.push_error("Cannot stash", "You must be on a branch to stash changes.");
            return;
        };
        if st.changes.stash_entry.is_some() && !overwrite_existing {
            self.notices.push_back(Notice::OverwriteStash { repo_id: id });
            return;
        }
        let existing = st.changes.stash_entry.as_ref().map(|e| e.stash_sha.clone());
        let untracked: Vec<WorkingDirectoryFileChange> = st.changes.working_directory.files.iter().filter(|f| f.status().kind == AppFileStatusKind::Untracked).cloned().collect();
        self.run(id, Queue::Write, move || {
            // Create the new entry first and drop the previous one only once
            // that succeeded, so a failed stash never loses the old entry.
            // (`drop_stash_entry` finds the entry by SHA, so the index shift
            // from the new entry doesn't matter.)
            let res = (|| -> gd_git::Result<bool> {
                let created = gd_git::stash::create_desktop_stash_entry(&repo, &branch, &untracked)?;
                if let (true, Some(sha)) = (created, existing) {
                    gd_git::stash::drop_stash_entry(&repo, &sha)?;
                }
                Ok(created)
            })();
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to stash changes", &err_string(&e));
                }
                s.full_refresh(id);
            })
        });
    }

    /// Restore the stash for the current branch.
    pub fn pop_stash(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(sha) = self.repo_states.get(&id).and_then(|s| s.changes.stash_entry.as_ref()).map(|e| e.stash_sha.clone()) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::stash::pop_stash_entry(&repo, &sha);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to restore stash", &err_string(&e));
                }
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.selection = ChangesSelection::WorkingDirectory;
                }
                s.full_refresh(id);
            })
        });
    }

    pub fn drop_stash(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(sha) = self.repo_states.get(&id).and_then(|s| s.changes.stash_entry.as_ref()).map(|e| e.stash_sha.clone()) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::stash::drop_stash_entry(&repo, &sha);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to discard stash", &err_string(&e));
                }
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.selection = ChangesSelection::WorkingDirectory;
                }
                s.full_refresh(id);
            })
        });
    }

    /// Show the stash for the current branch in the changes view.
    pub fn view_stash(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(sha) = self.repo_states.get(&id).and_then(|s| s.changes.stash_entry.as_ref()).map(|e| e.stash_sha.clone()) else { return };
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.selection = ChangesSelection::Stash;
            st.changes.diff = None;
        }
        self.run(id, Queue::Read, move || {
            let files = gd_git::stash::get_stashed_files(&repo, &sha);
            Box::new(move |s: &mut AppStore| {
                let first = {
                    let Some(st) = s.repo_states.get_mut(&id) else { return };
                    match files {
                        Ok(f) => st.changes.stash_files = f,
                        Err(e) => log::error!("stash files: {e}"),
                    }
                    st.changes.stash_files.first().cloned()
                };
                if let Some(f) = first {
                    s.select_stash_file(id, f);
                }
            })
        });
    }

    pub fn select_stash_file(&mut self, id: u64, file: CommittedFileChange) {
        let Some(repo) = self.handle(id) else { return };
        let key = format!("stash:{}:{}", file.commitish, file.path());
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.changes.selected_stash_file = Some(file.path().to_string());
            st.changes.diff_loading = true;
        }
        self.run(id, Queue::Read, move || {
            let res = gd_git::diff::get_commit_diff(&repo, &file, &file.commitish, false);
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.changes.diff_loading = false;
                    if st.changes.selection == ChangesSelection::Stash {
                        st.changes.diff = res.ok().map(|diff| LoadedDiff { key: diff_key(&key), diff: Arc::new(diff) });
                    }
                }
            })
        });
    }

    pub fn hide_stash(&mut self, id: u64) {
        let file = {
            let Some(st) = self.repo_states.get_mut(&id) else { return };
            st.changes.selection = ChangesSelection::WorkingDirectory;
            st.changes.diff = None;
            st.changes.selected_file().cloned()
        };
        if let Some(f) = file {
            self.load_working_diff(id, f);
        }
    }

    // -----------------------------------------------------------------------
    // History
    // -----------------------------------------------------------------------

    /// Load the history of HEAD (first page, or the next page).
    pub fn load_history(&mut self, id: u64, more: bool) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        if st.history.loading {
            // Don't drop a reload (e.g. after a commit or checkout) just
            // because a page is loading: run it once that load finishes.
            if !more {
                st.history.reload_requested = true;
            }
            return;
        }
        st.history.loading = true;
        let skip = if more { st.history.commits.len() } else { 0 };
        self.run(id, Queue::History, move || {
            let res = gd_git::log::get_commits(&repo, Some("HEAD"), Some(COMMIT_BATCH_SIZE), Some(skip), &[]);
            Box::new(move |s: &mut AppStore| s.apply_history_page(id, more, res))
        });
    }

    fn apply_history_page(&mut self, id: u64, more: bool, res: gd_git::Result<Vec<Commit>>) {
        let mut select_first = None;
        let mut reload = false;
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.history.loading = false;
            reload = std::mem::take(&mut st.history.reload_requested);
            match res {
                // A next page computed against the old HEAD; the
                // pending reload replaces the list anyway.
                Ok(_) if more && reload => {}
                Ok(commits) => {
                    st.history.has_more = commits.len() == COMMIT_BATCH_SIZE;
                    if more {
                        st.history.commits.extend(commits);
                    } else {
                        st.history.commits = commits;
                        // Keep the selection if those commits still exist.
                        let still = st.history.selected_shas.iter().all(|sha| st.history.commits.iter().any(|c| &c.sha == sha));
                        if st.history.selected_shas.is_empty() || !still {
                            select_first = st.history.commits.first().map(|c| c.sha.clone());
                        }
                    }
                }
                Err(e) => log::error!("history: {e}"),
            }
        }
        if let Some(sha) = select_first {
            self.select_commits(id, vec![sha]);
        }
        if reload {
            self.load_history(id, false);
        }
    }

    /// Select one or more (contiguous) commits; loads their changed files.
    pub fn select_commits(&mut self, id: u64, shas: Vec<String>) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        st.history.selected_shas = shas.clone();
        st.history.changeset = None;
        st.history.changeset_loading = true;
        st.history.diff = None;
        if shas.is_empty() {
            st.history.changeset_loading = false;
            return;
        }
        // Determine oldest/newest by position in the list.
        // Positions must come from one list (search results or the loaded
        // history), since they index into it.
        let span_in = |list: &[Commit]| -> Option<(String, String)> {
            let positions: Option<Vec<usize>> = shas.iter().map(|sha| list.iter().position(|c| &c.sha == sha)).collect();
            let positions = positions?;
            let min = *positions.iter().min()?;
            let max = *positions.iter().max()?;
            Some((list[min].sha.clone(), list[max].sha.clone()))
        };
        let (newest, oldest) = if shas.len() == 1 {
            (shas[0].clone(), shas[0].clone())
        } else {
            st.history
                .search_results
                .as_deref()
                .and_then(span_in)
                .or_else(|| span_in(&st.history.commits))
                .unwrap_or_else(|| (shas[0].clone(), shas[shas.len() - 1].clone()))
        };
        let multiple = shas.len() > 1;
        self.run(id, Queue::History, move || {
            let res = if multiple {
                gd_git::log::get_commit_range_changed_files(&repo, &oldest, &newest)
            } else {
                gd_git::log::get_changed_files(&repo, &newest)
            };
            Box::new(move |s: &mut AppStore| {
                let first = {
                    let Some(st) = s.repo_states.get_mut(&id) else { return };
                    if st.history.selected_shas != shas {
                        return;
                    }
                    st.history.changeset_loading = false;
                    match res {
                        Ok(cs) => st.history.changeset = Some(Arc::new(cs)),
                        Err(e) => {
                            log::error!("changed files: {e}");
                            st.history.changeset = Some(Arc::new(ChangesetData::default()));
                        }
                    }
                    let keep = st.history.selected_file.clone().filter(|p| st.history.changeset.as_ref().map(|c| c.files.iter().any(|f| f.path() == p)).unwrap_or(false));
                    keep.or_else(|| st.history.changeset.as_ref().and_then(|c| c.files.first()).map(|f| f.path().to_string()))
                };
                if let Some(path) = first {
                    s.select_history_file(id, path);
                }
            })
        });
    }

    /// Select a file in the selected commit(s) and load its diff.
    pub fn select_history_file(&mut self, id: u64, path: String) {
        let Some(repo) = self.handle(id) else { return };
        let hide_ws = self.preferences.hide_whitespace_in_history_diff;
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        st.history.selected_file = Some(path.clone());
        let Some(file) = st.history.changeset.as_ref().and_then(|c| c.files.iter().find(|f| f.path() == path)).cloned() else { return };
        let shas = st.history.selected_shas.clone();
        st.history.diff_loading = true;
        let key = format!("{}:{}", shas.join(","), path);
        self.run(id, Queue::History, move || {
            let res = if shas.len() > 1 {
                let newest = &shas[0];
                let oldest = &shas[shas.len() - 1];
                gd_git::diff::get_commit_range_diff(&repo, &file, oldest, newest, hide_ws)
            } else {
                gd_git::diff::get_commit_diff(&repo, &file, &file.commitish, hide_ws)
            };
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id) {
                    if st.history.selected_file.as_deref() != Some(path.as_str()) {
                        return;
                    }
                    st.history.diff_loading = false;
                    match res {
                        Ok(diff) => st.history.diff = Some(LoadedDiff { key: diff_key(&key), diff: Arc::new(diff) }),
                        Err(e) => {
                            log::error!("commit diff: {e}");
                            st.history.diff = None;
                        }
                    }
                }
            })
        });
    }

    /// Search commits by message, author or SHA.
    pub fn search_history(&mut self, id: u64, query: String) {
        let Some(repo) = self.handle(id) else { return };
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.history.filter_text = query.clone();
            if query.trim().is_empty() {
                st.history.search_results = None;
                return;
            }
        }
        self.run(id, Queue::Read, move || {
            let res = gd_git::log::search_commits(&repo, query.trim(), 200);
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id) {
                    if st.history.filter_text == query {
                        st.history.search_results = res.ok();
                    }
                }
            })
        });
    }

    /// Compare the current branch with another (Desktop's compare view).
    pub fn compare_with_branch(&mut self, id: u64, branch: Option<Branch>) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get_mut(&id) else { return };
        st.history.compare_request += 1;
        let request = st.history.compare_request;
        let Some(branch) = branch else {
            st.history.compare = None;
            return;
        };
        self.run(id, Queue::Read, move || {
            let ahead = gd_git::log::get_commits(&repo, Some(&format!("{}..HEAD", branch.name)), Some(250), None, &[]).unwrap_or_default();
            let behind = gd_git::log::get_commits(&repo, Some(&format!("HEAD..{}", branch.name)), Some(250), None, &[]).unwrap_or_default();
            let preview = gd_git::multi::determine_merge_ability(&repo, "HEAD", &branch.name).unwrap_or(MergeTreeResult::Invalid);
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id).filter(|st| st.history.compare_request == request) {
                    st.history.compare = Some(CompareState {
                        branch,
                        show_behind: !behind.is_empty() && ahead.is_empty(),
                        ahead,
                        behind,
                        merge_preview: preview,
                    });
                }
            })
        });
    }

    /// Revert a commit. Port of `_revertCommit`.
    pub fn revert_commit(&mut self, id: u64, commit: Commit) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::revert_commit(&repo, &commit);
            Box::new(move |s: &mut AppStore| {
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(_) => s.toast(format!("Reverted \"{}\"", commit.summary)),
                    Err(e) => s.push_error("Revert failed", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Reset the current branch to a commit, keeping changes in the working
    /// directory.
    pub fn reset_to_commit(&mut self, id: u64, sha: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::stage::reset(&repo, gd_git::stage::ResetMode::Mixed, &sha);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Reset failed", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    pub fn checkout_commit(&mut self, id: u64, sha: String) {
        let Some(repo) = self.handle(id) else { return };
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Checkout);
        self.run(id, Queue::Write, move || {
            let res = gd_git::refs::checkout_commit(&repo, &sha, Some(&*sink));
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                if let Err(e) = res {
                    s.push_error("Checkout failed", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Cherry-pick commits onto a target branch. Port of `_cherryPick`.
    pub fn cherry_pick(&mut self, id: u64, commits: Vec<CommitOneLine>, target: Branch) {
        let Some(repo) = self.handle(id) else { return };
        let sink = self.progress_sink(id);
        let current = self.repo_states.get(&id).and_then(|s| s.current_branch().cloned());
        self.begin_operation(id, ProgressKind::CherryPick);
        self.run(id, Queue::Write, move || {
            let res = (|| {
                if current.as_ref().map(|c| c.name != target.name).unwrap_or(true) {
                    gd_git::refs::checkout_branch(&repo, &target, Some(&*sink))?;
                }
                // Apply oldest first.
                let mut ordered = commits.clone();
                ordered.reverse();
                gd_git::multi::cherry_pick(&repo, &ordered, Some(&*sink))
            })();
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(_) => s.toast(format!("Cherry-picked {} commit{} to {}", commits.len(), if commits.len() == 1 { "" } else { "s" }, target.name)),
                    Err(e) => s.push_error("Cherry-pick failed", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Squash commits. `commits` are the selected commits (newest first);
    /// they are squashed onto the oldest one.
    pub fn squash_commits(&mut self, id: u64, commits: Vec<Commit>, message: String) {
        let Some(repo) = self.handle(id) else { return };
        if commits.len() < 2 {
            return;
        }
        let sink = self.progress_sink(id);
        let onto = commits.last().unwrap().clone();
        let to_squash: Vec<CommitOneLine> = commits[..commits.len() - 1].iter().map(|c| c.one_line()).collect();
        let last_retained = onto.parent_shas.first().cloned();
        self.begin_operation(id, ProgressKind::Squash);
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::squash(&repo, &to_squash, &onto.one_line(), last_retained.as_deref(), &message, Some(&*sink));
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(OperationResult::CompletedWithoutError) => s.toast(format!("Squashed {} commits", to_squash.len() + 1)),
                    Ok(other) => s.push_error("Squash failed", &format!("{other:?}")),
                    Err(e) => s.push_error("Squash failed", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Move a commit one position up (newer) or down (older) in history.
    pub fn reorder_commit(&mut self, id: u64, commit: Commit, up: bool) {
        let Some(st) = self.repo_states.get(&id) else { return };
        let list = &st.history.commits;
        let Some(pos) = list.iter().position(|c| c.sha == commit.sha) else { return };
        // History is newest first; todo lists are oldest first.
        let before = if up {
            if pos == 0 {
                return;
            }
            if pos >= 2 {
                Some(list[pos - 2].clone())
            } else {
                None
            }
        } else {
            match list.get(pos + 1) {
                Some(below) => Some(below.clone()),
                None => return,
            }
        };
        self.reorder_commits(id, vec![commit], before);
    }

    /// Move `to_move` so they are placed just before (older than) `before`,
    /// or at the top of history when `before` is `None`. Port of `_reorderCommits`.
    pub fn reorder_commits(&mut self, id: u64, to_move: Vec<Commit>, before: Option<Commit>) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        if to_move.is_empty() {
            return;
        }
        let list = &st.history.commits;
        // The oldest commit that gets rewritten determines the rebase base.
        let oldest = to_move
            .iter()
            .chain(before.iter())
            .filter_map(|c| list.iter().position(|x| x.sha == c.sha).map(|p| (p, c)))
            .max_by_key(|(p, _)| *p)
            .map(|(_, c)| c.clone());
        let Some(oldest) = oldest else { return };
        if oldest.parent_shas.len() > 1 || to_move.iter().any(|c| c.is_merge_commit) {
            self.push_error("Cannot reorder", "Reordering commits across a merge commit is not supported.");
            return;
        }
        let last_retained = oldest.parent_shas.first().cloned();
        let moving: Vec<CommitOneLine> = to_move.iter().map(|c| c.one_line()).collect();
        let before = before.map(|c| c.one_line());
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Reorder);
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::reorder(&repo, &moving, before.as_ref(), last_retained.as_deref(), Some(&*sink));
            Box::new(move |s: &mut AppStore| s.after_reorder(id, res))
        });
    }

    fn after_reorder(&mut self, id: u64, res: gd_git::Result<OperationResult>) {
        self.end_operation(id);
        match res {
            Ok(OperationResult::ConflictsEncountered) => self.notices.push_back(Notice::ConflictsFound { repo_id: id }),
            Ok(OperationResult::CompletedWithoutError) => self.toast("Reordered commits"),
            Ok(other) => self.push_error("Reorder failed", &format!("{other:?}")),
            Err(e) => self.push_error("Reorder failed", &err_string(&e)),
        }
        self.full_refresh(id);
        self.load_history(id, false);
    }

    // -----------------------------------------------------------------------
    // Branches
    // -----------------------------------------------------------------------

    fn begin_operation(&mut self, id: u64, kind: ProgressKind) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.operation = Some(OperationInProgress { kind, progress: None });
        }
    }

    fn end_operation(&mut self, id: u64) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.operation = None;
        }
    }

    /// Check out a branch. Port of `_checkoutBranch`.
    pub fn checkout_branch(&mut self, id: u64, branch: Branch, strategy: UncommittedChangesStrategy) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        let current = st.current_branch().map(|b| b.name.clone());
        if current.as_deref() == Some(branch.name.as_str()) {
            return;
        }
        // A remote branch whose local counterpart already exists: check out the local one.
        let branch = if branch.branch_type == BranchType::Remote {
            st.local_branches().find(|b| b.upstream.as_deref() == Some(branch.name.as_str())).cloned().unwrap_or(branch)
        } else {
            branch
        };
        let untracked: Vec<WorkingDirectoryFileChange> = st.changes.working_directory.files.iter().filter(|f| f.status().kind == AppFileStatusKind::Untracked).cloned().collect();
        let has_changes = !st.changes.working_directory.files.is_empty();
        let existing_stash = st.changes.stash_entry.as_ref().map(|e| e.stash_sha.clone());
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Checkout);
        self.run(id, Queue::Write, move || {
            let res = (|| {
                if strategy == UncommittedChangesStrategy::StashOnCurrentBranch && has_changes {
                    if let Some(cur) = &current {
                        // New entry first; drop the old one only on success.
                        let created = gd_git::stash::create_desktop_stash_entry(&repo, cur, &untracked)?;
                        if let (true, Some(sha)) = (created, existing_stash) {
                            gd_git::stash::drop_stash_entry(&repo, &sha)?;
                        }
                    }
                }
                gd_git::refs::checkout_branch(&repo, &branch, Some(&*sink))
            })();
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                if let Err(e) = res {
                    if e.kind() == Some(GitError::LocalChangesOverwritten) {
                        s.notices.push_back(Notice::LocalChangesOverwritten { repo_id: id, branch });
                    } else {
                        s.push_error("Checkout failed", &err_string(&e));
                    }
                }
                if let Some(st) = s.repo_states.get_mut(&id) {
                    st.history.compare = None;
                    st.history.compare_request += 1;
                    st.last_commit_undoable = None;
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Create a branch and check it out. Port of `_createBranch`.
    pub fn create_branch(&mut self, id: u64, name: String, start_point: Option<String>, checkout: bool) {
        let Some(repo) = self.handle(id) else { return };
        let no_track = start_point.as_deref().map(|s| s.contains('/')).unwrap_or(false);
        self.run(id, Queue::Write, move || {
            let res = (|| {
                gd_git::refs::create_branch(&repo, &name, start_point.as_deref(), no_track)?;
                if checkout {
                    let b = Branch::new(name.clone(), None, String::new(), BranchType::Local, format!("refs/heads/{name}"));
                    gd_git::refs::checkout_branch(&repo, &b, None)?;
                }
                Ok::<(), gd_git::Error>(())
            })();
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to create branch", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    pub fn rename_branch(&mut self, id: u64, branch: Branch, new_name: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::refs::rename_branch(&repo, &branch, &new_name, false);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to rename branch", &err_string(&e));
                }
                s.full_refresh(id);
            })
        });
    }

    /// Delete a branch, optionally also on its remote. Port of `_deleteBranch`.
    pub fn delete_branch(&mut self, id: u64, branch: Branch, include_remote: bool) {
        let Some(repo) = self.handle(id) else { return };
        let opts = self.network_options(id);
        let default = self.repo_states.get(&id).and_then(|s| s.default_branch.clone());
        let is_current = self.repo_states.get(&id).and_then(|s| s.current_branch()).map(|b| b.name == branch.name).unwrap_or(false);
        self.run(id, Queue::Write, move || {
            let res = (|| {
                if is_current {
                    // Switch to the default branch first.
                    let target = default.filter(|d| d.name != branch.name).ok_or_else(|| gd_git::Error::Other("Cannot delete the current branch without a default branch to switch to.".into()))?;
                    gd_git::refs::checkout_branch(&repo, &target, None)?;
                }
                match branch.branch_type {
                    BranchType::Local => {
                        gd_git::refs::delete_local_branch(&repo, &branch.name)?;
                        if include_remote {
                            if let (Some(remote), Some(up)) = (branch.upstream_remote_name(), branch.upstream_without_remote()) {
                                gd_git::refs::delete_remote_branch(&repo, remote, up, opts.credentials.clone())?;
                            }
                        }
                    }
                    BranchType::Remote => {
                        if let Some(remote) = branch.remote_name() {
                            gd_git::refs::delete_remote_branch(&repo, remote, branch.name_without_remote(), opts.credentials.clone())?;
                        }
                    }
                }
                Ok::<(), gd_git::Error>(())
            })();
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to delete branch", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Merge a branch into the current branch. Port of `_mergeBranch`.
    pub fn merge_branch(&mut self, id: u64, branch: String, squash: bool) {
        let Some(repo) = self.handle(id) else { return };
        let current = self.repo_states.get(&id).and_then(|s| s.current_branch()).map(|b| b.name.clone()).unwrap_or_default();
        self.begin_operation(id, ProgressKind::Merge);
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::merge(&repo, &branch, squash);
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(OperationResult::AlreadyUpToDate) => s.toast(format!("{current} is already up to date with {branch}")),
                    Ok(_) => s.toast(format!("Successfully {} {branch} into {current}", if squash { "squashed and merged" } else { "merged" })),
                    Err(e) => s.push_error("Merge failed", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Rebase the current branch onto `base`. Port of `_rebase`.
    pub fn rebase_onto(&mut self, id: u64, base: String) {
        let Some(repo) = self.handle(id) else { return };
        let Some(current) = self.repo_states.get(&id).and_then(|s| s.current_branch()).map(|b| b.name.clone()) else { return };
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Rebase);
        self.run(id, Queue::Write, move || {
            let res = gd_git::multi::rebase(&repo, &base, &current, Some(&*sink));
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(OperationResult::ConflictsEncountered) => s.notices.push_back(Notice::ConflictsFound { repo_id: id }),
                    Ok(OperationResult::CompletedWithoutError) => s.toast(format!("Successfully rebased {current} onto {base}")),
                    Ok(other) => s.push_error("Rebase failed", &format!("{other:?}")),
                    Err(e) => s.push_error("Rebase failed", &err_string(&e)),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Compute merge-ability and ahead/behind counts against `branch` for
    /// the merge and rebase dialogs.
    pub fn preview_branch(&mut self, id: u64, branch: String) {
        let Some(repo) = self.handle(id) else { return };
        if let Some(st) = self.repo_states.get_mut(&id) {
            if st.branch_preview.as_ref().map(|p| p.branch == branch).unwrap_or(false) {
                return;
            }
            st.branch_preview = Some(BranchPreview {
                branch: branch.clone(),
                merge: MergeTreeResult::Loading,
                commits_in_branch: 0,
                commits_in_head: 0,
            });
        }
        self.run(id, Queue::Read, move || {
            let merge = gd_git::multi::determine_merge_ability(&repo, "HEAD", &branch).unwrap_or(MergeTreeResult::Invalid);
            let in_branch = gd_git::log::get_commit_count(&repo, &format!("HEAD..{branch}")).unwrap_or(0);
            let in_head = gd_git::log::get_commit_count(&repo, &format!("{branch}..HEAD")).unwrap_or(0);
            Box::new(move |s: &mut AppStore| {
                if let Some(st) = s.repo_states.get_mut(&id) {
                    if st.branch_preview.as_ref().map(|p| p.branch == branch).unwrap_or(false) {
                        st.branch_preview = Some(BranchPreview {
                            branch,
                            merge,
                            commits_in_branch: in_branch,
                            commits_in_head: in_head,
                        });
                    }
                }
            })
        });
    }

    pub fn clear_branch_preview(&mut self, id: u64) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.branch_preview = None;
        }
    }

    // -----------------------------------------------------------------------
    // Tags
    // -----------------------------------------------------------------------

    pub fn create_tag(&mut self, id: u64, name: String, sha: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::refs::create_tag(&repo, &name, &sha);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to create tag", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    pub fn delete_tag(&mut self, id: u64, name: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::refs::delete_tag(&repo, &name);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to delete tag", &err_string(&e));
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    // -----------------------------------------------------------------------
    // Network
    // -----------------------------------------------------------------------

    fn handle_network_error(&mut self, id: u64, e: gd_git::Error, retry: RetryAction, background: bool) {
        if matches!(e.kind(), Some(GitError::HTTPSAuthenticationFailed)) && !background {
            let host = self.repo_states.get(&id).and_then(|s| s.remote.as_ref()).and_then(|r| gd_git::askpass::credential_origin(&r.url)).unwrap_or_default();
            self.notices.push_back(Notice::AuthenticationRequired { repo_id: Some(id), host, retry });
            return;
        }
        if matches!(e.kind(), Some(GitError::PushNotFastForward)) {
            self.notices.push_back(Notice::PushNeedsPull { repo_id: id });
            return;
        }
        if background {
            log::warn!("background network operation failed: {e}");
            return;
        }
        let title = match retry {
            RetryAction::Fetch => "Fetch failed",
            RetryAction::Pull => "Pull failed",
            RetryAction::Push { .. } => "Push failed",
            RetryAction::PushTags => "Pushing tags failed",
            RetryAction::Clone { .. } => "Clone failed",
        };
        self.push_error(title, &err_string(&e));
    }

    /// Fetch the current remote. Port of `_fetch`.
    pub fn fetch(&mut self, id: u64, fetch_type: FetchType) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        if st.is_busy() {
            return;
        }
        let Some(remote) = st.remote.clone() else { return };
        let background = fetch_type == FetchType::BackgroundTask;
        let opts = self.network_options(id);
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Fetch);
        self.run(id, Queue::Write, move || {
            let res = gd_git::network::fetch(&repo, &remote.name, Some(&*sink), &opts);
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(()) => s.mark_fetched(id),
                    Err(e) => s.handle_network_error(id, e, RetryAction::Fetch, background),
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    fn mark_fetched(&mut self, id: u64) {
        if let Some(st) = self.repo_states.get_mut(&id) {
            st.last_fetched = Some(SystemTime::now());
        }
        self.session.last_fetched.insert(id, now_secs());
        self.save_session();
    }

    /// Pull from the upstream. Port of `_pull`.
    pub fn pull(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        if st.is_busy() {
            return;
        }
        let Some(remote) = st.remote.clone() else { return };
        let opts = self.network_options(id);
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Pull);
        self.run(id, Queue::Write, move || {
            let res = gd_git::network::pull(&repo, &remote.name, Some(&*sink), &opts);
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(()) => s.mark_fetched(id),
                    Err(e) => {
                        if matches!(e.kind(), Some(GitError::MergeConflicts | GitError::RebaseConflicts)) {
                            s.notices.push_back(Notice::ConflictsFound { repo_id: id });
                        } else {
                            s.handle_network_error(id, e, RetryAction::Pull, false);
                        }
                    }
                }
                s.full_refresh(id);
                s.load_history(id, false);
            })
        });
    }

    /// Push the current branch, publishing it if it has no upstream. Port of
    /// `_push`.
    pub fn push(&mut self, id: u64, force: bool) {
        let Some(repo) = self.handle(id) else { return };
        let Some(st) = self.repo_states.get(&id) else { return };
        if st.is_busy() {
            return;
        }
        let Some(branch) = st.current_branch().cloned() else { return };
        let Some(remote) = st.remote.clone() else {
            self.push_error("Cannot push", "This repository has no remote. Add one in Repository settings.");
            return;
        };
        let (remote_name, remote_branch, set_upstream) = match (&branch.upstream_remote_name(), branch.upstream_without_remote()) {
            (Some(r), Some(rb)) => (r.to_string(), rb.to_string(), false),
            _ => (remote.name.clone(), branch.name.clone(), true),
        };
        let opts = self.network_options(id);
        let sink = self.progress_sink(id);
        self.begin_operation(id, ProgressKind::Push);
        self.run(id, Queue::Write, move || {
            let res = gd_git::network::push(
                &repo,
                &remote_name,
                &branch.name,
                Some(&remote_branch),
                &PushOptions {
                    set_upstream,
                    force_with_lease: force,
                    ..Default::default()
                },
                Some(&*sink),
                &opts,
            );
            Box::new(move |s: &mut AppStore| {
                s.end_operation(id);
                match res {
                    Ok(()) => {
                        s.mark_fetched(id);
                        if let Some(st) = s.repo_states.get_mut(&id) {
                            st.last_commit_undoable = None;
                        }
                    }
                    Err(e) => s.handle_network_error(id, e, RetryAction::Push { force }, false),
                }
                s.full_refresh(id);
            })
        });
    }

    /// Push tags that don't exist on the remote.
    pub fn push_tags(&mut self, id: u64) {
        let Some(repo) = self.handle(id) else { return };
        let Some(remote) = self.repo_states.get(&id).and_then(|s| s.remote.clone()) else { return };
        let opts = self.network_options(id);
        self.run(id, Queue::Write, move || {
            let res = gd_git::git_with(
                ["push", "--tags", "--", &remote.name],
                &repo.workdir,
                "pushTags",
                gd_git::GitOptions {
                    credentials: opts.credentials.clone(),
                    ..Default::default()
                },
            );
            Box::new(move |s: &mut AppStore| match res {
                Ok(_) => s.toast("Pushed tags"),
                Err(e) => s.handle_network_error(id, e, RetryAction::PushTags, false),
            })
        });
    }

    // -----------------------------------------------------------------------
    // Repository settings
    // -----------------------------------------------------------------------

    /// Add, update or remove a remote's URL.
    pub fn set_remote(&mut self, id: u64, name: String, url: Option<String>) {
        let Some(repo) = self.handle(id) else { return };
        let exists = self.repo_states.get(&id).map(|s| s.remotes.iter().any(|r| r.name == name)).unwrap_or(false);
        self.run(id, Queue::Write, move || {
            let res = match (url, exists) {
                (Some(u), true) => gd_git::refs::set_remote_url(&repo, &name, &u),
                (Some(u), false) => gd_git::refs::add_remote(&repo, &name, &u),
                (None, true) => gd_git::refs::remove_remote(&repo, &name),
                (None, false) => Ok(()),
            };
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to update remote", &err_string(&e));
                }
                s.full_refresh(id);
            })
        });
    }

    pub fn save_gitignore(&mut self, id: u64, text: String) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = gd_git::misc::save_gitignore(&repo, &text);
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to save .gitignore", &err_string(&e));
                }
                s.refresh_status(id);
            })
        });
    }

    /// Set (or clear, with `None`) a repository-local config value.
    pub fn set_local_config(&mut self, id: u64, key: String, value: Option<String>) {
        let Some(repo) = self.handle(id) else { return };
        self.run(id, Queue::Write, move || {
            let res = match value {
                Some(v) if !v.trim().is_empty() => gd_git::config::set_config_value(&repo, &key, v.trim()),
                _ => gd_git::config::remove_config_value(&repo, &key),
            };
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to update git config", &err_string(&e));
                }
            })
        });
    }

    pub fn set_global_config(&mut self, key: String, value: String) {
        self.run_detached(move || {
            let res = gd_git::config::set_global_config_value(&key, value.trim());
            Box::new(move |s: &mut AppStore| {
                if let Err(e) = res {
                    s.push_error("Failed to update git config", &err_string(&e));
                }
                s.refresh_global_identity();
            })
        });
    }

    pub fn set_preferred_remote(&mut self, id: u64, remote: Option<String>) {
        if let Some(r) = self.repositories.iter_mut().find(|r| r.id == id) {
            r.workflow_preferences.preferred_remote = remote;
        }
        self.save_repositories();
        self.full_refresh(id);
    }

    // -----------------------------------------------------------------------
    // Opening things
    // -----------------------------------------------------------------------

    fn report_io(&mut self, title: &str, res: std::io::Result<()>) {
        if let Err(e) = res {
            self.push_error(title, &e.to_string());
        }
    }

    /// Open a path (repository root or file) in the configured editor.
    pub fn open_in_editor(&mut self, path: PathBuf) {
        if let Some(custom) = self.preferences.custom_editor_command.clone().filter(|c| !c.trim().is_empty() && self.preferences.external_editor.as_deref() == Some("Custom")) {
            let res = integrations::launch_custom(&custom, &path, None);
            return self.report_io("Failed to open editor", res);
        }
        let editor = self
            .preferences
            .external_editor
            .as_ref()
            .and_then(|name| self.editors.iter().find(|e| &e.name == name))
            .or_else(|| self.editors.first())
            .cloned();
        match editor {
            Some(e) => {
                let res = integrations::launch_editor(&e, &path);
                self.report_io("Failed to open editor", res)
            }
            None => self.push_error("No editor found", "No supported external editor was found. Choose one in Options › Integrations, or configure a custom editor command."),
        }
    }

    pub fn open_in_shell(&mut self, dir: PathBuf) {
        if let Some(custom) = self.preferences.custom_shell_command.clone().filter(|c| !c.trim().is_empty() && self.preferences.shell.as_deref() == Some("Custom")) {
            let res = integrations::launch_custom(&custom, &dir, Some(&dir));
            return self.report_io("Failed to open shell", res);
        }
        let shell = self
            .preferences
            .shell
            .as_ref()
            .and_then(|name| self.shells.iter().find(|s| &s.name == name))
            .or_else(|| self.shells.first())
            .cloned();
        match shell {
            Some(s) => {
                let res = integrations::launch_shell(&s, &dir);
                self.report_io("Failed to open shell", res)
            }
            None => self.push_error("No shell found", "No supported shell was found."),
        }
    }

    pub fn show_in_folder(&mut self, path: PathBuf) {
        let res = integrations::show_item_in_folder(&path);
        self.report_io("Failed to open file manager", res);
    }

    pub fn open_folder(&mut self, path: PathBuf) {
        let res = integrations::open_folder(&path);
        self.report_io("Failed to open folder", res);
    }

    pub fn open_with_default_app(&mut self, path: PathBuf) {
        let res = integrations::open_with_default_app(&path);
        self.report_io("Failed to open file", res);
    }

    pub fn open_url(&mut self, url: String) {
        let res = integrations::open_url(&url);
        self.report_io("Failed to open URL", res);
    }

    /// The web URL of the current remote, if one can be inferred.
    pub fn remote_web_url(&self, id: u64) -> Option<String> {
        let remote = self.repo_states.get(&id)?.remote.as_ref()?;
        parse_remote(&remote.url)?.web_url()
    }

    /// Group label for a repository in the list: the remote host and the
    /// first element of the owner path, e.g. `github.com / owner`.
    pub fn repository_group_label(&self, repo: &Repository) -> String {
        if let Some(g) = &repo.group {
            return g.clone();
        }
        match self.preferences.repository_list_grouping {
            RepositoryListGrouping::None => "Repositories".into(),
            _ => self
                .repo_states
                .get(&repo.id)
                .and_then(|s| s.remote.as_ref())
                .and_then(|r| parse_remote(&r.url))
                .map(|p| match p.owner.as_deref().and_then(|o| o.split('/').find(|s| !s.is_empty())) {
                    Some(first) => format!("{} / {}", p.hostname, first),
                    None => p.hostname,
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Other".into()),
        }
    }

    // -----------------------------------------------------------------------
    // Updates
    // -----------------------------------------------------------------------

    /// Look for a newer release. `manual` checks come from the user and
    /// report every outcome; automatic ones only raise the banner, and not
    /// for a release the user skipped.
    pub fn check_for_updates(&mut self, manual: bool) {
        if self.update_status == UpdateStatus::Checking {
            return;
        }
        self.update_status = UpdateStatus::Checking;
        self.run_detached(move || {
            let res = updater::check();
            Box::new(move |s: &mut AppStore| s.apply_update_check(res, manual))
        });
    }

    fn apply_update_check(&mut self, res: Result<Option<UpdateInfo>, String>, manual: bool) {
        self.last_update_check = Some(Instant::now());
        match res {
            Ok(Some(info)) => {
                let skipped = self.preferences.skipped_update_version.as_deref() == Some(info.version.as_str());
                if manual || !skipped {
                    self.show_update_banner = true;
                }
                self.update_status = UpdateStatus::Available(info);
            }
            Ok(None) => {
                self.update_status = UpdateStatus::UpToDate;
                self.show_update_banner = false;
                if manual {
                    self.toast(format!("Git Desktop RS {} is the latest version", updater::current_version()));
                }
            }
            Err(e) => {
                log::warn!("update check failed: {e}");
                if manual {
                    self.push_error("Couldn't check for updates", &e);
                }
                self.update_status = UpdateStatus::Failed(e);
            }
        }
    }

    pub fn dismiss_update_banner(&mut self) {
        self.show_update_banner = false;
    }

    /// Hide the banner for this release, now and in later checks.
    pub fn skip_update(&mut self, version: String) {
        self.preferences.skipped_update_version = Some(version);
        self.save_preferences();
        self.show_update_banner = false;
    }

    /// Mark that the welcome flow was completed.
    pub fn complete_welcome(&mut self) {
        self.session.has_shown_welcome = true;
        self.save_session();
    }

    /// Persist anything outstanding (called on exit).
    pub fn shutdown(&mut self) {
        self.save_repositories();
        self.save_preferences();
        self.save_session();
    }
}
