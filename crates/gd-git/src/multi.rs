//! Port of `lib/git/merge.ts`, `merge-tree.ts`, `rebase.ts`, `cherry-pick.ts`,
//! `revert.ts`, `squash.ts` and `reorder.ts`: multi-commit operations and
//! detection of in-progress operation state.

use crate::core::{git, git_with, Error, GitOptions, Result};
use crate::error::GitError;
use crate::log::get_commits;
use crate::progress::ProgressSink;
use crate::repo::Repo;
use gd_models::*;
use regex::Regex;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// State detection
// ---------------------------------------------------------------------------

pub fn is_merge_head_set(repo: &Repo) -> bool {
    repo.git_file("MERGE_HEAD").exists()
}

pub fn is_squash_msg_set(repo: &Repo) -> bool {
    repo.git_file("SQUASH_MSG").exists()
}

pub fn is_cherry_pick_head_found(repo: &Repo) -> bool {
    repo.git_file("CHERRY_PICK_HEAD").exists()
}

pub fn is_revert_head_found(repo: &Repo) -> bool {
    repo.git_file("REVERT_HEAD").exists()
}

pub fn is_rebase_head_set(repo: &Repo) -> bool {
    repo.git_file("REBASE_HEAD").exists() || repo.git_file("rebase-merge").is_dir() || repo.git_file("rebase-apply").is_dir()
}

/// Read details of an in-progress rebase.
pub fn get_rebase_internal_state(repo: &Repo) -> Option<RebaseInternalState> {
    if !is_rebase_head_set(repo) {
        return None;
    }
    let dir = if repo.git_file("rebase-merge").is_dir() {
        repo.git_file("rebase-merge")
    } else {
        repo.git_file("rebase-apply")
    };
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok().map(|s| s.trim().to_string());
    let original_branch_tip = read("orig-head")?;
    let target_branch = read("head-name")?;
    let target_branch = target_branch.strip_prefix("refs/heads/").unwrap_or(&target_branch).to_string();
    let base_branch_tip = read("onto")?;
    Some(RebaseInternalState {
        target_branch,
        base_branch_tip,
        original_branch_tip,
    })
}

/// The branch being merged in, read from MERGE_MSG ("Merge branch 'x'").
pub fn get_merge_their_branch(repo: &Repo) -> Option<String> {
    let msg = std::fs::read_to_string(repo.git_file("MERGE_MSG")).ok()?;
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Merge (?:remote-tracking )?branch '([^']+)'").unwrap());
    RE.captures(msg.lines().next()?).map(|m| m[1].to_string())
}

/// Progress of a rebase from `.git/rebase-merge/{msgnum,end}`.
pub fn get_rebase_progress(repo: &Repo) -> Option<(usize, usize)> {
    let dir = repo.git_file("rebase-merge");
    let num = std::fs::read_to_string(dir.join("msgnum")).ok()?.trim().parse().ok()?;
    let end = std::fs::read_to_string(dir.join("end")).ok()?.trim().parse().ok()?;
    Some((num, end))
}

// ---------------------------------------------------------------------------
// Merge
// ---------------------------------------------------------------------------

/// Merge `branch` into the current branch.
pub fn merge(repo: &Repo, branch: &str, is_squash: bool) -> Result<OperationResult> {
    let mut args = vec!["merge"];
    if is_squash {
        args.push("--squash");
    }
    args.push("--");
    args.push(branch);
    let out = git_with(
        args,
        &repo.workdir,
        "merge",
        GitOptions {
            expected_errors: &[GitError::MergeConflicts],
            ..Default::default()
        },
    )?;
    if out.git_error == Some(GitError::MergeConflicts) {
        return Ok(OperationResult::ConflictsEncountered);
    }
    if is_squash {
        // A squash merge stages changes; commit them with the prepared message.
        let commit = git_with(
            ["commit", "--no-edit"],
            &repo.workdir,
            "createSquashMergeCommit",
            GitOptions {
                expected_errors: &[GitError::NothingToCommit],
                success_exit_codes: Some(&[0, 1]),
                ..Default::default()
            },
        )?;
        if commit.exit_code != 0 {
            return Ok(OperationResult::AlreadyUpToDate);
        }
    }
    let text = out.stdout_str();
    if text.contains("Already up to date") || text.contains("Already up-to-date") {
        return Ok(OperationResult::AlreadyUpToDate);
    }
    Ok(OperationResult::CompletedWithoutError)
}

