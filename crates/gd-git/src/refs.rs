//! Port of `lib/git/for-each-ref.ts`, `branch.ts`, `checkout.ts`,
//! `reflog.ts`, `rev-list.ts`, `tag.ts`, `remote.ts` and `merge.ts`
//! (merge-base).

use crate::core::{git, git_with, Error, GitOptions, Result};
use crate::error::GitError;
use crate::log::{ForEachRefParser, LogParser};
use crate::progress::{parse_progress_line, ProgressSink};
use crate::repo::Repo;
use gd_models::*;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Branches
// ---------------------------------------------------------------------------

/// List local and remote branches (or refs under the given prefixes).
pub fn get_branches(repo: &Repo, prefixes: &[&str]) -> Result<Vec<Branch>> {
    Ok(get_branches_and_symrefs(repo, prefixes)?.0)
}

/// Symbolic refs as (ref, target) pairs.
pub type SymRefs = Vec<(String, String)>;

/// [`get_branches`] plus the symbolic refs it skips, as (ref, target) pairs,
/// e.g. `("refs/remotes/origin/HEAD", "refs/remotes/origin/main")`. The
/// remote HEAD gives the default branch without another git call.
pub fn get_branches_and_symrefs(repo: &Repo, prefixes: &[&str]) -> Result<(Vec<Branch>, SymRefs)> {
    // `lstrip=2` rather than `short`: `refname:short` looks every name up
    // against all ref namespaces to keep it unambiguous, which made this
    // command 4x slower on Windows (500 ms for 600 refs). Stripping
    // `refs/heads/` or `refs/remotes/` gives the same names.
    let parser = ForEachRefParser::new(&["%(refname)", "%(refname:lstrip=2)", "%(upstream:lstrip=2)", "%(objectname)", "%(symref)"]);
    let prefixes: Vec<&str> = if prefixes.is_empty() {
        vec!["refs/heads", "refs/remotes"]
    } else {
        prefixes.to_vec()
    };
    let mut args: Vec<String> = vec!["for-each-ref".into()];
    args.extend(parser.format_args.iter().cloned());
    args.extend(prefixes.iter().map(|s| s.to_string()));
    let out = git_with(
        &args,
        &repo.workdir,
        "getBranches",
        GitOptions {
            expected_errors: &[GitError::NotAGitRepository],
            ..Default::default()
        },
    )?;
    if out.git_error == Some(GitError::NotAGitRepository) {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut branches = Vec::new();
    let mut symrefs = Vec::new();
    for rec in parser.parse(&out.stdout_str()) {
        let (full, short, upstream, sha, symref) = (&rec[0], &rec[1], &rec[2], &rec[3], &rec[4]);
        if !symref.is_empty() {
            symrefs.push((full.clone(), symref.clone()));
            continue;
        }
        let branch_type = if full.starts_with("refs/heads") {
            BranchType::Local
        } else {
            BranchType::Remote
        };
        let upstream = if upstream.is_empty() {
            None
        } else {
            Some(upstream.clone())
        };
        branches.push(Branch::new(short.clone(), upstream, sha.clone(), branch_type, full.clone()));
    }
    Ok((branches, symrefs))
}

/// Local branches whose tip differs from their upstream's tip.
pub fn get_branches_differing_from_upstream(repo: &Repo) -> Result<Vec<TrackingBranch>> {
    let parser = ForEachRefParser::new(&["%(refname)", "%(objectname)", "%(upstream)", "%(symref)", "%(HEAD)"]);
    let mut args: Vec<String> = vec!["for-each-ref".into()];
    args.extend(parser.format_args.iter().cloned());
    args.extend(["refs/heads".into(), "refs/remotes".into()]);
    let out = git(&args, &repo.workdir, "getBranchesDifferingFromUpstream")?;
    let mut locals = Vec::new();
    let mut remote_shas = HashMap::new();
    for rec in parser.parse(&out.stdout_str()) {
        if !rec[3].is_empty() || rec[4] == "*" {
            continue;
        }
        if rec[0].starts_with("refs/heads") {
            if !rec[2].is_empty() {
                locals.push((rec[0].clone(), rec[1].clone(), rec[2].clone()));
            }
        } else {
            remote_shas.insert(rec[0].clone(), rec[1].clone());
        }
    }
    Ok(locals
        .into_iter()
        .filter_map(|(r, sha, up)| {
            let up_sha = remote_shas.get(&up)?;
            if *up_sha != sha {
                Some(TrackingBranch {
                    ref_name: r,
                    sha,
                    upstream_ref: up,
                    upstream_sha: up_sha.clone(),
                })
            } else {
                None
            }
        })
        .collect())
}

/// Create a new branch from `start_point` (or HEAD).
pub fn create_branch(repo: &Repo, name: &str, start_point: Option<&str>, no_track: bool) -> Result<()> {
    let mut args = vec!["branch"];
    if no_track {
        args.push("--no-track");
    }
    args.push("--");
    args.push(name);
    if let Some(sp) = start_point {
        args.push(sp);
    }
    git(args, &repo.workdir, "createBranch")?;
    Ok(())
}

/// Rename a local branch.
pub fn rename_branch(repo: &Repo, branch: &Branch, new_name: &str, force: bool) -> Result<()> {
    git(
        ["branch", if force { "-M" } else { "-m" }, "--", branch.name_without_remote(), new_name],
        &repo.workdir,
        "renameBranch",
    )?;
    Ok(())
}

/// Delete a local branch (force).
pub fn delete_local_branch(repo: &Repo, name: &str) -> Result<()> {
    git(["branch", "-D", "--", name], &repo.workdir, "deleteLocalBranch")?;
    Ok(())
}

/// Delete a branch on a remote. Succeeds if the branch already doesn't exist.
pub fn delete_remote_branch(repo: &Repo, remote: &str, remote_branch_name: &str, credentials: Option<crate::core::Credentials>) -> Result<()> {
    let refspec = format!(":{remote_branch_name}");
    let out = git_with(
        ["push", "--", remote, &refspec],
        &repo.workdir,
        "deleteRemoteBranch",
        GitOptions {
            expected_errors: &[GitError::BranchDeletionFailed],
            credentials,
            ..Default::default()
        },
    )?;
    if out.git_error == Some(GitError::BranchDeletionFailed) {
        // The branch doesn't exist on the remote; clean up the tracking ref.
        let r = format!("refs/remotes/{remote}/{remote_branch_name}");
        let _ = git(["update-ref", "-d", &r], &repo.workdir, "deleteRemoteBranch");
    }
    Ok(())
}

/// Names of branches merged into `branch_name`.
pub fn get_merged_branches(repo: &Repo, branch_name: &str) -> Result<HashMap<String, String>> {
    let parser = ForEachRefParser::new(&["%(objectname)", "%(refname)"]);
    let mut args: Vec<String> = vec!["branch".into()];
    args.extend(parser.format_args.iter().cloned());
    args.push("--merged".into());
    args.push(branch_name.into());
    let out = git(&args, &repo.workdir, "mergedBranches")?;
    let mut map = HashMap::new();
    for rec in parser.parse(&out.stdout_str()) {
        if rec[1] != format!("refs/heads/{branch_name}") {
            map.insert(rec[1].clone(), rec[0].clone());
        }
    }
    Ok(map)
}

/// Check out a branch. For remote branches, a local tracking branch is
/// created (`git checkout -b <name> <remote/name>`).
pub fn checkout_branch(repo: &Repo, branch: &Branch, progress: Option<&ProgressSink>) -> Result<()> {
    let mut args: Vec<String> = vec!["checkout".into()];
    if progress.is_some() {
        args.push("--progress".into());
    }
    match branch.branch_type {
        BranchType::Remote => {
            args.push("-b".into());
            args.push(branch.name_without_remote().to_string());
            args.push(branch.name.clone());
        }
        BranchType::Local => {
            args.push(branch.name.clone());
        }
    }
    args.push("--".into());
    run_with_checkout_progress(repo, &args, &format!("Checking out branch {}", branch.name), progress)
}

/// Check out a commit (detached HEAD).
pub fn checkout_commit(repo: &Repo, sha: &str, progress: Option<&ProgressSink>) -> Result<()> {
    let mut args: Vec<String> = vec!["checkout".into()];
    if progress.is_some() {
        args.push("--progress".into());
    }
    args.push(sha.into());
    args.push("--".into());
    run_with_checkout_progress(repo, &args, &format!("Checking out commit {}", shorten_sha(sha)), progress)
}

fn run_with_checkout_progress(repo: &Repo, args: &[String], title: &str, progress: Option<&ProgressSink>) -> Result<()> {
    let mut on_line = |line: &str| {
        if let Some(sink) = progress {
            if let Some(p) = parse_progress_line(line) {
                sink(Progress::new(ProgressKind::Checkout, title, p.percent as f32 / 100.0).with_description(line.to_string()));
            }
        }
    };
    git_with(
        args,
        &repo.workdir,
        "checkout",
        GitOptions {
            on_stderr_line: Some(&mut on_line),
            ..Default::default()
        },
    )?;
    Ok(())
}

/// Restore paths from HEAD.
pub fn checkout_paths(repo: &Repo, paths: &[String]) -> Result<()> {
    let mut args = vec!["--literal-pathspecs", "checkout", "HEAD", "--"];
    args.extend(paths.iter().map(|s| s.as_str()));
    git(args, &repo.workdir, "checkoutPaths")?;
    Ok(())
}

/// Determine HEAD: the current branch, detached SHA or unborn ref.
pub fn get_tip(repo: &Repo, branches: &[Branch]) -> Result<Tip> {
    Ok(tip_from_head(read_head(repo)?, branches))
}

/// What HEAD points at, read without the branch list so it can run alongside
/// `for-each-ref`; [`tip_from_head`] combines the two.
#[derive(Debug, Clone)]
pub struct HeadState {
    /// `refs/heads/<name>` when HEAD is a symbolic ref.
    head_ref: Option<String>,
    sha: Option<String>,
}

pub fn read_head(repo: &Repo) -> Result<HeadState> {
    let out = git_with(
        ["symbolic-ref", "-q", "HEAD"],
        &repo.workdir,
        "getTip",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )?;
    let head_ref = out.stdout_str().trim().to_string();
    let sha = crate::repo::rev_parse(repo, "HEAD")?;
    Ok(HeadState {
        head_ref: (out.exit_code == 0 && !head_ref.is_empty()).then_some(head_ref),
        sha,
    })
}

pub fn tip_from_head(head: HeadState, branches: &[Branch]) -> Tip {
    let HeadState { head_ref, sha } = head;
    if let Some(head_ref) = head_ref {
        match sha {
            None => Tip::Unborn {
                ref_name: head_ref.trim_start_matches("refs/heads/").to_string(),
            },
            Some(sha) => {
                let branch = branches
                    .iter()
                    .find(|b| b.ref_name == head_ref)
                    .cloned()
                    .unwrap_or_else(|| {
                        Branch::new(
                            head_ref.trim_start_matches("refs/heads/"),
                            None,
                            sha.clone(),
                            BranchType::Local,
                            head_ref.clone(),
                        )
                    });
                Tip::Valid { branch }
            }
        }
    } else {
        match sha {
            Some(s) => Tip::Detached { current_sha: s },
            None => Tip::Unknown,
        }
    }
}

/// Recently checked out branch names, most recent first. Port of
/// `getRecentBranches`.
pub fn get_recent_branches(repo: &Repo, limit: usize) -> Result<Vec<String>> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i).*? (renamed|checkout)(?:: moving from|\s*) (?:refs/heads/|\s*)(.*?) to (?:refs/heads/|\s*)(.*?)$").unwrap()
    });
    let out = git_with(
        ["log", "-g", "--no-abbrev-commit", "--pretty=oneline", "HEAD", "-n", "2500", "--"],
        &repo.workdir,
        "getRecentBranches",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        return Ok(Vec::new());
    }
    let text = out.stdout_str();
    let mut names: Vec<String> = Vec::new();
    let mut excluded = HashSet::new();
    for line in text.lines() {
        if let Some(m) = RE.captures(line) {
            if m[1].eq_ignore_ascii_case("renamed") {
                excluded.insert(m[2].to_string());
            }
            let name = m[3].to_string();
            if !excluded.contains(&name) && !names.contains(&name) {
                names.push(name);
                if names.len() >= limit {
                    break;
                }
            }
        }
    }
    Ok(names)
}

