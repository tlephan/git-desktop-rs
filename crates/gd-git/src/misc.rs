//! Port of `lib/git/init.ts`, `gitignore.ts`, `worktree.ts`, `lfs.ts`,
//! `rm.ts` and `format-patch.ts`.

use crate::core::{git, git_with, GitOptions, Result};
use crate::repo::Repo;
use gd_models::Worktree;
use std::path::Path;

// ---------------------------------------------------------------------------
// init
// ---------------------------------------------------------------------------

/// `git init -b <default branch>` in `path` (created if missing).
pub fn init(path: &Path, default_branch: &str) -> Result<()> {
    std::fs::create_dir_all(path)?;
    git(["-c", &format!("init.defaultBranch={default_branch}"), "init"], path, "initGitRepository")?;
    Ok(())
}

/// Stage everything and create the initial commit (used by "Create
/// repository" when README/.gitignore/license files were generated).
pub fn create_initial_commit(repo: &Repo, message: &str) -> Result<()> {
    git(["add", "."], &repo.workdir, "initialAdd")?;
    git_with(
        ["commit", "-F", "-"],
        &repo.workdir,
        "initialCommit",
        GitOptions {
            stdin: Some(message.as_bytes().to_vec()),
            ..Default::default()
        },
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Trash
// ---------------------------------------------------------------------------

/// Move a file or folder to the Recycle Bin or Trash.
///
/// On macOS the `trash` crate asks Finder to do it by default, which needs the
/// user's permission to automate Finder and fails once that is denied. Use the
/// system call, which needs no permission.
pub fn move_to_trash(path: &Path) -> std::result::Result<(), trash::Error> {
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut ctx = trash::TrashContext::new();
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        ctx.delete(path)
    }
    #[cfg(not(target_os = "macos"))]
    trash::delete(path)
}

// ---------------------------------------------------------------------------
// .gitignore
// ---------------------------------------------------------------------------

/// Refuse to follow a root `.gitignore` that isn't a regular file. A cloned
/// repository can ship `.gitignore` as a symlink to a file outside the
/// working tree (e.g. `~/.bashrc`); reading or writing through it would leak
/// or overwrite that file.
fn ensure_regular_gitignore(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.file_type().is_file() => Err(crate::core::Error::Other(
            ".gitignore is a symbolic link or not a regular file, so it was not read or changed.".into(),
        )),
        _ => Ok(()),
    }
}