pub fn abort_merge(repo: &Repo) -> Result<()> {
    git(["merge", "--abort"], &repo.workdir, "abortMerge")?;
    Ok(())
}

/// Predict whether merging `their` into `ours` would conflict, using
/// `git merge-tree --write-tree` (git ≥ 2.38).
pub fn determine_merge_ability(repo: &Repo, ours: &str, theirs: &str) -> Result<MergeTreeResult> {
    let out = git_with(
        ["merge-tree", "--write-tree", "--name-only", "--no-messages", "-z", ours, theirs],
        &repo.workdir,
        "mergeTree",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128, 129]),
            ..Default::default()
        },
    )?;
    match out.exit_code {
        0 => Ok(MergeTreeResult::Clean),
        1 => {
            let text = out.stdout_str();
            // First entry is the tree OID, then conflicted file names.
            let conflicted: HashSet<&str> = text.split('\0').skip(1).filter(|s| !s.is_empty()).collect();
            Ok(MergeTreeResult::Conflicts {
                conflicted_files: conflicted.len(),
            })
        }
        _ => Ok(MergeTreeResult::Invalid),
    }
}

// ---------------------------------------------------------------------------
// Rebase
// ---------------------------------------------------------------------------

fn rebase_result_from(out: &crate::core::GitOutput) -> OperationResult {
    if out.exit_code == 0 {
        return OperationResult::CompletedWithoutError;
    }
    let all = format!("{}\n{}", out.stdout_str(), out.stderr);
    if all.contains("CONFLICT") || matches!(out.git_error, Some(GitError::RebaseConflicts | GitError::MergeConflicts)) || all.contains("could not apply") {
        return OperationResult::ConflictsEncountered;
    }
    if matches!(out.git_error, Some(GitError::UnresolvedConflicts)) {
        return OperationResult::OutstandingFilesNotStaged;
    }
    OperationResult::Error
}

fn rebase_progress_reporter<'a>(kind: ProgressKind, title: &'a str, progress: Option<&'a ProgressSink>) -> impl FnMut(&str) + 'a {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Rebasing \((\d+)/(\d+)\)").unwrap());
    move |line: &str| {
        if let (Some(sink), Some(m)) = (progress, RE.captures(line)) {
            let n: f32 = m[1].parse().unwrap_or(0.0);
            let total: f32 = m[2].parse().unwrap_or(1.0);
            sink(Progress::new(kind, title, n / total.max(1.0)).with_description(format!("Commit {} of {}", &m[1], &m[2])));
        }
    }
}

fn editor_env(editor: Option<&str>) -> Vec<(OsString, OsString)> {
    vec![("GIT_EDITOR".into(), editor.unwrap_or(":").into())]
}

const REBASE_EXPECTED: &[GitError] = &[GitError::RebaseConflicts, GitError::MergeConflicts, GitError::UnresolvedConflicts];
const REBASE_SUCCESS: &[i32] = &[0, 1];

/// Rebase `target` onto `base`.
pub fn rebase(repo: &Repo, base: &str, target: &str, progress: Option<&ProgressSink>) -> Result<OperationResult> {
    let title = format!("Rebasing {target} onto {base}");
    let mut on_line = rebase_progress_reporter(ProgressKind::Rebase, &title, progress);
    let out = git_with(
        ["-c", "rebase.backend=merge", "rebase", "--", base, target],
        &repo.workdir,
        "rebase",
        GitOptions {
            env: editor_env(None),
            expected_errors: REBASE_EXPECTED,
            success_exit_codes: Some(REBASE_SUCCESS),
            on_stderr_line: Some(&mut on_line),
            ..Default::default()
        },
    )?;
    Ok(rebase_result_from(&out))
}

pub fn abort_rebase(repo: &Repo) -> Result<()> {
    git(["rebase", "--abort"], &repo.workdir, "abortRebase")?;
    Ok(())
}

