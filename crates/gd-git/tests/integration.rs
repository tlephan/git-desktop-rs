//! Integration tests for gd-git exercising the real git CLI against
//! temporary repositories.

use gd_git::diff::get_working_directory_diff;
use gd_git::multi;
use gd_git::network::{self, CloneOptions, NetworkOptions, PushOptions};
use gd_git::stage::{self, CommitOptions};
use gd_git::{log as glog, misc, refs, stash, status, Repo, RepositoryType};
use gd_models::*;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Run a raw git command for test setup; panics on failure.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", ":")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed in {}: {}{}",
        args,
        dir.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn configure(dir: &Path) {
    git(dir, &["config", "user.name", "Test User"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(dir, &["config", "tag.gpgsign", "false"]);
    git(dir, &["config", "core.autocrlf", "false"]);
}

/// Create a fresh repository on `main` in its own temp dir.
fn setup_repo() -> (TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    configure(dir.path());
    let repo = Repo::open(dir.path()).unwrap();
    (dir, repo)
}

fn write(dir: &Path, name: &str, contents: &str) {
    let p = dir.join(name);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, contents).unwrap();
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap().replace("\r\n", "\n")
}

/// Write, add and commit a file; returns the new HEAD sha.
fn commit_file(dir: &Path, name: &str, contents: &str, message: &str) -> String {
    write(dir, name, contents);
    git(dir, &["add", "--", name]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"])
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

fn get_status(repo: &Repo) -> status::StatusResult {
    status::get_status(repo, true).unwrap().expect("repository exists")
}

fn find<'a>(s: &'a status::StatusResult, path: &str) -> &'a WorkingDirectoryFileChange {
    s.working_directory
        .files
        .iter()
        .find(|f| f.path() == path)
        .unwrap_or_else(|| panic!("{path} not in status: {:?}", s.working_directory.files.iter().map(|f| f.path()).collect::<Vec<_>>()))
}

fn text_diff(diff: Diff) -> TextDiff {
    match diff {
        Diff::Text(t) => t,
        other => panic!("expected text diff, got {other:?}"),
    }
}

fn one_line(c: &Commit) -> CommitOneLine {
    c.one_line()
}

fn commit_by_sha(repo: &Repo, sha: &str) -> Commit {
    glog::get_commit(repo, sha).unwrap().unwrap()
}

fn same_path(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
}

/// A bare "remote" plus a working repo with `main` pushed and tracking it.
/// Returns (working dir, repo, bare remote dir, initial sha).
fn setup_with_remote() -> (TempDir, Repo, TempDir, String) {
    let (dir, repo) = setup_repo();
    let sha = commit_file(dir.path(), "README.md", "hello
", "Initial commit");
    let bare = tempfile::tempdir().unwrap();
    git(bare.path(), &["init", "-q", "--bare", "-b", "main"]);
    let url = bare.path().to_string_lossy().into_owned();
    git(dir.path(), &["remote", "add", "origin", &url]);
    git(dir.path(), &["push", "-q", "-u", "origin", "main"]);
    (dir, repo, bare, sha)
}

// ---------------------------------------------------------------------------
// Repository detection
// ---------------------------------------------------------------------------

#[test]
fn repository_type_and_open() {
    let (dir, repo) = setup_repo();
    assert!(same_path(&repo.workdir, dir.path()));
    assert!(repo.git_dir.ends_with(".git"));

    match gd_git::get_repository_type(dir.path()).unwrap() {
        RepositoryType::Regular { top_level } => assert!(same_path(&top_level, dir.path())),
        other => panic!("expected regular repo, got {other:?}"),
    }

    // Opening from a subdirectory resolves the top level.
    std::fs::create_dir_all(dir.path().join("sub/dir")).unwrap();
    let sub = Repo::open(dir.path().join("sub/dir")).unwrap();
    assert!(same_path(&sub.workdir, dir.path()));

    let missing = dir.path().join("does-not-exist");
    assert_eq!(gd_git::get_repository_type(&missing).unwrap(), RepositoryType::Missing);

    let plain = tempfile::tempdir().unwrap();
    assert_eq!(gd_git::get_repository_type(plain.path()).unwrap(), RepositoryType::Missing);
    assert!(Repo::open(plain.path()).is_err());
}

#[test]
fn open_repository_matches_type_and_open() {
    let (dir, repo) = setup_repo();
    std::fs::create_dir_all(dir.path().join("sub/dir")).unwrap();
    for path in [dir.path().to_path_buf(), dir.path().join("sub/dir")] {
        match gd_git::repo::open_repository(&path).unwrap() {
            (RepositoryType::Regular { top_level }, Some(opened)) => {
                assert!(same_path(&top_level, dir.path()));
                assert_eq!(opened, Repo::open(&path).unwrap());
                assert_eq!(opened, repo);
            }
            other => panic!("expected regular repo, got {other:?}"),
        }
    }

    let bare = tempfile::tempdir().unwrap();
    git(bare.path(), &["init", "-q", "--bare"]);
    assert_eq!(gd_git::repo::open_repository(bare.path()).unwrap(), (RepositoryType::Bare, None));

    let plain = tempfile::tempdir().unwrap();
    assert_eq!(gd_git::repo::open_repository(plain.path()).unwrap(), (RepositoryType::Missing, None));
    assert_eq!(gd_git::repo::open_repository(&dir.path().join("does-not-exist")).unwrap(), (RepositoryType::Missing, None));
}

#[test]
fn ignored_untracked_dirs() {
    let (dir, repo) = setup_repo();
    write(dir.path(), ".gitignore", "target/\nbuild/\n");
    write(dir.path(), "src/main.rs", "fn main() {}\n");
    write(dir.path(), "target/debug/out.o", "x");
    write(dir.path(), "build/keep.txt", "tracked");
    git(dir.path(), &["add", ".gitignore", "src"]);
    git(dir.path(), &["add", "-f", "build/keep.txt"]);
    git(dir.path(), &["commit", "-q", "-m", "init"]);

    let wd = &repo.workdir;
    assert!(misc::is_ignored_untracked_dir(wd, "target"));
    assert!(misc::is_ignored_untracked_dir(wd, "target/debug"));
    assert!(!misc::is_ignored_untracked_dir(wd, "src"));
    // Ignored, but holds a force-added file whose changes must show.
    assert!(!misc::is_ignored_untracked_dir(wd, "build"));
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

#[test]
fn status_reports_all_kinds_of_changes() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    write(d, "a.txt", "a\n");
    write(d, "b.txt", "b\n");
    write(d, "c.txt", "c content that is long enough to be detected as a rename\n");
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    let tip = head(d);

    write(d, "a.txt", "a modified\n");
    std::fs::remove_file(d.join("b.txt")).unwrap();
    git(d, &["mv", "c.txt", "d.txt"]);
    write(d, "e.txt", "untracked\n");
    write(d, "f.txt", "staged new\n");
    git(d, &["add", "f.txt"]);

    let s = get_status(&repo);
    assert!(s.exists);
    assert_eq!(s.current_branch.as_deref(), Some("main"));
    assert_eq!(s.current_tip.as_deref(), Some(tip.as_str()));
    assert!(s.current_upstream_branch.is_none());
    assert!(!s.merge_head_found);
    assert!(s.rebase_internal_state.is_none());

    assert_eq!(find(&s, "a.txt").status().kind, AppFileStatusKind::Modified);
    assert_eq!(find(&s, "b.txt").status().kind, AppFileStatusKind::Deleted);
    let renamed = find(&s, "d.txt");
    assert_eq!(renamed.status().kind, AppFileStatusKind::Renamed);
    assert_eq!(renamed.status().old_path.as_deref(), Some("c.txt"));
    assert_eq!(find(&s, "e.txt").status().kind, AppFileStatusKind::Untracked);
    assert_eq!(find(&s, "f.txt").status().kind, AppFileStatusKind::New);
    assert_eq!(s.working_directory.files.len(), 5);
    assert_eq!(s.working_directory.include_all, Some(true));

    // Like Desktop, `include_untracked = false` only drops
    // `--untracked-files=all`: untracked directories collapse to one entry.
    write(d, "newdir/x.txt", "x\n");
    let all = get_status(&repo);
    assert!(all.working_directory.files.iter().any(|f| f.path() == "newdir/x.txt"));
    let normal = status::get_status(&repo, false).unwrap().unwrap();
    assert!(normal.working_directory.files.iter().any(|f| f.path() == "newdir/"));
    assert!(normal.working_directory.files.iter().all(|f| f.path() != "newdir/x.txt"));
}

#[test]
fn status_unborn_repository() {
    let (dir, repo) = setup_repo();
    write(dir.path(), "x.txt", "x\n");
    let s = get_status(&repo);
    assert_eq!(s.current_branch.as_deref(), Some("main"));
    assert!(s.current_tip.is_none());
    assert_eq!(find(&s, "x.txt").status().kind, AppFileStatusKind::Untracked);
}

#[test]
fn status_missing_repository_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let repo = Repo::assume(dir.path());
    assert!(status::get_status(&repo, true).unwrap().is_none());
}

#[test]
fn status_ahead_behind_with_upstream() {
    let (dir, repo, bare_tmp, _) = setup_with_remote();
    let bare = bare_tmp.path();
    let d = dir.path();

    // Someone else pushes a commit.
    let other = tempfile::tempdir().unwrap();
    let other_path = other.path().join("clone");
    git(other.path(), &["clone", "-q", &bare.to_string_lossy(), "clone"]);
    configure(&other_path);
    commit_file(&other_path, "theirs.txt", "theirs\n", "Their commit");
    git(&other_path, &["push", "-q", "origin", "main"]);

    // We commit locally and fetch.
    commit_file(d, "ours.txt", "ours\n", "Our commit");
    git(d, &["fetch", "-q", "origin"]);

    let s = get_status(&repo);
    assert_eq!(s.current_upstream_branch.as_deref(), Some("origin/main"));
    assert_eq!(s.branch_ahead_behind, Some(AheadBehind { ahead: 1, behind: 1 }));

    let ab = refs::get_ahead_behind(&repo, "main...origin/main").unwrap();
    assert_eq!(ab, Some(AheadBehind { ahead: 1, behind: 1 }));
    assert_eq!(refs::get_ahead_behind(&repo, "main...nope").unwrap(), None);

    let branches = refs::get_branches(&repo, &[]).unwrap();
    let main = branches.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    assert_eq!(refs::get_branch_ahead_behind(&repo, main).unwrap(), Some(AheadBehind { ahead: 1, behind: 1 }));
}

// ---------------------------------------------------------------------------
// Diffs
// ---------------------------------------------------------------------------

#[test]
fn working_directory_diff_modified_and_untracked() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "one\ntwo\nthree\n", "base");
    write(d, "a.txt", "one\nTWO\nthree\nfour\n");
    write(d, "new.txt", "new\nfile\n");

    let s = get_status(&repo);
    let diff = text_diff(get_working_directory_diff(&repo, find(&s, "a.txt"), false).unwrap());
    assert_eq!(diff.hunks.len(), 1);
    let lines: Vec<(DiffLineType, &str)> = diff.hunks[0].lines.iter().map(|l| (l.line_type, l.text.as_str())).collect();
    assert_eq!(
        lines[1..],
        [
            (DiffLineType::Context, " one"),
            (DiffLineType::Delete, "-two"),
            (DiffLineType::Add, "+TWO"),
            (DiffLineType::Context, " three"),
            (DiffLineType::Add, "+four"),
        ]
    );
    assert_eq!(diff.max_line_number, 4);

    let untracked = text_diff(get_working_directory_diff(&repo, find(&s, "new.txt"), false).unwrap());
    let adds: Vec<&str> = untracked.hunks[0]
        .lines
        .iter()
        .filter(|l| l.line_type == DiffLineType::Add)
        .map(|l| l.content())
        .collect();
    assert_eq!(adds, ["new", "file"]);
}

