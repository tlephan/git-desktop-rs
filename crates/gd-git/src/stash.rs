//! Port of `lib/git/stash.ts`.

use crate::core::{git, git_with, Error, GitOptions, Result};
use crate::error::GitError;
use crate::log::{parse_raw_log_with_numstat, LogParser};
use crate::repo::Repo;
use gd_models::*;

/// All stash entries plus the subset created by the app.
#[derive(Debug, Clone, Default)]
pub struct StashResult {
    pub desktop_entries: Vec<StashEntry>,
    pub all_entries: Vec<StashEntry>,
}

/// List stash entries via the reflog of `refs/stash`.
pub fn get_stashes(repo: &Repo) -> Result<StashResult> {
    let parser = LogParser::new(&["%gD", "%H", "%gs", "%T", "%P"]);
    let mut args: Vec<String> = vec!["log".into(), "-g".into()];
    args.extend(parser.format_args.iter().cloned());
    args.push("refs/stash".into());
    args.push("--".into());
    let out = git_with(
        &args,
        &repo.workdir,
        "getStashEntries",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        return Ok(StashResult::default());
    }
    let mut result = StashResult::default();
    for rec in parser.parse(&out.stdout) {
        let s = |i: usize| String::from_utf8_lossy(rec[i]).trim_start_matches('\n').to_string();
        let message = s(2);
        let branch = extract_branch_from_message(&message);
        let entry = StashEntry {
            name: s(0),
            branch_name: branch.clone().unwrap_or_default(),
            stash_sha: s(1),
            tree: s(3),
            parents: s(4).split(' ').filter(|p| !p.is_empty()).map(String::from).collect(),
            message,
        };
        if branch.is_some() {
            result.desktop_entries.push(entry.clone());
        }
        result.all_entries.push(entry);
    }
    Ok(result)
}

/// The most recent stash entry created by the app for `branch_name`.
pub fn get_last_desktop_stash_entry_for_branch(repo: &Repo, branch_name: &str) -> Result<Option<StashEntry>> {
    Ok(get_stashes(repo)?
        .desktop_entries
        .into_iter()
        .find(|s| s.branch_name == branch_name))
}

/// Stash the working directory changes for `branch_name`. Untracked files are
/// staged first so they are included in the stash.
pub fn create_desktop_stash_entry(repo: &Repo, branch_name: &str, untracked: &[WorkingDirectoryFileChange]) -> Result<bool> {
    let fully_selected: Vec<WorkingDirectoryFileChange> = untracked.iter().map(|f| f.with_include_all(true)).collect();
    crate::stage::stage_files(repo, &fully_selected)?;
    let message = create_desktop_stash_message(branch_name);
    let out = git_with(
        ["stash", "push", "-m", &message],
        &repo.workdir,
        "createStashEntry",
        GitOptions {
            success_exit_codes: Some(&[0, 1]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 1 {
        // Git may exit with 1 when it failed to clean up a file after stashing.
        let stderr = out.stderr.trim();
        if stderr.lines().all(|l| l.starts_with("error: unable to unlink") || l.starts_with("warning:")) {
            return Ok(true);
        }
        return Err(Error::Other(format!("Failed to stash changes: {stderr}")));
    }
    Ok(!out.stdout_str().contains("No local changes to save"))
}

fn stash_entry_matching_sha(repo: &Repo, sha: &str) -> Result<Option<StashEntry>> {
    Ok(get_stashes(repo)?.all_entries.into_iter().find(|e| e.stash_sha == sha))
}

/// Drop the stash entry with the given SHA.
pub fn drop_stash_entry(repo: &Repo, stash_sha: &str) -> Result<()> {
    if let Some(entry) = stash_entry_matching_sha(repo, stash_sha)? {
        git(["stash", "drop", &entry.name], &repo.workdir, "dropStashEntry")?;
    }
    Ok(())
}

/// Pop (apply + drop) the stash entry with the given SHA. If applying causes
/// conflicts, the entry is kept and the conflicts are left in the working
/// directory.
pub fn pop_stash_entry(repo: &Repo, stash_sha: &str) -> Result<()> {
    let Some(entry) = stash_entry_matching_sha(repo, stash_sha)? else {
        return Err(Error::Other("The stash entry could not be found".into()));
    };
    let out = git_with(
        ["stash", "pop", "--quiet", &entry.name],
        &repo.workdir,
        "popStashEntry",
        GitOptions {
            expected_errors: &[GitError::MergeConflicts],
            success_exit_codes: Some(&[0, 1]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 1 && out.git_error.is_none() && !out.stderr.contains("CONFLICT") {
        return Err(Error::Git {
            kind: crate::error::parse_error(&out.stderr),
            description: out.stderr.trim().to_string(),
            stderr: out.stderr.clone(),
            stdout: out.stdout_str(),
            exit_code: 1,
            command: "git stash pop".into(),
        });
    }
    Ok(())
}

/// Apply a stash entry without dropping it.
pub fn apply_stash_entry(repo: &Repo, stash_sha: &str) -> Result<()> {
    git(["stash", "apply", "--quiet", stash_sha], &repo.workdir, "applyStashEntry")?;
    Ok(())
}

/// Files changed in a stash entry, including untracked files stored in the
/// third parent.
pub fn get_stashed_files(repo: &Repo, stash_sha: &str) -> Result<Vec<CommittedFileChange>> {
    let out = git(
        [
            "log",
            stash_sha,
            "-C",
            "-M",
            "-m",
            "-1",
            "--first-parent",
            "--raw",
            "--numstat",
            "--format=format:",
            "--no-show-signature",
            "-z",
            "--",
        ],
        &repo.workdir,
        "getStashedFiles",
    )?;
    let mut files = parse_raw_log_with_numstat(&out.stdout_str(), stash_sha, &format!("{stash_sha}^")).files;

    // Untracked files live in the third parent (a root commit).
    let untracked_ref = format!("{stash_sha}^3");
    if crate::repo::rev_parse(repo, &untracked_ref)?.is_some() {
        let out = git(
            ["log", &untracked_ref, "-1", "--raw", "--numstat", "--format=format:", "--no-show-signature", "-z", "--"],
            &repo.workdir,
            "getStashedUntrackedFiles",
        )?;
        let untracked = parse_raw_log_with_numstat(&out.stdout_str(), &untracked_ref, crate::stage::NULL_TREE_SHA).files;
        for f in untracked {
            if !files.iter().any(|x| x.path() == f.path()) {
                files.push(f);
            }
        }
    }
    files.sort_by(|a, b| a.path().to_lowercase().cmp(&b.path().to_lowercase()));
    Ok(files)
}