/// Stage the given files and continue the rebase. If nothing remains to
/// commit for the current step, skip it (like Desktop).
pub fn continue_rebase(repo: &Repo, files: &[WorkingDirectoryFileChange], progress: Option<&ProgressSink>) -> Result<OperationResult> {
    let tracked: Vec<WorkingDirectoryFileChange> = files.iter().filter(|f| f.status().kind != AppFileStatusKind::Untracked).cloned().collect();
    crate::stage::stage_files(repo, &tracked)?;

    let status = crate::status::get_status(repo, true)?;
    let nothing_to_commit = status
        .as_ref()
        .map(|s| s.working_directory.files.iter().all(|f| f.status().kind == AppFileStatusKind::Untracked))
        .unwrap_or(false);

    let title = "Continuing rebase".to_string();
    let mut on_line = rebase_progress_reporter(ProgressKind::Rebase, &title, progress);
    let args: &[&str] = if nothing_to_commit { &["rebase", "--skip"] } else { &["rebase", "--continue"] };
    let out = git_with(
        args,
        &repo.workdir,
        "continueRebase",
        GitOptions {
            env: editor_env(None),
            expected_errors: REBASE_EXPECTED,
            success_exit_codes: Some(REBASE_SUCCESS),
            on_stderr_line: Some(&mut on_line),
            ..Default::default()
        },
    )?;
    Ok(rebase_result_from(&out))
}

/// A path as one single-quoted `sh` word (forward slashes). Single quotes
/// keep `$`, backticks and `"` in the temp directory path literal.
fn sh_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// One rebase todo line. The SHA must be a full object id: the todo file is
/// a script git executes (`exec` lines run shell commands), so nothing that
/// isn't a commit id may end up there. The summary is only a comment for
/// humans; line breaks are flattened so it can't start a new instruction.
fn todo_line(action: &str, sha: &str, summary: &str) -> Result<String> {
    let valid = matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid {
        return Err(Error::Other(format!("Unexpected commit id in rebase plan: {sha:?}")));
    }
    let summary: String = summary.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    Ok(format!("{action} {sha} {summary}\n"))
}

/// Run an interactive rebase with a generated todo list.
fn rebase_interactive(
    repo: &Repo,
    todo: &str,
    last_retained_commit_ref: Option<&str>,
    commit_message: Option<&str>,
    kind: ProgressKind,
    title: &str,
    progress: Option<&ProgressSink>,
) -> Result<OperationResult> {
    let dir = tempfile::tempdir()?;
    let todo_path = dir.path().join("todo");
    std::fs::write(&todo_path, todo)?;
    let message_path = dir.path().join("message");
    let editor = match commit_message {
        Some(m) if !m.trim().is_empty() => {
            std::fs::write(&message_path, m)?;
            Some(format!("cat {} >", sh_path(&message_path)))
        }
        _ => None,
    };
    // Via the environment, not `-c sequence.editor`: git prefers
    // GIT_SEQUENCE_EDITOR over the config, so a user's own setting would
    // otherwise replace our todo (squash/reorder silently doing nothing).
    let seq_editor = format!("cat {} >", sh_path(&todo_path));
    let reference = last_retained_commit_ref.unwrap_or("--root");
    let mut on_line = rebase_progress_reporter(kind, title, progress);
    let mut env = editor_env(editor.as_deref());
    env.push(("GIT_SEQUENCE_EDITOR".into(), seq_editor.into()));
    let out = git_with(
        ["-c", "rebase.backend=merge", "rebase", "-i", reference],
        &repo.workdir,
        "rebaseInteractive",
        GitOptions {
            env,
            expected_errors: REBASE_EXPECTED,
            success_exit_codes: Some(REBASE_SUCCESS),
            on_stderr_line: Some(&mut on_line),
            ..Default::default()
        },
    )?;
    Ok(rebase_result_from(&out))
}

fn commits_since(repo: &Repo, last_retained_commit_ref: Option<&str>) -> Result<Vec<Commit>> {
    let range = last_retained_commit_ref.map(|r| format!("{r}..HEAD"));
    let commits = get_commits(repo, Some(range.as_deref().unwrap_or("HEAD")), None, None, &[])?;
    Ok(commits)
}