/// Ahead/behind counts of `range` (`a...b`).
pub fn get_ahead_behind(repo: &Repo, range: &str) -> Result<Option<AheadBehind>> {
    let out = git_with(
        ["rev-list", "--left-right", "--count", "--end-of-options", range, "--"],
        &repo.workdir,
        "getAheadBehind",
        GitOptions {
            expected_errors: &[GitError::BadRevision],
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code != 0 {
        return Ok(None);
    }
    let text = out.stdout_str();
    let mut parts = text.split_whitespace();
    let ahead = parts.next().and_then(|s| s.parse().ok());
    let behind = parts.next().and_then(|s| s.parse().ok());
    Ok(match (ahead, behind) {
        (Some(ahead), Some(behind)) => Some(AheadBehind { ahead, behind }),
        _ => None,
    })
}

/// Ahead/behind between a branch and its upstream.
pub fn get_branch_ahead_behind(repo: &Repo, branch: &Branch) -> Result<Option<AheadBehind>> {
    match &branch.upstream {
        Some(up) => get_ahead_behind(repo, &format!("{}...{}", branch.name, up)),
        None => Ok(None),
    }
}

/// Commits reachable from `head` but not from `base`, oldest first.
pub fn get_commits_in_range(repo: &Repo, base: &str, head: &str) -> Result<Vec<CommitOneLine>> {
    let range = format!("{base}..{head}");
    let parser = LogParser::new(&["%H", "%s"]);
    let mut args: Vec<String> = vec!["rev-list".into(), "--reverse".into(), "--topo-order".into()];
    // rev-list doesn't accept -z with --format before git 2.38, use log.
    args = vec!["log".into(), "--reverse".into(), "--topo-order".into()];
    args.extend(parser.format_args.iter().cloned());
    args.push("--end-of-options".into());
    args.push(range);
    args.push("--".into());
    let out = git_with(
        &args,
        &repo.workdir,
        "getCommitsInRange",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        return Ok(Vec::new());
    }
    Ok(parser
        .parse(&out.stdout)
        .into_iter()
        .map(|r| CommitOneLine {
            sha: String::from_utf8_lossy(r[0]).trim().to_string(),
            summary: String::from_utf8_lossy(r[1]).into_owned(),
        })
        .collect())
}

/// Whether merge commits exist after the given commit on HEAD.
pub fn do_merge_commits_exist_after_commit(repo: &Repo, sha: Option<&str>) -> Result<bool> {
    let range = match sha {
        Some(s) => format!("{s}..HEAD"),
        None => "HEAD".to_string(),
    };
    let out = git_with(
        ["rev-list", "-1", "--merges", "--end-of-options", &range, "--"],
        &repo.workdir,
        "doMergeCommitsExistAfterCommit",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    Ok(out.exit_code == 0 && !out.stdout_str().trim().is_empty())
}

/// `git merge-base a b`.
pub fn get_merge_base(repo: &Repo, first: &str, second: &str) -> Result<Option<String>> {
    let out = git_with(
        ["merge-base", "--end-of-options", first, second],
        &repo.workdir,
        "getMergeBase",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code != 0 {
        return Ok(None);
    }
    Ok(Some(out.stdout_str().trim().to_string()))
}

/// Determine the repository's default branch name (e.g. from
/// `refs/remotes/origin/HEAD`, falling back to `init.defaultBranch`/main).
pub fn find_default_branch(repo: &Repo, branches: &[Branch], remote: Option<&str>) -> Option<Branch> {
    let remote = remote.unwrap_or("origin");
    let head_ref = format!("refs/remotes/{remote}/HEAD");
    let out = git_with(
        ["symbolic-ref", "-q", &head_ref],
        &repo.workdir,
        "getRemoteHEAD",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )
    .ok()?;
    let target = (out.exit_code == 0).then(|| out.stdout_str().trim().to_string());
    find_default_branch_from(repo, branches, Some(remote), target.as_deref())
}

/// [`find_default_branch`] with the remote HEAD's target already known (from
/// [`get_branches_and_symrefs`]); `None` when the remote has no HEAD.
pub fn find_default_branch_from(repo: &Repo, branches: &[Branch], remote: Option<&str>, remote_head_target: Option<&str>) -> Option<Branch> {
    let remote = remote.unwrap_or("origin");
    let name = match remote_head_target {
        Some(t) => t.trim_start_matches(&format!("refs/remotes/{remote}/")).to_string(),
        None => crate::config::get_config_value(repo, "init.defaultBranch", false)
            .ok()
            .flatten()
            .unwrap_or_else(|| "main".into()),
    };
    branches
        .iter()
        .find(|b| b.branch_type == BranchType::Local && b.name == name)
        .or_else(|| {
            let remote_name = format!("{remote}/{name}");
            branches.iter().find(|b| b.branch_type == BranchType::Remote && b.name == remote_name)
        })
        .or_else(|| {
            ["main", "master"]
                .iter()
                .find_map(|n| branches.iter().find(|b| b.branch_type == BranchType::Local && b.name == *n))
        })
        .cloned()
}

/// Set the upstream of the current branch.
pub fn set_upstream(repo: &Repo, branch: &str, upstream: &str) -> Result<()> {
    git(["branch", &format!("--set-upstream-to={upstream}"), branch], &repo.workdir, "setUpstream")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------

pub fn get_all_tags(repo: &Repo) -> Result<Vec<Tag>> {
    // `lstrip=2`, not `short`: see `get_branches_and_symrefs`.
    let parser = ForEachRefParser::new(&["%(refname:lstrip=2)", "%(objectname)", "%(*objectname)"]);
    let mut args: Vec<String> = vec!["for-each-ref".into()];
    args.extend(parser.format_args.iter().cloned());
    args.push("refs/tags".into());
    let out = git(&args, &repo.workdir, "getAllTags")?;
    Ok(parser
        .parse(&out.stdout_str())
        .into_iter()
        .map(|r| Tag {
            name: r[0].clone(),
            sha: if r[2].is_empty() { r[1].clone() } else { r[2].clone() },
        })
        .collect())
}

pub fn create_tag(repo: &Repo, name: &str, target_sha: &str) -> Result<()> {
    git(["tag", "-a", "-m", "", "--", name, target_sha], &repo.workdir, "createTag")?;
    Ok(())
}

pub fn delete_tag(repo: &Repo, name: &str) -> Result<()> {
    git(["tag", "-d", "--", name], &repo.workdir, "deleteTag")?;
    Ok(())
}

/// Tags that exist locally but not on the remote; pushed with `--follow-tags`.
pub fn get_tags_to_push(repo: &Repo, remote: &str) -> Result<Vec<String>> {
    let out = git_with(
        ["ls-remote", "--tags", "--", remote],
        &repo.workdir,
        "lsRemoteTags",
        GitOptions {
            success_exit_codes: Some(&[0, 2, 128]),
            ..Default::default()
        },
    );
    let remote_tags: HashSet<String> = match out {
        Ok(o) if o.exit_code == 0 => o
            .stdout_str()
            .lines()
            .filter_map(|l| l.split('\t').nth(1))
            .map(|r| r.trim_start_matches("refs/tags/").trim_end_matches("^{}").to_string())
            .collect(),
        _ => return Ok(Vec::new()),
    };
    Ok(get_all_tags(repo)?
        .into_iter()
        .map(|t| t.name)
        .filter(|n| !remote_tags.contains(n))
        .collect())
}

// ---------------------------------------------------------------------------
// Remotes
// ---------------------------------------------------------------------------

pub fn get_remotes(repo: &Repo) -> Result<Vec<Remote>> {
    let out = git(["remote", "-v"], &repo.workdir, "getRemotes")?;
    let mut remotes: Vec<Remote> = Vec::new();
    for line in out.stdout_str().lines() {
        if let Some((name, url)) = parse_remote_line(line) {
            if !remotes.iter().any(|r| r.name == name) {
                remotes.push(Remote { name: name.into(), url: url.into() });
            }
        }
    }
    Ok(remotes)
}

/// Parse a `git remote -v` fetch line: `name\turl (fetch)`, optionally
/// followed by ` [filter]` for partial clones. The URL may contain spaces
/// (local paths), so it's everything up to the last " (fetch)".
fn parse_remote_line(line: &str) -> Option<(&str, &str)> {
    let (name, rest) = line.split_once('\t')?;
    let url = &rest[..rest.rfind(" (fetch)")?];
    (!name.is_empty() && !url.is_empty()).then_some((name, url))
}

pub fn add_remote(repo: &Repo, name: &str, url: &str) -> Result<()> {
    git(["remote", "add", "--", name, url], &repo.workdir, "addRemote")?;
    Ok(())
}

pub fn remove_remote(repo: &Repo, name: &str) -> Result<()> {
    git(["remote", "remove", "--", name], &repo.workdir, "removeRemote")?;
    Ok(())
}

pub fn set_remote_url(repo: &Repo, name: &str, url: &str) -> Result<()> {
    git(["remote", "set-url", "--", name, url], &repo.workdir, "setRemoteURL")?;
    Ok(())
}

pub fn get_remote_url(repo: &Repo, name: &str) -> Result<Option<String>> {
    let out = git_with(
        ["remote", "get-url", "--", name],
        &repo.workdir,
        "getRemoteURL",
        GitOptions {
            success_exit_codes: Some(&[0, 2, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code != 0 {
        return Ok(None);
    }
    Ok(Some(out.stdout_str().trim().to_string()))
}

/// Pick the remote to use for the current branch: the upstream's remote,
/// the preferred remote, `origin`, or the first remote.
pub fn pick_remote(remotes: &[Remote], tip: &Tip, preferred: Option<&str>) -> Option<Remote> {
    if let Some(p) = preferred {
        if let Some(r) = remotes.iter().find(|r| r.name == p) {
            return Some(r.clone());
        }
    }
    if let Some(up) = tip.branch().and_then(|b| b.upstream_remote_name()) {
        if let Some(r) = remotes.iter().find(|r| r.name == up) {
            return Some(r.clone());
        }
    }
    remotes
        .iter()
        .find(|r| r.name == "origin")
        .or_else(|| remotes.first())
        .cloned()
}

/// Validate a proposed branch name against existing branches.
pub fn validate_new_branch_name(name: &str, existing: &[Branch]) -> std::result::Result<String, String> {
    let sanitized = sanitized_ref_name(name);
    if sanitized.is_empty() {
        return Err("Branch name cannot be empty".into());
    }
    if sanitized.len() == 40 && sanitized.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Branch name cannot be a 40-character hexadecimal string".into());
    }
    if existing.iter().any(|b| b.branch_type == BranchType::Local && b.name.eq_ignore_ascii_case(&sanitized)) {
        return Err(format!("A branch named {sanitized} already exists"));
    }
    Ok(sanitized)
}

/// Ensure an operation error is surfaced with the git description.
pub fn into_message(e: &Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod remote_line_tests {
    use super::parse_remote_line;

    #[test]
    fn parses_remote_lines() {
        assert_eq!(parse_remote_line("origin\thttps://h/o/r.git (fetch)"), Some(("origin", "https://h/o/r.git")));
        assert_eq!(parse_remote_line("origin\tD:/My Repos/proj.git (fetch)"), Some(("origin", "D:/My Repos/proj.git")));
        assert_eq!(parse_remote_line("origin\thttps://h/o/r.git (fetch) [blob:none]"), Some(("origin", "https://h/o/r.git")));
        assert_eq!(parse_remote_line("origin\thttps://h/o/r.git (push)"), None);
    }
}