#[test]
fn working_directory_diff_binary_file() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    std::fs::write(d.join("blob.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "bin"]);
    std::fs::write(d.join("blob.bin"), [0u8, 9, 9, 9, 0, 255]).unwrap();
    let s = get_status(&repo);
    let diff = get_working_directory_diff(&repo, find(&s, "blob.bin"), false).unwrap();
    assert_eq!(diff, Diff::Binary);
}

// ---------------------------------------------------------------------------
// Staging, committing, discarding
// ---------------------------------------------------------------------------

#[test]
fn partial_commit_excludes_unselected_lines() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "f.txt", "a\nb\nc\n", "base");
    write(d, "f.txt", "a\nB\nc\nd\n");

    let s = get_status(&repo);
    let file = find(&s, "f.txt");
    let diff = text_diff(get_working_directory_diff(&repo, file, false).unwrap());
    // Lines: 0 hunk, 1 " a", 2 "-b", 3 "+B", 4 " c", 5 "+d"
    assert_eq!(diff.line_at(5).unwrap().text, "+d");
    let selection = DiffSelection::from_initial_selection(DiffSelectionType::All)
        .with_selectable_lines(diff.selectable_lines())
        .with_line_selection(5, false);
    assert_eq!(selection.selection_type(), DiffSelectionType::Partial);
    let file = file.with_selection(selection);

    let sha = stage::create_commit(&repo, "Partial\n", &[file], &CommitOptions::default()).unwrap();
    assert_eq!(sha, git(d, &["rev-parse", "--short", "HEAD"]).chars().take(sha.len()).collect::<String>());
    assert_eq!(git(d, &["show", "HEAD:f.txt"]), "a\nB\nc");
    assert_eq!(read(d, "f.txt"), "a\nB\nc\nd\n");

    // The remaining change is still pending.
    let s = get_status(&repo);
    assert_eq!(find(&s, "f.txt").status().kind, AppFileStatusKind::Modified);
}

#[test]
fn commit_excludes_unselected_files_and_amends() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "base.txt", "base\n", "base");
    write(d, "one.txt", "1\n");
    write(d, "two.txt", "2\n");
    let s = get_status(&repo);
    let files: Vec<WorkingDirectoryFileChange> = s
        .working_directory
        .files
        .iter()
        .map(|f| f.with_include_all(f.path() == "one.txt"))
        .collect();
    stage::create_commit(&repo, "Add one\n", &files, &CommitOptions::default()).unwrap();
    assert_eq!(git(d, &["show", "--name-only", "--format=", "HEAD"]), "one.txt");
    let s = get_status(&repo);
    assert_eq!(s.working_directory.files.len(), 1);

    // Amend to include two.txt with a new message.
    let files: Vec<_> = s.working_directory.files.clone();
    stage::create_commit(
        &repo,
        "Add one and two\n",
        &files,
        &CommitOptions {
            amend: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(git(d, &["log", "-1", "--format=%s"]), "Add one and two");
    assert_eq!(git(d, &["rev-list", "--count", "HEAD"]), "2");
    assert!(get_status(&repo).working_directory.files.is_empty());
}

#[test]
fn commit_renamed_and_deleted_files() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    write(d, "old.txt", "some content for rename detection\nline two\n");
    write(d, "gone.txt", "bye\n");
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "base"]);
    git(d, &["mv", "old.txt", "new.txt"]);
    std::fs::remove_file(d.join("gone.txt")).unwrap();
    let s = get_status(&repo);
    stage::create_commit(&repo, "rename + delete\n", &s.working_directory.files, &CommitOptions::default()).unwrap();
    let tree = git(d, &["ls-tree", "--name-only", "HEAD"]);
    assert_eq!(tree, "new.txt");
    assert!(get_status(&repo).working_directory.files.is_empty());
}

