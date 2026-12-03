//! Port of `lib/git/submodule.ts`.

use crate::core::{git, git_with, GitOptions, Result};
use crate::repo::Repo;
use gd_models::SubmoduleEntry;

/// List submodules (recursively).
pub fn list_submodules(repo: &Repo) -> Result<Vec<SubmoduleEntry>> {
    if !repo.workdir.join(".gitmodules").exists() {
        return Ok(Vec::new());
    }
    let out = git_with(
        ["submodule", "status", "--", "."],
        &repo.workdir,
        "listSubmodules",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        return Ok(Vec::new());
    }
    // Format: [ +-U]<sha> <path> (<describe>)
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^.([^ ]+) (.+?)(?: \((.+)\))?$").unwrap());
    let re = &*RE;
    Ok(out
        .stdout_str()
        .lines()
        .filter_map(|l| {
            let m = re.captures(l)?;
            Some(SubmoduleEntry {
                sha: m[1].to_string(),
                path: m[2].to_string(),
                describe: m.get(3).map(|d| d.as_str().to_string()).unwrap_or_default(),
            })
        })
        .collect())
}

/// Reset submodules to the commit recorded in the superproject.
pub fn reset_submodule_paths(repo: &Repo, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec!["submodule", "update", "--recursive", "--force", "--"];
    args.extend(paths.iter().map(|s| s.as_str()));
    git(args, &repo.workdir, "updateSubmodule")?;
    Ok(())
}