/// Squash `to_squash` onto `squash_onto`. Port of `squash`.
pub fn squash(
    repo: &Repo,
    to_squash: &[CommitOneLine],
    squash_onto: &CommitOneLine,
    last_retained_commit_ref: Option<&str>,
    commit_message: &str,
    progress: Option<&ProgressSink>,
) -> Result<OperationResult> {
    if to_squash.is_empty() {
        return Err(Error::Other("No commits provided to squash.".into()));
    }
    let to_squash_shas: HashSet<&str> = to_squash.iter().map(|c| c.sha.as_str()).collect();
    if to_squash_shas.contains(squash_onto.sha.as_str()) {
        return Err(Error::Other("The commits to squash cannot contain the commit to squash onto.".into()));
    }
    let commits = commits_since(repo, last_retained_commit_ref)?;
    if commits.is_empty() {
        return Err(Error::Other("Could not find commits in log for last retained commit ref.".into()));
    }
    let mut todo = String::new();
    let mut found_onto = false;
    let mut replay_at_squash: Vec<&Commit> = Vec::new();
    let mut replay_after: Vec<&Commit> = Vec::new();
    for commit in commits.iter().rev() {
        if to_squash_shas.contains(commit.sha.as_str()) {
            if found_onto {
                todo.push_str(&todo_line("squash", &commit.sha, &commit.summary)?);
            } else {
                replay_at_squash.push(commit);
            }
            continue;
        }
        if commit.sha == squash_onto.sha {
            found_onto = true;
            replay_at_squash.push(commit);
            for (j, c) in replay_at_squash.iter().enumerate() {
                let action = if j == 0 { "pick" } else { "squash" };
                todo.push_str(&todo_line(action, &c.sha, &c.summary)?);
            }
            continue;
        }
        if found_onto {
            replay_after.push(commit);
            continue;
        }
        todo.push_str(&todo_line("pick", &commit.sha, &commit.summary)?);
    }
    for c in replay_after {
        todo.push_str(&todo_line("pick", &c.sha, &c.summary)?);
    }
    if !found_onto {
        return Err(Error::Other("The commit to squash onto was not in the log.".into()));
    }
    rebase_interactive(repo, &todo, last_retained_commit_ref, Some(commit_message), ProgressKind::Squash, "Squashing commits", progress)
}

/// Move `to_move` before `before` (or to the top when `None`). Port of
/// `reorder`.
pub fn reorder(
    repo: &Repo,
    to_move: &[CommitOneLine],
    before: Option<&CommitOneLine>,
    last_retained_commit_ref: Option<&str>,
    progress: Option<&ProgressSink>,
) -> Result<OperationResult> {
    let move_shas: HashSet<&str> = to_move.iter().map(|c| c.sha.as_str()).collect();
    let commits = commits_since(repo, last_retained_commit_ref)?;
    // Order the moved commits oldest-first, as they appear in history.
    let moved: Vec<&Commit> = commits.iter().rev().filter(|c| move_shas.contains(c.sha.as_str())).collect();
    let mut todo = String::new();
    let mut placed = false;
    for commit in commits.iter().rev() {
        if move_shas.contains(commit.sha.as_str()) {
            continue;
        }
        if let Some(b) = before {
            if commit.sha == b.sha {
                for m in &moved {
                    todo.push_str(&todo_line("pick", &m.sha, &m.summary)?);
                }
                placed = true;
            }
        }
        todo.push_str(&todo_line("pick", &commit.sha, &commit.summary)?);
    }
    if !placed {
        for m in &moved {
            todo.push_str(&todo_line("pick", &m.sha, &m.summary)?);
        }
    }
    rebase_interactive(repo, &todo, last_retained_commit_ref, None, ProgressKind::Reorder, "Reordering commits", progress)
}

// ---------------------------------------------------------------------------
// Cherry-pick
// ---------------------------------------------------------------------------

fn cherry_pick_result(out: &crate::core::GitOutput) -> OperationResult {
    if out.exit_code == 0 {
        return OperationResult::CompletedWithoutError;
    }
    let all = format!("{}\n{}", out.stdout_str(), out.stderr);
    if all.contains("CONFLICT") || all.contains("after resolving the conflicts") || matches!(out.git_error, Some(GitError::MergeConflicts)) {
        return OperationResult::ConflictsEncountered;
    }
    if matches!(out.git_error, Some(GitError::UnresolvedConflicts)) {
        return OperationResult::OutstandingFilesNotStaged;
    }
    OperationResult::Error
}