#[test]
fn discard_changes_restores_files_and_removes_untracked() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "original\n", "base");
    write(d, "a.txt", "changed\n");
    write(d, "u.txt", "untracked\n");
    let s = get_status(&repo);
    stage::discard_changes(&repo, &s.working_directory.files, false).unwrap();
    assert_eq!(read(d, "a.txt"), "original\n");
    assert!(!d.join("u.txt").exists());
    assert!(get_status(&repo).working_directory.files.is_empty());
}

#[test]
fn discard_staged_new_file() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    write(d, "staged.txt", "staged\n");
    git(d, &["add", "staged.txt"]);
    let s = get_status(&repo);
    assert_eq!(find(&s, "staged.txt").status().kind, AppFileStatusKind::New);
    stage::discard_changes(&repo, &s.working_directory.files, false).unwrap();
    // Desktop semantics: without trash, a staged new file is unstaged; with
    // the content left on disk it becomes untracked.
    let s = get_status(&repo);
    assert!(s.working_directory.files.iter().all(|f| f.status().kind == AppFileStatusKind::Untracked));
}

#[test]
fn discard_changes_from_selection_reverts_selected_lines() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "f.txt", "a\nb\nc\n", "base");
    write(d, "f.txt", "a\nB\nc\nd\n");
    let s = get_status(&repo);
    let diff = text_diff(get_working_directory_diff(&repo, find(&s, "f.txt"), false).unwrap());
    let selection = DiffSelection::from_initial_selection(DiffSelectionType::None)
        .with_selectable_lines(diff.selectable_lines())
        .with_line_selection(5, true); // "+d"
    stage::discard_changes_from_selection(&repo, "f.txt", &diff, &selection).unwrap();
    assert_eq!(read(d, "f.txt"), "a\nB\nc\n");

    // Now discard the "-b"/"+B" change.
    let s = get_status(&repo);
    let diff = text_diff(get_working_directory_diff(&repo, find(&s, "f.txt"), false).unwrap());
    let selection = DiffSelection::from_initial_selection(DiffSelectionType::All).with_selectable_lines(diff.selectable_lines());
    stage::discard_changes_from_selection(&repo, "f.txt", &diff, &selection).unwrap();
    assert_eq!(read(d, "f.txt"), "a\nb\nc\n");
}

#[test]
fn reset_and_index_changes() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let first = commit_file(d, "a.txt", "1\n", "one");
    commit_file(d, "a.txt", "2\n", "two");
    write(d, "a.txt", "3\n");
    git(d, &["add", "a.txt"]);
    let changes = stage::get_index_changes(&repo).unwrap();
    assert_eq!(changes.get("a.txt"), Some(&stage::IndexStatus::Modified));
    stage::unstage_all(&repo).unwrap();
    assert!(stage::get_index_changes(&repo).unwrap().is_empty());

    stage::reset(&repo, stage::ResetMode::Hard, &first).unwrap();
    assert_eq!(head(d), first);
    assert_eq!(read(d, "a.txt"), "1\n");
}

// ---------------------------------------------------------------------------
// Log / history
// ---------------------------------------------------------------------------

#[test]
fn log_commits_changed_files_and_commit_diff() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let c1 = commit_file(d, "a.txt", "one\n", "First");
    write(d, "a.txt", "one\ntwo\n");
    write(d, "b.txt", "bee\n");
    git(d, &["add", "."]);
    git(
        d,
        &["commit", "-q", "-m", "Second", "-m", "Body text\n\nCo-authored-by: Other Person <other@example.com>"],
    );
    let c2 = head(d);
    git(d, &["tag", "-a", "-m", "release", "v1.0"]);

    let commits = glog::get_commits(&repo, Some("HEAD"), Some(10), None, &[]).unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].sha, c2);
    assert_eq!(commits[0].summary, "Second");
    assert!(commits[0].body.contains("Body text"));
    assert_eq!(commits[0].parent_shas, vec![c1.clone()]);
    assert_eq!(commits[0].author.name, "Test User");
    assert_eq!(commits[0].co_authors.len(), 1);
    assert_eq!(commits[0].co_authors[0].email, "other@example.com");
    assert_eq!(commits[0].tags, vec!["v1.0".to_string()]);
    assert_eq!(commits[1].sha, c1);
    assert!(commits[1].parent_shas.is_empty());

    // limit + skip
    let skipped = glog::get_commits(&repo, Some("HEAD"), Some(1), Some(1), &[]).unwrap();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].sha, c1);

    let changes = glog::get_changed_files(&repo, &c2).unwrap();
    let mut paths: Vec<&str> = changes.files.iter().map(|f| f.path()).collect();
    paths.sort();
    assert_eq!(paths, ["a.txt", "b.txt"]);
    assert_eq!(changes.lines_added, 2);
    assert_eq!(changes.lines_deleted, 0);
    let b = changes.files.iter().find(|f| f.path() == "b.txt").unwrap();
    assert_eq!(b.status().kind, AppFileStatusKind::New);
    let a = changes.files.iter().find(|f| f.path() == "a.txt").unwrap();
    assert_eq!(a.status().kind, AppFileStatusKind::Modified);

    let diff = text_diff(gd_git::diff::get_commit_diff(&repo, a, &c2, false).unwrap());
    let adds: Vec<&str> = diff.hunks[0]
        .lines
        .iter()
        .filter(|l| l.line_type == DiffLineType::Add)
        .map(|l| l.content())
        .collect();
    assert_eq!(adds, ["two"]);

    // Root commit changes and diff.
    let root = glog::get_changed_files(&repo, &c1).unwrap();
    assert_eq!(root.files.len(), 1);
    let root_diff = text_diff(gd_git::diff::get_commit_diff(&repo, &root.files[0], &c1, false).unwrap());
    assert_eq!(root_diff.hunks[0].lines[1].text, "+one");

    // Range of commits.
    let range = glog::get_commit_range_changed_files(&repo, &c1, &c2).unwrap();
    assert_eq!(range.files.len(), 2);

    assert_eq!(glog::get_commit_count(&repo, "HEAD").unwrap(), 2);
    let found = glog::search_commits(&repo, "second", 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].sha, c2);
}

#[test]
fn log_unborn_repository_is_empty() {
    let (_dir, repo) = setup_repo();
    assert!(glog::get_commits(&repo, Some("HEAD"), Some(10), None, &[]).unwrap().is_empty());
}

#[test]
fn renamed_file_in_commit() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "old.txt", "a fairly long line so similarity is high\nanother\n", "base");
    git(d, &["mv", "old.txt", "new.txt"]);
    git(d, &["commit", "-q", "-m", "rename"]);
    let sha = head(d);
    let changes = glog::get_changed_files(&repo, &sha).unwrap();
    assert_eq!(changes.files.len(), 1);
    let f = &changes.files[0];
    assert_eq!(f.path(), "new.txt");
    assert_eq!(f.status().kind, AppFileStatusKind::Renamed);
    assert_eq!(f.status().old_path.as_deref(), Some("old.txt"));
    assert!(!f.status().rename_includes_modifications);
}

// ---------------------------------------------------------------------------
// Branches, tip, tags, remotes
// ---------------------------------------------------------------------------

