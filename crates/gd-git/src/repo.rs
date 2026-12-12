//! Repository handle plus port of `lib/git/rev-parse.ts`.

use crate::core::{git, git_with, Error, GitOptions, Result};
use std::path::{Path, PathBuf};

/// A handle to a repository on disk: its working directory and resolved git
/// directory (which differs from `<workdir>/.git` for linked worktrees and
/// submodules).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repo {
    pub workdir: PathBuf,
    pub git_dir: PathBuf,
}

impl Repo {
    /// Resolve the repository rooted at (or containing) `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let out = git(
            ["rev-parse", "--show-toplevel", "--absolute-git-dir"],
            path,
            "openRepository",
        )?;
        let text = out.stdout_str();
        let mut lines = text.lines();
        let top = lines
            .next()
            .ok_or_else(|| Error::Parse("missing toplevel".into()))?;
        let git_dir = lines
            .next()
            .ok_or_else(|| Error::Parse("missing git dir".into()))?;
        Ok(Self {
            workdir: normalize(top),
            git_dir: normalize(git_dir),
        })
    }

    /// Build a handle without spawning git (git dir assumed to be `.git`).
    pub fn assume(workdir: impl Into<PathBuf>) -> Self {
        let workdir = workdir.into();
        let git_dir = workdir.join(".git");
        Self { workdir, git_dir }
    }

    pub fn path(&self) -> &Path {
        &self.workdir
    }

    pub fn git_file(&self, name: &str) -> PathBuf {
        self.git_dir.join(name)
    }
}

/// On Windows git prints paths with forward slashes; normalise them.
pub fn normalize(p: &str) -> PathBuf {
    let p = p.trim();
    #[cfg(windows)]
    {
        PathBuf::from(p.replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(p)
    }
}

/// Port of `RepositoryType` from `rev-parse.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryType {
    Regular { top_level: PathBuf },
    Bare,
    Missing,
    /// The repository is owned by another user and not listed in
    /// `safe.directory`.
    Unsafe { path: String },
}

/// Determine what kind of repository (if any) lives at `path`.
pub fn get_repository_type(path: &Path) -> Result<RepositoryType> {
    if !path.is_dir() {
        return Ok(RepositoryType::Missing);
    }
    let out = git_with(
        ["rev-parse", "--is-bare-repository", "--show-cdup"],
        path,
        "getRepositoryType",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 0 {
        let text = out.stdout_str();
        let mut lines = text.lines();
        let is_bare = lines.next().unwrap_or("").trim();
        if is_bare == "true" {
            return Ok(RepositoryType::Bare);
        }
        let cdup = lines.next().unwrap_or("").trim();
        let top = if cdup.is_empty() {
            path.to_path_buf()
        } else {
            path.join(cdup)
        };
        let top = std::fs::canonicalize(&top).unwrap_or(top);
        return Ok(RepositoryType::Regular {
            top_level: strip_verbatim(top),
        });
    }
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"fatal: detected dubious ownership in repository at '(.+)'").unwrap());
    let re = &*RE;
    if let Some(m) = re.captures(&out.stderr) {
        return Ok(RepositoryType::Unsafe {
            path: m[1].to_string(),
        });
    }
    Ok(RepositoryType::Missing)
}

/// [`get_repository_type`] and, for a regular repository, [`Repo::open`] in a
/// single `git rev-parse` (one process start instead of two).
pub fn open_repository(path: &Path) -> Result<(RepositoryType, Option<Repo>)> {
    if !path.is_dir() {
        return Ok((RepositoryType::Missing, None));
    }
    let out = git_with(
        ["rev-parse", "--is-bare-repository", "--absolute-git-dir", "--show-toplevel"],
        path,
        "openRepository",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    let text = out.stdout_str();
    let lines: Vec<&str> = text.lines().collect();
    // rev-parse prints as it goes, so a bare repository still reports
    // "true" before `--show-toplevel` fails.
    if lines.first().map(|l| l.trim()) == Some("true") {
        return Ok((RepositoryType::Bare, None));
    }
    if out.exit_code == 0 && lines.len() >= 3 {
        let repo = Repo {
            workdir: normalize(lines[2]),
            git_dir: normalize(lines[1]),
        };
        let top = std::fs::canonicalize(&repo.workdir).map(strip_verbatim).unwrap_or_else(|_| repo.workdir.clone());
        return Ok((RepositoryType::Regular { top_level: top }, Some(repo)));
    }
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"fatal: detected dubious ownership in repository at '(.+)'").unwrap());
    if let Some(m) = RE.captures(&out.stderr) {
        return Ok((RepositoryType::Unsafe { path: m[1].to_string() }, None));
    }
    Ok((RepositoryType::Missing, None))
}

/// `std::fs::canonicalize` on Windows produces `\\?\C:\...` paths; strip the
/// verbatim prefix so paths look normal and work with git.
pub fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

/// Is the given path the top level of a git repository?
pub fn is_git_repository(path: &Path) -> bool {
    match get_repository_type(path) {
        // A subfolder of another repository also resolves as Regular; only
        // the repository's own top level counts.
        Ok(RepositoryType::Regular { top_level }) => {
            let here = std::fs::canonicalize(path).map(strip_verbatim).unwrap_or_else(|_| path.to_path_buf());
            here == top_level
        }
        _ => false,
    }
}

/// Resolve a revision to a SHA. Returns `None` if it doesn't exist.
pub fn rev_parse(repo: &Repo, rev: &str) -> Result<Option<String>> {
    let out = git_with(
        ["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")],
        &repo.workdir,
        "revParse",
        GitOptions {
            success_exit_codes: Some(&[0, 1, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 0 {
        Ok(Some(out.stdout_str().trim().to_string()))
    } else {
        Ok(None)
    }
}

/// Add a directory to the global `safe.directory` list.
pub fn add_safe_directory(path: &str) -> Result<()> {
    let cwd = std::env::temp_dir();
    git(
        ["config", "--global", "--add", "safe.directory", path],
        &cwd,
        "addSafeDirectory",
    )?;
    Ok(())
}
