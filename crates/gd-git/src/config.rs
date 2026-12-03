//! Port of `lib/git/config.ts`.

use crate::core::{git, git_with, GitOptions, Result};
use crate::repo::Repo;
use std::path::Path;

fn config_value_in(cwd: &Path, args: &[&str], name: &str) -> Result<Option<String>> {
    let out = git_with(
        args,
        cwd,
        name,
        GitOptions {
            success_exit_codes: Some(&[0, 1]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 1 {
        return Ok(None);
    }
    let text = out.stdout_str();
    let value = text.split('\0').next().unwrap_or("").to_string();
    Ok(Some(value))
}

/// Read a config value for a repository (all scopes). When `only_local`
/// is set, only the repository's own config is consulted.
pub fn get_config_value(repo: &Repo, key: &str, only_local: bool) -> Result<Option<String>> {
    let mut args = vec!["config", "-z"];
    if only_local {
        args.push("--local");
    }
    args.extend(["--get", key]);
    config_value_in(&repo.workdir, &args, "getConfigValue")
}

/// Read a global config value.
pub fn get_global_config_value(key: &str) -> Result<Option<String>> {
    let cwd = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    config_value_in(&cwd, &["config", "-z", "--global", "--get", key], "getGlobalConfigValue")
}

/// Read a boolean config value (`--type=bool`).
pub fn get_global_bool_config_value(key: &str) -> Result<Option<bool>> {
    let cwd = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    Ok(config_value_in(&cwd, &["config", "-z", "--global", "--type=bool", "--get", key], "getGlobalBoolConfigValue")?.map(|v| v == "true"))
}

/// Set a global config value.
pub fn set_global_config_value(key: &str, value: &str) -> Result<()> {
    let cwd = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    git(["config", "--global", "--replace-all", key, value], &cwd, "setGlobalConfigValue")?;
    Ok(())
}

/// Set a repository-local config value.
pub fn set_config_value(repo: &Repo, key: &str, value: &str) -> Result<()> {
    git(["config", "--local", "--replace-all", key, value], &repo.workdir, "setConfigValue")?;
    Ok(())
}

/// Remove a repository-local config value.
pub fn remove_config_value(repo: &Repo, key: &str) -> Result<()> {
    git_with(
        ["config", "--local", "--unset-all", key],
        &repo.workdir,
        "removeConfigValue",
        GitOptions {
            success_exit_codes: Some(&[0, 5]),
            ..Default::default()
        },
    )?;
    Ok(())
}

/// The commit identity git would use for a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: Option<String>,
    pub email: Option<String>,
}

pub fn get_identity(repo: Option<&Repo>) -> Identity {
    match repo {
        Some(r) => Identity {
            name: get_config_value(r, "user.name", false).ok().flatten(),
            email: get_config_value(r, "user.email", false).ok().flatten(),
        },
        None => Identity {
            name: get_global_config_value("user.name").ok().flatten(),
            email: get_global_config_value("user.email").ok().flatten(),
        },
    }
}

/// The default branch for new repositories.
pub fn get_default_branch() -> String {
    get_global_config_value("init.defaultBranch")
        .ok()
        .flatten()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "main".into())
}