#[test]
fn branches_create_rename_checkout_delete() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let base = commit_file(d, "a.txt", "a\n", "base");

    let branches = refs::get_branches(&repo, &[]).unwrap();
    assert_eq!(branches.len(), 1);
    assert_eq!(branches[0].name, "main");
    assert_eq!(branches[0].branch_type, BranchType::Local);
    assert_eq!(branches[0].tip_sha, base);
    assert_eq!(branches[0].ref_name, "refs/heads/main");

    refs::create_branch(&repo, "feature", None, false).unwrap();
    assert!(refs::create_branch(&repo, "feature", None, false).is_err());
    let err = refs::create_branch(&repo, "feature", None, false).unwrap_err();
    assert_eq!(err.kind(), Some(gd_git::GitError::BranchAlreadyExists));

    let branches = refs::get_branches(&repo, &[]).unwrap();
    let feature = branches.iter().find(|b| b.name == "feature").unwrap().clone();
    refs::rename_branch(&repo, &feature, "feature2", false).unwrap();
    let branches = refs::get_branches(&repo, &[]).unwrap();
    assert!(branches.iter().any(|b| b.name == "feature2"));
    assert!(!branches.iter().any(|b| b.name == "feature"));

    let feature2 = branches.iter().find(|b| b.name == "feature2").unwrap().clone();
    refs::checkout_branch(&repo, &feature2, None).unwrap();
    let branches = refs::get_branches(&repo, &[]).unwrap();
    match refs::get_tip(&repo, &branches).unwrap() {
        Tip::Valid { branch } => assert_eq!(branch.name, "feature2"),
        other => panic!("unexpected tip {other:?}"),
    }

    let main = branches.iter().find(|b| b.name == "main").unwrap().clone();
    let progress = Arc::new(Mutex::new(Vec::new()));
    let collected = progress.clone();
    let sink = move |p: Progress| collected.lock().unwrap().push(p);
    refs::checkout_branch(&repo, &main, Some(&sink)).unwrap();
    assert_eq!(git(d, &["symbolic-ref", "--short", "HEAD"]), "main");

    let recent = refs::get_recent_branches(&repo, 10).unwrap();
    assert_eq!(recent.first().map(|s| s.as_str()), Some("main"));
    assert!(recent.iter().any(|b| b == "feature2"));

    refs::delete_local_branch(&repo, "feature2").unwrap();
    assert!(!refs::get_branches(&repo, &[]).unwrap().iter().any(|b| b.name == "feature2"));

    // Validation helper.
    let branches = refs::get_branches(&repo, &[]).unwrap();
    assert!(refs::validate_new_branch_name("Main", &branches).is_err());
    assert_eq!(refs::validate_new_branch_name("my branch", &branches).unwrap(), "my-branch");
}

#[test]
fn tip_unborn_and_detached() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    assert_eq!(
        refs::get_tip(&repo, &[]).unwrap(),
        Tip::Unborn {
            ref_name: "main".into()
        }
    );
    let first = commit_file(d, "a.txt", "1\n", "one");
    commit_file(d, "a.txt", "2\n", "two");
    refs::checkout_commit(&repo, &first, None).unwrap();
    let branches = refs::get_branches(&repo, &[]).unwrap();
    assert_eq!(
        refs::get_tip(&repo, &branches).unwrap(),
        Tip::Detached {
            current_sha: first.clone()
        }
    );
    let s = get_status(&repo);
    assert!(s.current_branch.is_none());
    assert_eq!(s.current_tip.as_deref(), Some(first.as_str()));
}

#[test]
fn checkout_remote_branch_creates_tracking_branch() {
    let (dir, repo, bare_tmp, _) = setup_with_remote();
    let bare = bare_tmp.path();
    let d = dir.path();
    git(d, &["checkout", "-q", "-b", "topic"]);
    commit_file(d, "topic.txt", "t\n", "topic");
    git(d, &["push", "-q", "origin", "topic"]);
    git(d, &["checkout", "-q", "main"]);
    git(d, &["branch", "-q", "-D", "topic"]);
    let _ = bare;

    let branches = refs::get_branches(&repo, &[]).unwrap();
    let remote = branches.iter().find(|b| b.name == "origin/topic").unwrap().clone();
    assert_eq!(remote.branch_type, BranchType::Remote);
    assert_eq!(remote.remote_name(), Some("origin"));
    refs::checkout_branch(&repo, &remote, None).unwrap();
    let branches = refs::get_branches(&repo, &[]).unwrap();
    let local = branches.iter().find(|b| b.name == "topic").unwrap();
    assert_eq!(local.upstream.as_deref(), Some("origin/topic"));
    assert!(d.join("topic.txt").exists());

    // Default branch detection.
    git(d, &["remote", "set-head", "origin", "main"]);
    let default = refs::find_default_branch(&repo, &branches, Some("origin")).unwrap();
    assert_eq!(default.name, "main");

    // Merged branches and differing-from-upstream branches.
    let merged = refs::get_merged_branches(&repo, "topic").unwrap();
    assert!(merged.contains_key("refs/heads/main"));
    assert!(refs::get_branches_differing_from_upstream(&repo).unwrap().is_empty());
}

#[test]
fn tags_create_list_delete() {
    let (dir, repo) = setup_repo();
    let sha = commit_file(dir.path(), "a.txt", "a\n", "base");
    refs::create_tag(&repo, "v1", &sha).unwrap();
    let tags = refs::get_all_tags(&repo).unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "v1");
    assert_eq!(tags[0].sha, sha);
    let err = refs::create_tag(&repo, "v1", &sha).unwrap_err();
    assert_eq!(err.kind(), Some(gd_git::GitError::TagAlreadyExists));
    refs::delete_tag(&repo, "v1").unwrap();
    assert!(refs::get_all_tags(&repo).unwrap().is_empty());
}

#[test]
fn remotes_add_list_update_remove() {
    let (_dir, repo) = setup_repo();
    assert!(refs::get_remotes(&repo).unwrap().is_empty());
    refs::add_remote(&repo, "origin", "https://example.com/a/b.git").unwrap();
    refs::add_remote(&repo, "upstream", "git@example.com:c/d.git").unwrap();
    let remotes = refs::get_remotes(&repo).unwrap();
    assert_eq!(remotes.len(), 2);
    assert_eq!(remotes[0].name, "origin");
    assert_eq!(remotes[0].url, "https://example.com/a/b.git");
    let err = refs::add_remote(&repo, "origin", "x").unwrap_err();
    assert_eq!(err.kind(), Some(gd_git::GitError::RemoteAlreadyExists));

    refs::set_remote_url(&repo, "origin", "https://example.com/new.git").unwrap();
    assert_eq!(refs::get_remote_url(&repo, "origin").unwrap().as_deref(), Some("https://example.com/new.git"));
    assert_eq!(refs::get_remote_url(&repo, "missing").unwrap(), None);

    let picked = refs::pick_remote(&remotes, &Tip::Unknown, None).unwrap();
    assert_eq!(picked.name, "origin");
    let picked = refs::pick_remote(&remotes, &Tip::Unknown, Some("upstream")).unwrap();
    assert_eq!(picked.name, "upstream");

    refs::remove_remote(&repo, "upstream").unwrap();
    assert_eq!(refs::get_remotes(&repo).unwrap().len(), 1);
}

#[test]
fn commits_in_range_and_merge_base() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let base = commit_file(d, "a.txt", "a\n", "base");
    git(d, &["checkout", "-q", "-b", "feature"]);
    let f1 = commit_file(d, "b.txt", "b\n", "f1");
    let f2 = commit_file(d, "c.txt", "c\n", "f2");
    let range = refs::get_commits_in_range(&repo, "main", "feature").unwrap();
    assert_eq!(range.iter().map(|c| c.sha.clone()).collect::<Vec<_>>(), vec![f1, f2]);
    assert_eq!(range[0].summary, "f1");
    assert_eq!(refs::get_merge_base(&repo, "main", "feature").unwrap(), Some(base));
    assert!(!refs::do_merge_commits_exist_after_commit(&repo, None).unwrap());
}

// ---------------------------------------------------------------------------
// Stash
// ---------------------------------------------------------------------------

