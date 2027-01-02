//! Port of `lib/git/update-index.ts`, `apply.ts`, `reset.ts`,
//! `checkout-index.ts`, `diff-index.ts`, `stage.ts`, `commit.ts`, and the
//! discard logic from `GitStore.discardChanges`.

use crate::core::{git, git_with, parse_commit_sha, Error, GitOptions, Result};
use crate::diff::get_working_directory_diff;
use crate::patch::{format_patch, format_patch_to_discard_changes};
use crate::repo::Repo;
use crate::submodule::list_submodules;
use gd_models::*;
use std::collections::HashMap;
use std::path::Path;

pub const NULL_TREE_SHA: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Default, Clone, Copy)]
struct UpdateIndexOptions {
    add: bool,
    remove: bool,
    force_remove: bool,
    replace: bool,
}

fn update_index(repo: &Repo, paths: &[String], opts: UpdateIndexOptions) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec!["update-index"];
    if opts.add {
        args.push("--add");
    }
    if opts.remove || opts.force_remove {
        args.push("--remove");
    }
    if opts.force_remove {
        args.push("--force-remove");
    }
    if opts.replace {
        args.push("--replace");
    }
    args.extend(["-z", "--stdin"]);
    git_with(
        args,
        &repo.workdir,
        "updateIndex",
        GitOptions {
            stdin: Some(paths.join("\0").into_bytes()),
            ..Default::default()
        },
    )?;
    Ok(())
}

const DEFAULT_UPDATE: UpdateIndexOptions = UpdateIndexOptions {
    add: true,
    remove: true,
    force_remove: false,
    replace: true,
};

/// Stage the selected changes of `files`. Port of `stageFiles`.
pub fn stage_files(repo: &Repo, files: &[WorkingDirectoryFileChange]) -> Result<()> {
    let mut normal = Vec::new();
    let mut old_renamed = Vec::new();
    let mut partial = Vec::new();
    let mut deleted = Vec::new();

    for file in files {
        if file.selection.selection_type() == DiffSelectionType::All {
            normal.push(file.path().to_string());
            match file.status().kind {
                AppFileStatusKind::Renamed => {
                    if let Some(old) = &file.status().old_path {
                        old_renamed.push(old.clone());
                    }
                }
                AppFileStatusKind::Deleted => deleted.push(file.path().to_string()),
                _ => {}
            }
        } else {
            partial.push(file);
        }
    }

    update_index(
        repo,
        &old_renamed,
        UpdateIndexOptions {
            force_remove: true,
            ..DEFAULT_UPDATE
        },
    )?;
    update_index(repo, &normal, DEFAULT_UPDATE)?;
    update_index(
        repo,
        &deleted,
        UpdateIndexOptions {
            force_remove: true,
            ..DEFAULT_UPDATE
        },
    )?;
    for file in partial {
        apply_patch_to_index(repo, file)?;
    }
    Ok(())
}

/// Apply the selected lines of a partially selected file to the index.
pub fn apply_patch_to_index(repo: &Repo, file: &WorkingDirectoryFileChange) -> Result<()> {
    if file.status().kind == AppFileStatusKind::Renamed {
        if let Some(old) = &file.status().old_path {
            // Recreate the rename in the index (`git mv`).
            git(["--literal-pathspecs", "add", "--update", "--", old], &repo.workdir, "applyPatchToIndex")?;
            let out = git(["--literal-pathspecs", "ls-tree", "HEAD", "--", old], &repo.workdir, "applyPatchToIndex")?;
            let text = out.stdout_str();
            let info = text.split('\t').next().unwrap_or("");
            let parts: Vec<&str> = info.split(' ').collect();
            if parts.len() >= 3 {
                git(
                    ["update-index", "--add", "--cacheinfo", parts[0], parts[2], file.path()],
                    &repo.workdir,
                    "applyPatchToIndex",
                )?;
            }
        }
    }

    let diff = get_working_directory_diff(repo, file, false)?;
    let text = match &diff {
        Diff::Text(t) | Diff::LargeText(t) => t,
        Diff::Unrenderable => {
            return Err(Error::Other(format!(
                "File diff is too large to generate a partial commit: {}",
                file.path()
            )))
        }
        _ => {
            return Err(Error::Other(format!(
                "Can't create partial commit in binary file: {}",
                file.path()
            )))
        }
    };
    // The selection was built against a diff in the UI; re-apply it to the
    // freshly computed diff (line indices are stable for the same contents).
    let file = file.with_selection(file.selection.with_selectable_lines(text.selectable_lines()));
    let Some(patch) = format_patch(&file, text) else {
        return Ok(());
    };
    git_with(
        ["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"],
        &repo.workdir,
        "applyPatchToIndex",
        GitOptions {
            stdin: Some(patch.into_bytes()),
            ..Default::default()
        },
    )?;
    Ok(())
}

