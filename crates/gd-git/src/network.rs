//! Port of `lib/git/fetch.ts`, `pull.ts`, `push.ts` and `clone.ts`.

use crate::config::get_config_value;
use crate::core::{git_with, CancelToken, Credentials, GitOptions, Result};
use crate::progress::{GitProgressParser, ProgressSink, ProgressStep, CLONE_STEPS, FETCH_STEPS, PUSH_STEPS};
use crate::repo::Repo;
use gd_models::*;
use std::path::Path;

/// Options shared by network operations.
#[derive(Default, Clone)]
pub struct NetworkOptions {
    pub credentials: Option<Credentials>,
    pub cancel: Option<CancelToken>,
}

fn run_with_progress(
    args: &[String],
    cwd: &Path,
    name: &str,
    kind: ProgressKind,
    title: &str,
    steps: &'static [ProgressStep],
    progress: Option<&ProgressSink>,
    opts: &NetworkOptions,
) -> Result<()> {
    let mut parser = GitProgressParser::new(steps);
    if let Some(sink) = progress {
        sink(Progress::new(kind, title, 0.0));
    }
    let mut on_line = |line: &str| {
        if let Some(sink) = progress {
            if let Some(value) = parser.parse(line) {
                sink(Progress::new(kind, title, value).with_description(line.to_string()));
            } else if !line.trim().is_empty() {
                // Hooks and remote messages: surface them as the description.
                sink(Progress {
                    kind,
                    title: title.to_string(),
                    value: -1.0,
                    description: Some(line.to_string()),
                });
            }
        }
    };
    git_with(
        args,
        cwd,
        name,
        GitOptions {
            on_stderr_line: Some(&mut on_line),
            credentials: opts.credentials.clone(),
            cancel: opts.cancel.clone(),
            ..Default::default()
        },
    )?;
    if let Some(sink) = progress {
        sink(Progress::new(kind, title, 1.0));
    }
    Ok(())
}

/// `git fetch --prune <remote>`.
pub fn fetch(repo: &Repo, remote: &str, progress: Option<&ProgressSink>, opts: &NetworkOptions) -> Result<()> {
    let mut args: Vec<String> = vec!["fetch".into()];
    if progress.is_some() {
        args.push("--progress".into());
    }
    args.extend(["--prune", "--recurse-submodules=on-demand", "--", remote].map(String::from));
    run_with_progress(
        &args,
        &repo.workdir,
        "fetch",
        ProgressKind::Fetch,
        &format!("Fetching {remote}"),
        FETCH_STEPS,
        progress,
        opts,
    )
}

/// Fetch a single refspec from a remote.
pub fn fetch_refspec(repo: &Repo, remote: &str, refspec: &str, opts: &NetworkOptions) -> Result<()> {
    git_with(
        ["fetch", "--", remote, refspec],
        &repo.workdir,
        "fetchRefspec",
        GitOptions {
            credentials: opts.credentials.clone(),
            cancel: opts.cancel.clone(),
            ..Default::default()
        },
    )?;
    Ok(())
}

/// Fetch every remote.
pub fn fetch_all(repo: &Repo, progress: Option<&ProgressSink>, opts: &NetworkOptions) -> Result<()> {
    let mut args: Vec<String> = vec!["fetch".into(), "--all".into()];
    if progress.is_some() {
        args.push("--progress".into());
    }
    args.extend(["--prune", "--recurse-submodules=on-demand"].map(String::from));
    run_with_progress(
        &args,
        &repo.workdir,
        "fetchAll",
        ProgressKind::Fetch,
        "Fetching all remotes",
        FETCH_STEPS,
        progress,
        opts,
    )
}