#[test]
fn stash_create_list_files_and_pop() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    write(d, "a.txt", "a changed\n");
    write(d, "u.txt", "untracked\n");

    let s = get_status(&repo);
    let untracked: Vec<_> = s
        .working_directory
        .files
        .iter()
        .filter(|f| f.status().kind == AppFileStatusKind::Untracked)
        .cloned()
        .collect();
    assert_eq!(untracked.len(), 1);
    assert!(stash::create_desktop_stash_entry(&repo, "main", &untracked).unwrap());
    assert!(get_status(&repo).working_directory.files.is_empty());
    assert!(!d.join("u.txt").exists());

    // A non-desktop stash should not appear in desktop entries.
    let stashes = stash::get_stashes(&repo).unwrap();
    assert_eq!(stashes.desktop_entries.len(), 1);
    assert_eq!(stashes.all_entries.len(), 1);
    let entry = &stashes.desktop_entries[0];
    assert_eq!(entry.branch_name, "main");
    assert!(entry.name.ends_with("stash@{0}"), "{}", entry.name);
    assert_eq!(
        stash::get_last_desktop_stash_entry_for_branch(&repo, "main").unwrap().unwrap().stash_sha,
        entry.stash_sha
    );
    assert!(stash::get_last_desktop_stash_entry_for_branch(&repo, "other").unwrap().is_none());

    let files = stash::get_stashed_files(&repo, &entry.stash_sha).unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f.path()).collect();
    assert_eq!(paths, ["a.txt", "u.txt"]);

    // The stashed diff of a file renders.
    let a = files.iter().find(|f| f.path() == "a.txt").unwrap();
    let diff = text_diff(gd_git::diff::get_commit_diff(&repo, a, &a.commitish, false).unwrap());
    assert!(diff.hunks[0].lines.iter().any(|l| l.text == "+a changed"));

    stash::pop_stash_entry(&repo, &entry.stash_sha).unwrap();
    assert_eq!(read(d, "a.txt"), "a changed\n");
    assert_eq!(read(d, "u.txt"), "untracked\n");
    assert!(stash::get_stashes(&repo).unwrap().all_entries.is_empty());
}

#[test]
fn stash_untracked_only_via_git_includes_third_parent() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    write(d, "a.txt", "changed\n");
    write(d, "only-untracked.txt", "u\n");
    git(d, &["stash", "push", "-q", "--include-untracked", "-m", "!!GitHub_Desktop<main>"]);
    let stashes = stash::get_stashes(&repo).unwrap();
    assert_eq!(stashes.desktop_entries.len(), 1);
    let entry = &stashes.desktop_entries[0];
    let files = stash::get_stashed_files(&repo, &entry.stash_sha).unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f.path()).collect();
    assert_eq!(paths, ["a.txt", "only-untracked.txt"]);

    stash::drop_stash_entry(&repo, &entry.stash_sha).unwrap();
    assert!(stash::get_stashes(&repo).unwrap().all_entries.is_empty());
}

#[test]
fn stash_empty_repo_has_no_entries() {
    let (_dir, repo) = setup_repo();
    let s = stash::get_stashes(&repo).unwrap();
    assert!(s.all_entries.is_empty());
}

// ---------------------------------------------------------------------------
// Network: clone, fetch, pull, push
// ---------------------------------------------------------------------------

#[test]
fn clone_push_fetch_pull_roundtrip() {
    let (dir, repo, bare_tmp, _) = setup_with_remote();
    let bare = bare_tmp.path();
    let d = dir.path();
    let opts = NetworkOptions::default();

    // Clone the bare remote.
    let target_parent = tempfile::tempdir().unwrap();
    let target = target_parent.path().join("cloned");
    let progress = Arc::new(Mutex::new(Vec::<f32>::new()));
    let collected = progress.clone();
    let sink = move |p: Progress| collected.lock().unwrap().push(p.value);
    network::clone(&bare.to_string_lossy(), &target, &CloneOptions::default(), Some(&sink), &opts).unwrap();
    assert!(target.join("README.md").exists());
    assert_eq!(progress.lock().unwrap().last().copied(), Some(1.0));
    configure(&target);
    let cloned = Repo::open(&target).unwrap();

    // Commit in the clone and push.
    commit_file(&target, "from-clone.txt", "hi\n", "From clone");
    network::push(&cloned, "origin", "main", None, &PushOptions::default(), None, &opts).unwrap();

    // Fetch in the original: behind by one.
    network::fetch(&repo, "origin", None, &opts).unwrap();
    let s = get_status(&repo);
    assert_eq!(s.branch_ahead_behind, Some(AheadBehind { ahead: 0, behind: 1 }));

    // Pull fast-forwards.
    network::pull(&repo, "origin", None, &opts).unwrap();
    assert!(d.join("from-clone.txt").exists());
    let s = get_status(&repo);
    assert_eq!(s.branch_ahead_behind, Some(AheadBehind { ahead: 0, behind: 0 }));

    // Publish a new branch with --set-upstream.
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit_file(d, "feat.txt", "f\n", "feat");
    network::push(
        &repo,
        "origin",
        "feat",
        None,
        &PushOptions {
            set_upstream: true,
            ..Default::default()
        },
        None,
        &opts,
    )
    .unwrap();
    let branches = refs::get_branches(&repo, &[]).unwrap();
    let feat = branches.iter().find(|b| b.name == "feat").unwrap();
    assert_eq!(feat.upstream.as_deref(), Some("origin/feat"));
    assert!(branches.iter().any(|b| b.name == "origin/feat"));

    // Tags to push.
    git(d, &["tag", "-a", "-m", "t", "v9"]);
    assert_eq!(refs::get_tags_to_push(&repo, "origin").unwrap(), vec!["v9".to_string()]);

    // Delete the remote branch.
    refs::delete_remote_branch(&repo, "origin", "feat", None).unwrap();
    git(d, &["fetch", "-q", "--prune", "origin"]);
    assert!(!refs::get_branches(&repo, &[]).unwrap().iter().any(|b| b.name == "origin/feat"));
    // Deleting again is tolerated.
    refs::delete_remote_branch(&repo, "origin", "feat", None).unwrap();

    // fetch_all works too.
    network::fetch_all(&repo, None, &opts).unwrap();
    assert!(network::ls_remote_check(&bare.to_string_lossy(), &opts).unwrap());
}

#[test]
fn push_rejected_when_behind() {
    let (dir, repo, bare_tmp, _) = setup_with_remote();
    let bare = bare_tmp.path();
    let d = dir.path();
    let other = tempfile::tempdir().unwrap();
    let other_path = other.path().join("c");
    git(other.path(), &["clone", "-q", &bare.to_string_lossy(), "c"]);
    configure(&other_path);
    commit_file(&other_path, "x.txt", "x\n", "x");
    git(&other_path, &["push", "-q", "origin", "main"]);

    commit_file(d, "y.txt", "y\n", "y");
    let err = network::push(&repo, "origin", "main", None, &PushOptions::default(), None, &NetworkOptions::default()).unwrap_err();
    assert_eq!(err.kind(), Some(gd_git::GitError::PushNotFastForward));
}

#[test]
fn clone_nonexistent_fails() {
    let target_parent = tempfile::tempdir().unwrap();
    let missing = target_parent.path().join("nope.git");
    let target = target_parent.path().join("dest");
    assert!(network::clone(&missing.to_string_lossy(), &target, &CloneOptions::default(), None, &NetworkOptions::default()).is_err());
}

// ---------------------------------------------------------------------------
// Multi-commit operations
// ---------------------------------------------------------------------------

/// main: base (f.txt = "base"); branch `theirs` sets f.txt = "theirs";
/// main then sets f.txt = "ours".
fn setup_conflicting_branches() -> (TempDir, Repo) {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "f.txt", "base\n", "base");
    git(d, &["checkout", "-q", "-b", "theirs"]);
    commit_file(d, "f.txt", "theirs\n", "their change");
    git(d, &["checkout", "-q", "main"]);
    commit_file(d, "f.txt", "ours\n", "our change");
    (dir, repo)
}