/// Discard the selected lines of a file from the working directory.
pub fn discard_changes_from_selection(repo: &Repo, file_path: &str, diff: &TextDiff, selection: &DiffSelection) -> Result<()> {
    let Some(patch) = format_patch_to_discard_changes(file_path, diff, selection) else {
        return Ok(());
    };
    git_with(
        ["apply", "--unidiff-zero", "--whitespace=nowarn", "-"],
        &repo.workdir,
        "discardChangesFromSelection",
        GitOptions {
            stdin: Some(patch.into_bytes()),
            ..Default::default()
        },
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    Hard,
    Soft,
    Mixed,
}

impl ResetMode {
    fn flag(self) -> &'static str {
        match self {
            ResetMode::Hard => "--hard",
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
        }
    }
}

/// `git reset --<mode> <ref>`
pub fn reset(repo: &Repo, mode: ResetMode, reference: &str) -> Result<()> {
    git(["reset", mode.flag(), reference, "--"], &repo.workdir, "reset")?;
    Ok(())
}

/// Reset specific paths.
pub fn reset_paths(repo: &Repo, mode: ResetMode, reference: &str, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if cfg!(windows) && mode == ResetMode::Mixed {
        git_with(
            ["--literal-pathspecs", "reset", mode.flag(), reference, "--stdin", "-z", "--"],
            &repo.workdir,
            "resetPaths",
            GitOptions {
                stdin: Some(paths.join("\0").into_bytes()),
                ..Default::default()
            },
        )?;
    } else {
        let mut args: Vec<&str> = vec!["--literal-pathspecs", "reset", mode.flag(), reference, "--"];
        args.extend(paths.iter().map(|s| s.as_str()));
        git(args, &repo.workdir, "resetPaths")?;
    }
    Ok(())
}

/// `git reset -- .`
pub fn unstage_all(repo: &Repo) -> Result<()> {
    git(["reset", "--", "."], &repo.workdir, "unstageAll")?;
    Ok(())
}