/// `git pull <remote>` (fast-forward or merge, honouring the user's
/// `pull.ff` / `pull.rebase` configuration).
pub fn pull(repo: &Repo, remote: &str, progress: Option<&ProgressSink>, opts: &NetworkOptions) -> Result<()> {
    let mut args: Vec<String> = vec!["pull".into()];
    let pull_ff = get_config_value(repo, "pull.ff", false).ok().flatten();
    let pull_rebase = get_config_value(repo, "pull.rebase", false).ok().flatten();
    if pull_ff.is_none() && pull_rebase.is_none() {
        args.push("--ff".into());
    }
    args.push("--recurse-submodules".into());
    if progress.is_some() {
        args.push("--progress".into());
    }
    args.push("--".into());
    args.push(remote.into());
    run_with_progress(
        &args,
        &repo.workdir,
        "pull",
        ProgressKind::Pull,
        &format!("Pulling {remote}"),
        FETCH_STEPS,
        progress,
        opts,
    )
}

/// Options for `git push`.
#[derive(Default, Clone)]
pub struct PushOptions {
    pub set_upstream: bool,
    pub force_with_lease: bool,
    pub no_verify: bool,
    /// Tags to push alongside the branch.
    pub tags_to_push: Vec<String>,
}

/// `git push <remote> <local>:<remote_branch>`.
pub fn push(
    repo: &Repo,
    remote: &str,
    local_branch: &str,
    remote_branch: Option<&str>,
    push_opts: &PushOptions,
    progress: Option<&ProgressSink>,
    opts: &NetworkOptions,
) -> Result<()> {
    let mut args: Vec<String> = vec!["push".into()];
    if push_opts.set_upstream {
        args.push("--set-upstream".into());
    }
    if push_opts.force_with_lease {
        args.push("--force-with-lease".into());
    }
    if push_opts.no_verify {
        args.push("--no-verify".into());
    }
    if progress.is_some() {
        args.push("--progress".into());
    }
    args.push("--".into());
    args.push(remote.into());
    args.push(match remote_branch {
        Some(rb) => format!("{local_branch}:{rb}"),
        None => local_branch.into(),
    });
    args.extend(push_opts.tags_to_push.iter().cloned());
    let title = if push_opts.force_with_lease {
        format!("Force pushing {local_branch} to {remote}")
    } else {
        format!("Pushing {local_branch} to {remote}")
    };
    run_with_progress(&args, &repo.workdir, "push", ProgressKind::Push, &title, PUSH_STEPS, progress, opts)
}

/// Options for `git clone`.
#[derive(Default, Clone)]
pub struct CloneOptions {
    pub branch: Option<String>,
    pub default_branch: Option<String>,
}

/// Clone `url` into `path`.
pub fn clone(url: &str, path: &Path, clone_opts: &CloneOptions, progress: Option<&ProgressSink>, opts: &NetworkOptions) -> Result<()> {
    let default_branch = clone_opts.default_branch.clone().unwrap_or_else(|| "main".into());
    let mut args: Vec<String> = vec![
        "-c".into(),
        format!("init.defaultBranch={default_branch}"),
        "-c".into(),
        "protocol.ext.allow=never".into(),
        "clone".into(),
        "--recursive".into(),
    ];
    if progress.is_some() {
        args.push("--progress".into());
    }
    if let Some(b) = &clone_opts.branch {
        args.push("-b".into());
        args.push(b.clone());
    }
    args.push("--".into());
    args.push(url.into());
    args.push(path.to_string_lossy().into_owned());
    let cwd = path.parent().filter(|p| p.is_dir()).map(|p| p.to_path_buf()).unwrap_or_else(std::env::temp_dir);
    run_with_progress(
        &args,
        &cwd,
        "clone",
        ProgressKind::Clone,
        &format!("Cloning into {}", path.display()),
        CLONE_STEPS,
        progress,
        opts,
    )
}

/// Check whether a remote URL is reachable and readable (`git ls-remote`).
pub fn ls_remote_check(url: &str, opts: &NetworkOptions) -> Result<bool> {
    let cwd = std::env::temp_dir();
    let out = git_with(
        ["ls-remote", "--heads", "--", url],
        &cwd,
        "lsRemote",
        GitOptions {
            success_exit_codes: Some(&[0, 2, 128]),
            credentials: opts.credentials.clone(),
            cancel: opts.cancel.clone(),
            ..Default::default()
        },
    )?;
    Ok(out.exit_code == 0 || out.exit_code == 2)
}