#[test]
fn merge_clean_and_up_to_date() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    git(d, &["checkout", "-q", "-b", "other"]);
    commit_file(d, "b.txt", "b\n", "other");
    git(d, &["checkout", "-q", "main"]);
    commit_file(d, "c.txt", "c\n", "main change");

    assert_eq!(multi::determine_merge_ability(&repo, "main", "other").unwrap(), MergeTreeResult::Clean);
    assert_eq!(multi::merge(&repo, "other", false).unwrap(), OperationResult::CompletedWithoutError);
    assert!(d.join("b.txt").exists());
    let tip = commit_by_sha(&repo, "HEAD");
    assert!(tip.is_merge_commit);
    assert_eq!(multi::merge(&repo, "other", false).unwrap(), OperationResult::AlreadyUpToDate);
}

#[test]
fn squash_merge_creates_single_commit() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    git(d, &["checkout", "-q", "-b", "other"]);
    commit_file(d, "b.txt", "b\n", "b");
    commit_file(d, "c.txt", "c\n", "c");
    git(d, &["checkout", "-q", "main"]);
    let before = git(d, &["rev-list", "--count", "HEAD"]);
    assert_eq!(multi::merge(&repo, "other", true).unwrap(), OperationResult::CompletedWithoutError);
    let after = git(d, &["rev-list", "--count", "HEAD"]);
    assert_eq!(before.parse::<u32>().unwrap() + 1, after.parse::<u32>().unwrap());
    assert!(!commit_by_sha(&repo, "HEAD").is_merge_commit);
    assert!(d.join("b.txt").exists() && d.join("c.txt").exists());
    assert!(!multi::is_squash_msg_set(&repo));
}

#[test]
fn merge_conflict_then_resolve_and_commit() {
    let (dir, repo) = setup_conflicting_branches();
    let d = dir.path();

    match multi::determine_merge_ability(&repo, "main", "theirs").unwrap() {
        MergeTreeResult::Conflicts { conflicted_files } => assert_eq!(conflicted_files, 1),
        other => panic!("expected conflicts, got {other:?}"),
    }

    assert_eq!(multi::merge(&repo, "theirs", false).unwrap(), OperationResult::ConflictsEncountered);
    assert!(multi::is_merge_head_set(&repo));
    assert_eq!(multi::get_merge_their_branch(&repo).as_deref(), Some("theirs"));

    let s = get_status(&repo);
    assert!(s.merge_head_found);
    assert!(s.do_conflicted_files_exist);
    let f = find(&s, "f.txt");
    assert_eq!(f.status().kind, AppFileStatusKind::Conflicted);
    let conflict = f.status().conflict.as_ref().unwrap();
    assert_eq!(conflict.entry.action, UnmergedEntrySummary::BothModified);
    assert!(conflict.conflict_marker_count.unwrap() > 0, "marker count {:?}", conflict.conflict_marker_count);
    assert!(f.status().is_conflict_with_markers());

    // Resolve in the editor.
    write(d, "f.txt", "resolved\n");
    let s = get_status(&repo);
    assert_eq!(find(&s, "f.txt").status().conflict.as_ref().unwrap().conflict_marker_count, Some(0));
    stage::create_merge_commit(&repo, &s.working_directory.files, &HashMap::new()).unwrap();
    assert!(!multi::is_merge_head_set(&repo));
    let tip = commit_by_sha(&repo, "HEAD");
    assert_eq!(tip.parent_shas.len(), 2);
    assert_eq!(git(d, &["show", "HEAD:f.txt"]), "resolved");
    assert!(get_status(&repo).working_directory.files.is_empty());
}

#[test]
fn merge_conflict_manual_resolution_theirs() {
    let (dir, repo) = setup_conflicting_branches();
    let d = dir.path();
    assert_eq!(multi::merge(&repo, "theirs", false).unwrap(), OperationResult::ConflictsEncountered);
    let s = get_status(&repo);
    let mut resolutions = HashMap::new();
    resolutions.insert("f.txt".to_string(), ManualConflictResolution::Theirs);
    stage::create_merge_commit(&repo, &s.working_directory.files, &resolutions).unwrap();
    assert_eq!(git(d, &["show", "HEAD:f.txt"]), "theirs");
    assert!(!multi::is_merge_head_set(&repo));
}

#[test]
fn merge_conflict_abort() {
    let (dir, repo) = setup_conflicting_branches();
    let d = dir.path();
    let before = head(d);
    assert_eq!(multi::merge(&repo, "theirs", false).unwrap(), OperationResult::ConflictsEncountered);
    multi::abort_merge(&repo).unwrap();
    assert!(!multi::is_merge_head_set(&repo));
    assert_eq!(head(d), before);
    assert_eq!(read(d, "f.txt"), "ours\n");
    assert!(get_status(&repo).working_directory.files.is_empty());
}

#[test]
fn rebase_clean() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "base.txt", "base\n", "base");
    git(d, &["checkout", "-q", "-b", "feature"]);
    commit_file(d, "feat.txt", "feat\n", "feature commit");
    git(d, &["checkout", "-q", "main"]);
    let main_tip = commit_file(d, "main.txt", "main\n", "main commit");

    let progress = Arc::new(Mutex::new(Vec::new()));
    let collected = progress.clone();
    let sink = move |p: Progress| collected.lock().unwrap().push(p);
    assert_eq!(multi::rebase(&repo, "main", "feature", Some(&sink)).unwrap(), OperationResult::CompletedWithoutError);
    assert_eq!(git(d, &["symbolic-ref", "--short", "HEAD"]), "feature");
    let tip = commit_by_sha(&repo, "HEAD");
    assert_eq!(tip.summary, "feature commit");
    assert_eq!(tip.parent_shas, vec![main_tip]);
    assert!(d.join("main.txt").exists() && d.join("feat.txt").exists());
}

#[test]
fn rebase_conflict_state_and_abort() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "f.txt", "base\n", "base");
    git(d, &["checkout", "-q", "-b", "feature"]);
    let feature_tip = commit_file(d, "f.txt", "feature\n", "feature change");
    git(d, &["checkout", "-q", "main"]);
    let main_tip = commit_file(d, "f.txt", "main\n", "main change");

    assert_eq!(multi::rebase(&repo, "main", "feature", None).unwrap(), OperationResult::ConflictsEncountered);
    let state = multi::get_rebase_internal_state(&repo).expect("rebase in progress");
    assert_eq!(state.target_branch, "feature");
    assert_eq!(state.original_branch_tip, feature_tip);
    assert_eq!(state.base_branch_tip, main_tip);

    let s = get_status(&repo);
    assert!(s.rebase_internal_state.is_some());
    assert_eq!(find(&s, "f.txt").status().kind, AppFileStatusKind::Conflicted);

    multi::abort_rebase(&repo).unwrap();
    assert!(multi::get_rebase_internal_state(&repo).is_none());
    assert_eq!(git(d, &["symbolic-ref", "--short", "HEAD"]), "feature");
    assert_eq!(head(d), feature_tip);
}

#[test]
fn rebase_conflict_resolve_and_continue() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "f.txt", "base\n", "base");
    git(d, &["checkout", "-q", "-b", "feature"]);
    commit_file(d, "f.txt", "feature\n", "feature change");
    git(d, &["checkout", "-q", "main"]);
    let main_tip = commit_file(d, "f.txt", "main\n", "main change");

    assert_eq!(multi::rebase(&repo, "main", "feature", None).unwrap(), OperationResult::ConflictsEncountered);
    write(d, "f.txt", "merged\n");
    let s = get_status(&repo);
    assert_eq!(multi::continue_rebase(&repo, &s.working_directory.files, None).unwrap(), OperationResult::CompletedWithoutError);
    assert!(multi::get_rebase_internal_state(&repo).is_none());
    assert_eq!(git(d, &["symbolic-ref", "--short", "HEAD"]), "feature");
    let tip = commit_by_sha(&repo, "HEAD");
    assert_eq!(tip.parent_shas, vec![main_tip]);
    assert_eq!(git(d, &["show", "HEAD:f.txt"]), "merged");
}