/// Read the root `.gitignore`.
pub fn read_gitignore(repo: &Repo) -> Result<Option<String>> {
    let path = repo.workdir.join(".gitignore");
    ensure_regular_gitignore(&path)?;
    match std::fs::read_to_string(&path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Write the root `.gitignore`, honouring `core.autocrlf` line endings.
/// An empty text removes the file.
pub fn save_gitignore(repo: &Repo, text: &str) -> Result<()> {
    let path = repo.workdir.join(".gitignore");
    ensure_regular_gitignore(&path)?;
    if text.trim().is_empty() {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        return Ok(());
    }
    let autocrlf = crate::config::get_config_value(repo, "core.autocrlf", false).ok().flatten();
    let mut normalized = text.replace("\r\n", "\n");
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    if autocrlf.as_deref() == Some("true") {
        normalized = normalized.replace('\n', "\r\n");
    }
    std::fs::write(path, normalized)?;
    Ok(())
}

/// Escape a path for use as a gitignore pattern.
pub fn escape_gitignore_entry(path: &str) -> String {
    let mut out = String::new();
    for (i, c) in path.chars().enumerate() {
        match c {
            '[' | ']' | '!' | '*' | '?' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '#' if i == 0 => out.push_str("\\#"),
            _ => out.push(c),
        }
    }
    out
}

/// Append patterns to the root `.gitignore`, then remove the now-ignored
/// files from the index if they were tracked.
pub fn append_ignore_rules(repo: &Repo, patterns: &[String]) -> Result<()> {
    let existing = read_gitignore(repo)?.unwrap_or_default();
    let mut text = existing.clone();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for p in patterns {
        if !existing.lines().any(|l| l.trim() == p) {
            text.push_str(p);
            text.push('\n');
        }
    }
    save_gitignore(repo, &text)
}

/// Append a pattern for a single file to `.gitignore`.
pub fn ignore_path(repo: &Repo, path: &str) -> Result<()> {
    append_ignore_rules(repo, &[escape_gitignore_entry(path)])?;
    git_with(
        // Literal pathspec: `a[1].txt` must not also untrack `a1.txt`.
        ["rm", "--cached", "-q", "--ignore-unmatch", "--", &crate::diff::literal_pathspec(path)],
        &repo.workdir,
        "untrackIgnored",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    Ok(())
}

/// Append a pattern for every file with the given extension.
pub fn ignore_extension(repo: &Repo, extension: &str) -> Result<()> {
    let ext = extension.trim_start_matches('.');
    append_ignore_rules(repo, &[format!("*.{ext}")])
}

// ---------------------------------------------------------------------------
// Worktrees
// ---------------------------------------------------------------------------

/// List worktrees. Port of `listWorktrees`.
pub fn list_worktrees(repo: &Repo) -> Result<Vec<Worktree>> {
    let out = git_with(
        ["worktree", "list", "--porcelain", "-z"],
        &repo.workdir,
        "listWorktrees",
        GitOptions {
            success_exit_codes: Some(&[0, 128, 129]),
            ..Default::default()
        },
    )?;
    if out.exit_code != 0 {
        return Ok(Vec::new());
    }
    let text = out.stdout_str();
    let mut result = Vec::new();
    let mut current: Option<Worktree> = None;
    for field in text.split('\0') {
        if field.is_empty() {
            if let Some(w) = current.take() {
                result.push(w);
            }
            continue;
        }
        if let Some(path) = field.strip_prefix("worktree ") {
            if let Some(w) = current.take() {
                result.push(w);
            }
            current = Some(Worktree {
                path: crate::repo::normalize(path).to_string_lossy().into_owned(),
                head: None,
                branch: None,
                is_main: result.is_empty(),
                is_bare: false,
                is_detached: false,
                is_locked: false,
                is_prunable: false,
            });
            continue;
        }
        let Some(w) = current.as_mut() else { continue };
        if let Some(h) = field.strip_prefix("HEAD ") {
            w.head = Some(h.to_string());
        } else if let Some(b) = field.strip_prefix("branch ") {
            w.branch = Some(b.trim_start_matches("refs/heads/").to_string());
        } else if field == "bare" {
            w.is_bare = true;
        } else if field == "detached" {
            w.is_detached = true;
        } else if field.starts_with("locked") {
            w.is_locked = true;
        } else if field.starts_with("prunable") {
            w.is_prunable = true;
        }
    }
    if let Some(w) = current.take() {
        result.push(w);
    }
    Ok(result)
}

/// Add a worktree at `path` for `branch` (creating `new_branch` if given).
pub fn add_worktree(repo: &Repo, path: &Path, commitish: Option<&str>, new_branch: Option<&str>) -> Result<()> {
    let path_s = path.to_string_lossy().into_owned();
    let mut args: Vec<&str> = vec!["worktree", "add"];
    if let Some(b) = new_branch {
        args.push("-b");
        args.push(b);
    }
    args.push("--");
    args.push(&path_s);
    if let Some(c) = commitish {
        args.push(c);
    }
    git(args, &repo.workdir, "addWorktree")?;
    Ok(())
}

/// Remove a worktree. Run it from another worktree of the repository (the
/// main one), never from the worktree being removed. A worktree whose folder
/// is gone is cleaned up with `git worktree prune`, which only drops
/// metadata of worktrees that no longer exist.
pub fn remove_worktree(repo: &Repo, path: &Path, force: bool) -> Result<()> {
    if !path.exists() {
        git(["worktree", "prune"], &repo.workdir, "pruneWorktrees")?;
        return Ok(());
    }
    let path_s = path.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push("--");
    args.push(&path_s);
    git(args, &repo.workdir, "removeWorktree")?;
    Ok(())
}

/// Move (rename) a linked worktree. Run from the main worktree: Windows
/// refuses to rename a directory that is a process's working directory.
/// Port of `moveWorktree`.
pub fn move_worktree(repo: &Repo, old_path: &Path, new_path: &Path) -> Result<()> {
    let old_s = old_path.to_string_lossy().into_owned();
    let new_s = new_path.to_string_lossy().into_owned();
    git(["worktree", "move", "--", old_s.as_str(), new_s.as_str()], &repo.workdir, "moveWorktree")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// LFS
// ---------------------------------------------------------------------------

/// Whether git-lfs is installed.
pub fn is_lfs_available() -> bool {
    let cwd = std::env::temp_dir();
    git_with(
        ["lfs", "version"],
        &cwd,
        "lfsVersion",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )
    .map(|o| o.exit_code == 0)
    .unwrap_or(false)
}

/// Whether the repository uses LFS (has LFS filters in .gitattributes).
/// Whether the directory `rel` (relative to the working directory, `/`
/// separated) is ignored and holds no tracked files, so nothing that changes
/// under it can show up in `git status`. Used by the file watcher to skip
/// build output such as `target/` or `node_modules/`.
pub fn is_ignored_untracked_dir(workdir: &Path, rel: &str) -> bool {
    let ignored = git_with(
        ["check-ignore", "-q", "--", rel],
        workdir,
        "checkIgnore",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )
    .map(|o| o.exit_code == 0)
    .unwrap_or(false);
    if !ignored {
        return false;
    }
    // A file force-added under an ignored directory is still tracked, and
    // its changes must still refresh the list.
    git(["--literal-pathspecs", "ls-files", "-z", "--", rel], workdir, "lsFilesInIgnored").map(|o| o.stdout.is_empty()).unwrap_or(false)
}

pub fn is_using_lfs(repo: &Repo) -> bool {
    std::fs::read_to_string(repo.workdir.join(".gitattributes"))
        .map(|s| s.contains("filter=lfs"))
        .unwrap_or(false)
}

/// Install LFS hooks in the repository.
pub fn install_lfs_hooks(repo: &Repo, force: bool) -> Result<()> {
    let mut args = vec!["lfs", "install"];
    if force {
        args.push("--force");
    }
    git(args, &repo.workdir, "installLFSHooks")?;
    Ok(())
}

/// Whether `path` is tracked by LFS.
pub fn is_tracked_by_lfs(repo: &Repo, path: &str) -> Result<bool> {
    let out = git(["check-attr", "filter", "--", path], &repo.workdir, "checkAttrForLFS")?;
    Ok(out.stdout_str().trim_end().ends_with(": filter: lfs"))
}

// ---------------------------------------------------------------------------
// Patches
// ---------------------------------------------------------------------------

/// Generate a patch for a range of commits (`git format-patch --stdout`).
pub fn format_patch_range(repo: &Repo, base: &str, head: &str) -> Result<String> {
    let range = format!("{base}..{head}");
    let out = git(["format-patch", "--unified=1", "--minimal", "--stdout", &range], &repo.workdir, "formatPatch")?;
    Ok(out.stdout_str())
}

/// Generate a unified diff of a single commit (for "Copy patch").
pub fn commit_patch(repo: &Repo, sha: &str) -> Result<String> {
    let out = git(["format-patch", "-1", "--stdout", sha], &repo.workdir, "commitPatch")?;
    Ok(out.stdout_str())
}

/// Count of files git would clean (`git clean -n`), used before removing
/// untracked files.
pub fn untracked_ignored_count(repo: &Repo) -> Result<usize> {
    let out = git(["clean", "-n", "-d"], &repo.workdir, "cleanDryRun")?;
    Ok(out.stdout_str().lines().count())
}