/// Restore files from the index.
pub fn checkout_index(repo: &Repo, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    git_with(
        ["checkout-index", "-f", "-u", "-q", "--stdin", "-z"],
        &repo.workdir,
        "checkoutIndex",
        GitOptions {
            success_exit_codes: Some(&[0, 1]),
            stdin: Some(paths.join("\0").into_bytes()),
            ..Default::default()
        },
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexStatus {
    Unknown,
    Added,
    Copied,
    Deleted,
    Modified,
    Renamed,
    TypeChanged,
    Unmerged,
}

/// Files that differ between the index and HEAD.
pub fn get_index_changes(repo: &Repo) -> Result<HashMap<String, IndexStatus>> {
    let base = ["diff-index", "--cached", "--name-status", "--no-renames", "-z"];
    let mut out = git_with(
        base.iter().copied().chain(["HEAD", "--"]),
        &repo.workdir,
        "getIndexChanges",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        out = git(base.iter().copied().chain([NULL_TREE_SHA]), &repo.workdir, "getIndexChanges")?;
    }
    let text = out.stdout_str();
    let pieces: Vec<&str> = text.split('\0').collect();
    let mut map = HashMap::new();
    let mut i = 0;
    while i + 1 < pieces.len() {
        let status = match pieces[i].chars().next() {
            Some('A') => IndexStatus::Added,
            Some('C') => IndexStatus::Copied,
            Some('D') => IndexStatus::Deleted,
            Some('M') => IndexStatus::Modified,
            Some('R') => IndexStatus::Renamed,
            Some('T') => IndexStatus::TypeChanged,
            Some('U') => IndexStatus::Unmerged,
            _ => IndexStatus::Unknown,
        };
        map.insert(pieces[i + 1].to_string(), status);
        i += 2;
    }
    Ok(map)
}

/// Discard all changes to the given files. When `move_to_trash` is set,
/// the current contents are moved to the OS trash first, like Desktop does,
/// so discarded work can be recovered.
pub fn discard_changes(repo: &Repo, files: &[WorkingDirectoryFileChange], move_to_trash: bool) -> Result<()> {
    let submodules = list_submodules(repo).unwrap_or_default();
    let is_submodule = |p: &str| submodules.iter().any(|s| s.path == p);

    let mut paths_to_checkout = Vec::new();
    let mut paths_to_reset = Vec::new();

    for file in files {
        let full = repo.workdir.join(file.path());
        if file.status().kind != AppFileStatusKind::Deleted && !is_submodule(file.path()) {
            let trashed = move_to_trash && crate::misc::move_to_trash(&full).is_ok();
            if !trashed && file.status().kind == AppFileStatusKind::Untracked {
                remove_path(&full)?;
            }
        }
        match (&file.status().kind, &file.status().old_path) {
            (AppFileStatusKind::Copied | AppFileStatusKind::Renamed, Some(old)) => {
                paths_to_reset.push(file.path().to_string());
                paths_to_checkout.push(old.clone());
                paths_to_reset.push(old.clone());
            }
            _ => {
                paths_to_checkout.push(file.path().to_string());
                paths_to_reset.push(file.path().to_string());
            }
        }
    }

    let index_changes = get_index_changes(repo)?;
    let necessary_reset: Vec<String> = paths_to_reset
        .into_iter()
        .filter(|p| index_changes.contains_key(p))
        .collect();
    let submodule_paths: Vec<String> = paths_to_checkout.iter().filter(|p| is_submodule(p)).cloned().collect();
    let necessary_checkout: Vec<String> = paths_to_checkout
        .into_iter()
        .filter(|p| !submodule_paths.contains(p) || index_changes.get(p) != Some(&IndexStatus::Added))
        .collect();

    if !submodule_paths.is_empty() {
        crate::submodule::reset_submodule_paths(repo, &submodule_paths)?;
    }
    reset_paths(repo, ResetMode::Mixed, "HEAD", &necessary_reset)?;
    checkout_index(repo, &necessary_checkout)?;
    Ok(())
}

fn remove_path(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Options for creating a commit.
#[derive(Debug, Clone, Default)]
pub struct CommitOptions {
    pub amend: bool,
    pub no_verify: bool,
    pub sign_off: bool,
    pub allow_empty: bool,
}

/// Stage the selected `files` and create a commit. Port of `createCommit`.
pub fn create_commit(repo: &Repo, message: &str, files: &[WorkingDirectoryFileChange], opts: &CommitOptions) -> Result<String> {
    unstage_all(repo)?;
    stage_files(repo, files)?;
    let mut args = vec!["commit", "-F", "-"];
    if opts.amend {
        args.push("--amend");
    }
    if opts.no_verify {
        args.push("--no-verify");
    }
    if opts.sign_off {
        args.push("--signoff");
    }
    if opts.allow_empty {
        args.push("--allow-empty");
    }
    let out = git_with(
        args,
        &repo.workdir,
        "createCommit",
        GitOptions {
            stdin: Some(message.as_bytes().to_vec()),
            ..Default::default()
        },
    )?;
    Ok(parse_commit_sha(&out).unwrap_or_default())
}

/// Stage files and conclude a merge. Port of `createMergeCommit`.
pub fn create_merge_commit(
    repo: &Repo,
    files: &[WorkingDirectoryFileChange],
    manual_resolutions: &HashMap<String, ManualConflictResolution>,
) -> Result<String> {
    for (path, resolution) in manual_resolutions {
        if let Some(file) = files.iter().find(|f| f.path() == path) {
            stage_manual_conflict_resolution(repo, file, *resolution)?;
        }
    }
    let others: Vec<WorkingDirectoryFileChange> = files
        .iter()
        .filter(|f| !manual_resolutions.contains_key(f.path()))
        .cloned()
        .collect();
    stage_files(repo, &others)?;
    let out = git(["commit", "--no-edit", "--cleanup=strip"], &repo.workdir, "createMergeCommit")?;
    Ok(parse_commit_sha(&out).unwrap_or_default())
}

/// Stage the user's choice of ours/theirs for a conflicted file.
pub fn stage_manual_conflict_resolution(repo: &Repo, file: &WorkingDirectoryFileChange, resolution: ManualConflictResolution) -> Result<()> {
    let Some(conflict) = &file.status().conflict else {
        log::error!("tried to manually resolve unconflicted file ({})", file.path());
        return Ok(());
    };
    if conflict.conflict_marker_count == Some(0) {
        // Resolved manually in an editor afterwards; use the file as-is.
        return Ok(());
    }
    let chosen = match resolution {
        ManualConflictResolution::Theirs => conflict.entry.them,
        ManualConflictResolution::Ours => conflict.entry.us,
    };
    let added_in_both = conflict.entry.us == GitStatusEntry::Added && conflict.entry.them == GitStatusEntry::Added;
    if chosen == GitStatusEntry::UpdatedButUnmerged || added_in_both {
        let flag = match resolution {
            ManualConflictResolution::Theirs => "--theirs",
            ManualConflictResolution::Ours => "--ours",
        };
        git(["--literal-pathspecs", "checkout", flag, "--", file.path()], &repo.workdir, "checkoutConflictedFile")?;
    }
    match chosen {
        GitStatusEntry::Deleted => {
            git(["--literal-pathspecs", "rm", "--", file.path()], &repo.workdir, "removeConflictedFile")?;
        }
        _ => {
            git(["--literal-pathspecs", "add", "--", file.path()], &repo.workdir, "addConflictedFile")?;
        }
    }
    Ok(())
}

/// Mark a conflicted file as resolved (`git add`).
pub fn mark_resolved(repo: &Repo, path: &str) -> Result<()> {
    git(["--literal-pathspecs", "add", "--", path], &repo.workdir, "markResolved")?;
    Ok(())
}