#[test]
fn cherry_pick_commit() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    git(d, &["checkout", "-q", "-b", "src"]);
    let picked = commit_file(d, "x.txt", "x\n", "Add x");
    commit_file(d, "y.txt", "y\n", "Add y");
    git(d, &["checkout", "-q", "main"]);

    let commit = commit_by_sha(&repo, &picked);
    assert_eq!(multi::cherry_pick(&repo, &[one_line(&commit)], None).unwrap(), OperationResult::CompletedWithoutError);
    assert!(d.join("x.txt").exists());
    assert!(!d.join("y.txt").exists());
    assert_eq!(commit_by_sha(&repo, "HEAD").summary, "Add x");
    assert!(!multi::is_cherry_pick_head_found(&repo));
}

#[test]
fn cherry_pick_conflict_and_abort() {
    let (dir, repo) = setup_conflicting_branches();
    let d = dir.path();
    let theirs_tip = git(d, &["rev-parse", "theirs"]);
    let before = head(d);
    let commit = commit_by_sha(&repo, &theirs_tip);
    assert_eq!(multi::cherry_pick(&repo, &[one_line(&commit)], None).unwrap(), OperationResult::ConflictsEncountered);
    assert!(multi::is_cherry_pick_head_found(&repo));
    assert!(get_status(&repo).is_cherry_picking_head_found);
    multi::abort_cherry_pick(&repo).unwrap();
    assert!(!multi::is_cherry_pick_head_found(&repo));
    assert_eq!(head(d), before);
}

#[test]
fn cherry_pick_conflict_and_continue() {
    let (dir, repo) = setup_conflicting_branches();
    let d = dir.path();
    let theirs_tip = git(d, &["rev-parse", "theirs"]);
    let commit = commit_by_sha(&repo, &theirs_tip);
    assert_eq!(multi::cherry_pick(&repo, &[one_line(&commit)], None).unwrap(), OperationResult::ConflictsEncountered);
    write(d, "f.txt", "both\n");
    let s = get_status(&repo);
    assert_eq!(multi::continue_cherry_pick(&repo, &s.working_directory.files).unwrap(), OperationResult::CompletedWithoutError);
    assert!(!multi::is_cherry_pick_head_found(&repo));
    assert_eq!(git(d, &["show", "HEAD:f.txt"]), "both");
    assert_eq!(commit_by_sha(&repo, "HEAD").summary, "their change");
}

#[test]
fn revert_commit_creates_inverse_commit() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "one\n", "base");
    let change = commit_file(d, "a.txt", "one\ntwo\n", "Add two");
    let commit = commit_by_sha(&repo, &change);
    assert_eq!(multi::revert_commit(&repo, &commit).unwrap(), OperationResult::CompletedWithoutError);
    assert_eq!(read(d, "a.txt"), "one\n");
    let tip = commit_by_sha(&repo, "HEAD");
    assert!(tip.summary.starts_with("Revert"), "{}", tip.summary);
    assert_eq!(tip.parent_shas, vec![change]);
}

#[test]
fn squash_three_commits_into_one() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let c0 = commit_file(d, "base.txt", "base\n", "base");
    let c1 = commit_file(d, "one.txt", "1\n", "one");
    let c2 = commit_file(d, "two.txt", "2\n", "two");
    let c3 = commit_file(d, "three.txt", "3\n", "three");

    let onto = one_line(&commit_by_sha(&repo, &c1));
    let to_squash = vec![one_line(&commit_by_sha(&repo, &c2)), one_line(&commit_by_sha(&repo, &c3))];
    let result = multi::squash(&repo, &to_squash, &onto, Some(&c0), "Squashed commit\n\nAll three files", None).unwrap();
    assert_eq!(result, OperationResult::CompletedWithoutError);

    let since = glog::get_commits(&repo, Some(&format!("{c0}..HEAD")), None, None, &[]).unwrap();
    assert_eq!(since.len(), 1, "{:?}", since.iter().map(|c| &c.summary).collect::<Vec<_>>());
    assert_eq!(since[0].summary, "Squashed commit");
    assert_eq!(since[0].body.trim(), "All three files");
    assert_eq!(since[0].parent_shas, vec![c0]);
    let files = git(d, &["show", "--name-only", "--format=", "HEAD"]);
    let mut files: Vec<&str> = files.lines().collect();
    files.sort();
    assert_eq!(files, ["one.txt", "three.txt", "two.txt"]);
    assert!(multi::get_rebase_internal_state(&repo).is_none());
}

#[test]
fn squash_rejects_invalid_input() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let c0 = commit_file(d, "a.txt", "a\n", "a");
    let c1 = commit_file(d, "b.txt", "b\n", "b");
    let onto = one_line(&commit_by_sha(&repo, &c1));
    assert!(multi::squash(&repo, &[], &onto, Some(&c0), "m", None).is_err());
    assert!(multi::squash(&repo, &[onto.clone()], &onto, Some(&c0), "m", None).is_err());
}

#[test]
fn reorder_moves_commit_before_another() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let c0 = commit_file(d, "base.txt", "base\n", "base");
    let c1 = commit_file(d, "a.txt", "a\n", "one");
    commit_file(d, "b.txt", "b\n", "two");
    let c3 = commit_file(d, "c.txt", "c\n", "three");

    let to_move = vec![one_line(&commit_by_sha(&repo, &c3))];
    let before = one_line(&commit_by_sha(&repo, &c1));
    let result = multi::reorder(&repo, &to_move, Some(&before), Some(&c0), None).unwrap();
    assert_eq!(result, OperationResult::CompletedWithoutError);

    let since = glog::get_commits(&repo, Some(&format!("{c0}..HEAD")), None, None, &[]).unwrap();
    let summaries: Vec<&str> = since.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(summaries, ["two", "one", "three"]);

    // Move "three" back to the top (before = None).
    let three = since.iter().find(|c| c.summary == "three").unwrap();
    let result = multi::reorder(&repo, &[one_line(three)], None, Some(&c0), None).unwrap();
    assert_eq!(result, OperationResult::CompletedWithoutError);
    let since = glog::get_commits(&repo, Some(&format!("{c0}..HEAD")), None, None, &[]).unwrap();
    let summaries: Vec<&str> = since.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(summaries, ["three", "two", "one"]);
}

#[test]
fn undo_commit_keeps_changes() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let first = commit_file(d, "a.txt", "1\n", "one");
    let second = commit_file(d, "b.txt", "2\n", "two");
    multi::undo_commit(&repo, &commit_by_sha(&repo, &second)).unwrap();
    assert_eq!(head(d), first);
    let s = get_status(&repo);
    assert_eq!(find(&s, "b.txt").status().kind, AppFileStatusKind::New);
}

#[test]
fn undo_root_commit_leaves_unborn_branch() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    let root = commit_file(d, "a.txt", "1\n", "root");
    multi::undo_commit(&repo, &commit_by_sha(&repo, &root)).unwrap();
    assert_eq!(
        refs::get_tip(&repo, &[]).unwrap(),
        Tip::Unborn {
            ref_name: "main".into()
        }
    );
    let s = get_status(&repo);
    assert_eq!(find(&s, "a.txt").status().kind, AppFileStatusKind::New);
}

// ---------------------------------------------------------------------------
// Misc: init, gitignore, worktrees, config, submodules
// ---------------------------------------------------------------------------