/// Cherry-pick commits (oldest first) onto the current branch.
pub fn cherry_pick(repo: &Repo, commits: &[CommitOneLine], progress: Option<&ProgressSink>) -> Result<OperationResult> {
    if let Some(sink) = progress {
        sink(Progress::new(ProgressKind::CherryPick, "Cherry-picking commits", 0.0));
    }
    let mut args: Vec<String> = vec!["cherry-pick".into()];
    args.extend(commits.iter().map(|c| c.sha.clone()));
    args.push("--keep-redundant-commits".into());
    args.push("-m".into());
    args.push("1".into());
    let out = git_with(
        &args,
        &repo.workdir,
        "cherryPick",
        GitOptions {
            env: editor_env(None),
            expected_errors: &[GitError::MergeConflicts, GitError::UnresolvedConflicts],
            success_exit_codes: Some(&[0, 1]),
            ..Default::default()
        },
    )?;
    Ok(cherry_pick_result(&out))
}

pub fn continue_cherry_pick(repo: &Repo, files: &[WorkingDirectoryFileChange]) -> Result<OperationResult> {
    let tracked: Vec<WorkingDirectoryFileChange> = files.iter().filter(|f| f.status().kind != AppFileStatusKind::Untracked).cloned().collect();
    crate::stage::stage_files(repo, &tracked)?;
    if !is_cherry_pick_head_found(repo) {
        return Ok(OperationResult::CompletedWithoutError);
    }
    // If the resolution produced no changes, commit an empty commit like Desktop.
    let status = crate::status::get_status(repo, true)?;
    let empty = status
        .as_ref()
        .map(|s| s.working_directory.files.iter().all(|f| f.status().kind == AppFileStatusKind::Untracked))
        .unwrap_or(false);
    if empty {
        git_with(
            ["commit", "--allow-empty"],
            &repo.workdir,
            "continueCherryPickEmpty",
            GitOptions {
                env: editor_env(None),
                ..Default::default()
            },
        )?;
    }
    let out = git_with(
        ["cherry-pick", "--continue"],
        &repo.workdir,
        "continueCherryPick",
        GitOptions {
            env: editor_env(None),
            expected_errors: &[GitError::MergeConflicts, GitError::UnresolvedConflicts],
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 && !is_cherry_pick_head_found(repo) {
        return Ok(OperationResult::CompletedWithoutError);
    }
    Ok(cherry_pick_result(&out))
}

pub fn abort_cherry_pick(repo: &Repo) -> Result<()> {
    git(["cherry-pick", "--abort"], &repo.workdir, "abortCherryPick")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Revert
// ---------------------------------------------------------------------------

/// Revert a commit, creating a new commit.
pub fn revert_commit(repo: &Repo, commit: &Commit) -> Result<OperationResult> {
    let mut args = vec!["revert", "--no-edit"];
    if commit.parent_shas.len() > 1 {
        args.extend(["-m", "1"]);
    }
    args.push(&commit.sha);
    let out = git_with(
        args,
        &repo.workdir,
        "revert",
        GitOptions {
            expected_errors: &[GitError::RevertConflicts, GitError::MergeConflicts],
            ..Default::default()
        },
    )?;
    if out.git_error.is_some() {
        return Ok(OperationResult::ConflictsEncountered);
    }
    Ok(OperationResult::CompletedWithoutError)
}

pub fn abort_revert(repo: &Repo) -> Result<()> {
    git(["revert", "--abort"], &repo.workdir, "abortRevert")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Undo / amend helpers
// ---------------------------------------------------------------------------

/// Undo the last commit, keeping its changes in the working directory.
pub fn undo_commit(repo: &Repo, commit: &Commit) -> Result<()> {
    if commit.parent_shas.is_empty() {
        // The root commit: delete the branch ref, keep the index.
        git(["update-ref", "-d", "HEAD"], &repo.workdir, "undoFirstCommit")?;
    } else {
        git(["reset", "--soft", "HEAD^", "--"], &repo.workdir, "undoCommit")?;
    }
    Ok(())
}