#[test]
fn init_creates_repository_with_default_branch() {
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("new-repo");
    misc::init(&path, "trunk").unwrap();
    configure(&path);
    let repo = Repo::open(&path).unwrap();
    assert_eq!(
        refs::get_tip(&repo, &[]).unwrap(),
        Tip::Unborn {
            ref_name: "trunk".into()
        }
    );
    write(&path, "README.md", "# hi\n");
    misc::create_initial_commit(&repo, "Initial commit\n").unwrap();
    assert_eq!(commit_by_sha(&repo, "HEAD").summary, "Initial commit");
}

#[test]
fn ignore_path_and_extension() {
    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    write(d, "secret.txt", "s\n");
    write(d, "debug.log", "l\n");
    write(d, "weird[1].txt", "w\n");

    misc::ignore_path(&repo, "secret.txt").unwrap();
    misc::ignore_path(&repo, "weird[1].txt").unwrap();
    misc::ignore_extension(&repo, ".log").unwrap();
    let gitignore = misc::read_gitignore(&repo).unwrap().unwrap();
    assert!(gitignore.lines().any(|l| l == "secret.txt"));
    assert!(gitignore.lines().any(|l| l == "*.log"));

    let s = get_status(&repo);
    let paths: Vec<&str> = s.working_directory.files.iter().map(|f| f.path()).collect();
    assert_eq!(paths, [".gitignore"]);

    // Ignoring the same path twice doesn't duplicate the entry.
    misc::ignore_path(&repo, "secret.txt").unwrap();
    let gitignore = misc::read_gitignore(&repo).unwrap().unwrap();
    assert_eq!(gitignore.lines().filter(|l| *l == "secret.txt").count(), 1);

    // Ignoring a tracked file untracks it.
    misc::ignore_path(&repo, "a.txt").unwrap();
    let s = get_status(&repo);
    assert_eq!(find(&s, "a.txt").status().kind, AppFileStatusKind::Deleted);
    assert!(d.join("a.txt").exists());

    misc::save_gitignore(&repo, "").unwrap();
    assert!(misc::read_gitignore(&repo).unwrap().is_none());
}

#[test]
fn worktrees_list_add_remove() {
    let (dir, repo) = setup_repo();
    commit_file(dir.path(), "a.txt", "a\n", "base");
    let worktrees = misc::list_worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), 1);
    assert!(worktrees[0].is_main);
    assert_eq!(worktrees[0].branch.as_deref(), Some("main"));

    let wt_parent = tempfile::tempdir().unwrap();
    let wt_path = wt_parent.path().join("wt");
    misc::add_worktree(&repo, &wt_path, None, Some("wt-branch")).unwrap();
    let worktrees = misc::list_worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), 2);
    assert!(!worktrees[1].is_main);
    assert_eq!(worktrees[1].branch.as_deref(), Some("wt-branch"));
    assert!(wt_path.join("a.txt").exists());

    // The linked worktree resolves its own git dir.
    let wt_repo = Repo::open(&wt_path).unwrap();
    assert!(!wt_repo.git_dir.ends_with(".git"));
    let s = get_status(&wt_repo);
    assert_eq!(s.current_branch.as_deref(), Some("wt-branch"));

    misc::remove_worktree(&repo, &wt_path, false).unwrap();
    assert_eq!(misc::list_worktrees(&repo).unwrap().len(), 1);
}

#[test]
fn worktree_paths_match_repo_paths_and_move() {
    let (dir, repo) = setup_repo();
    commit_file(dir.path(), "a.txt", "a\n", "base");
    let parent = tempfile::tempdir().unwrap();
    let wt_path = parent.path().join("feature-wt");
    misc::add_worktree(&repo, &wt_path, None, Some("feature")).unwrap();

    // Listed paths use the platform's separators and match the path the
    // worktree's own `Repo` resolves to, so the UI can tell which is current.
    let wt_repo = Repo::open(&wt_path).unwrap();
    let worktrees = misc::list_worktrees(&repo).unwrap();
    assert!(worktrees[0].is_at(&repo.workdir), "{:?} vs {:?}", worktrees[0].path, repo.workdir);
    assert!(worktrees[1].is_at(&wt_repo.workdir), "{:?} vs {:?}", worktrees[1].path, wt_repo.workdir);
    assert_eq!(worktrees[1].display_name(), "feature-wt");
    assert_eq!(worktrees[1].description(), "feature");

    let moved = parent.path().join("renamed-wt");
    misc::move_worktree(&repo, &wt_path, &moved).unwrap();
    let worktrees = misc::list_worktrees(&repo).unwrap();
    assert_eq!(worktrees[1].display_name(), "renamed-wt");
    assert!(moved.join("a.txt").exists());
    assert!(!wt_path.exists());
}

#[test]
fn missing_worktree_is_prunable_and_removable() {
    let (dir, repo) = setup_repo();
    commit_file(dir.path(), "a.txt", "a\n", "base");
    let parent = tempfile::tempdir().unwrap();
    let wt_path = parent.path().join("gone");
    misc::add_worktree(&repo, &wt_path, None, Some("gone-branch")).unwrap();
    std::fs::remove_dir_all(&wt_path).unwrap();

    let worktrees = misc::list_worktrees(&repo).unwrap();
    assert!(worktrees[1].is_prunable);
    // Git still considers the branch checked out until the worktree is removed.
    assert_eq!(worktrees[1].branch.as_deref(), Some("gone-branch"));

    misc::remove_worktree(&repo, &wt_path, false).unwrap();
    assert_eq!(misc::list_worktrees(&repo).unwrap().len(), 1);
}

#[test]
fn config_values() {
    let (_dir, repo) = setup_repo();
    gd_git::config::set_config_value(&repo, "desktop.test", "value one").unwrap();
    assert_eq!(gd_git::config::get_config_value(&repo, "desktop.test", true).unwrap().as_deref(), Some("value one"));
    gd_git::config::remove_config_value(&repo, "desktop.test").unwrap();
    assert_eq!(gd_git::config::get_config_value(&repo, "desktop.test", true).unwrap(), None);
    // Removing a missing key is not an error.
    gd_git::config::remove_config_value(&repo, "desktop.test").unwrap();
    let identity = gd_git::config::get_identity(Some(&repo));
    assert_eq!(identity.name.as_deref(), Some("Test User"));
    assert_eq!(identity.email.as_deref(), Some("test@example.com"));
}

#[test]
fn submodules_listed_and_diffed() {
    let (sub_dir, _sub_repo) = setup_repo();
    let sub_first = commit_file(sub_dir.path(), "lib.txt", "1\n", "lib 1");

    let (dir, repo) = setup_repo();
    let d = dir.path();
    commit_file(d, "a.txt", "a\n", "base");
    git(
        d,
        &["-c", "protocol.file.allow=always", "submodule", "add", "-q", &sub_dir.path().to_string_lossy(), "vendor/lib"],
    );
    git(d, &["commit", "-q", "-m", "add submodule"]);

    let subs = gd_git::submodule::list_submodules(&repo).unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0].path, "vendor/lib");
    assert_eq!(subs[0].sha, sub_first);

    // Move the submodule to a new commit.
    let sub_checkout = d.join("vendor/lib");
    configure(&sub_checkout);
    let sub_second = commit_file(&sub_checkout, "lib.txt", "2\n", "lib 2");
    let s = get_status(&repo);
    let f = find(&s, "vendor/lib");
    assert_eq!(f.status().kind, AppFileStatusKind::Modified);
    assert!(f.status().submodule_status.unwrap().commit_changed);
    match get_working_directory_diff(&repo, f, false).unwrap() {
        Diff::Submodule(sm) => {
            assert_eq!(sm.path, "vendor/lib");
            assert_eq!(sm.old_sha.as_deref(), Some(sub_first.as_str()));
            assert_eq!(sm.new_sha.as_deref(), Some(sub_second.as_str()));
        }
        other => panic!("expected submodule diff, got {other:?}"),
    }
}
