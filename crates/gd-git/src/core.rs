//! Port of `app/src/lib/git/core.ts`: spawning git and interpreting results.
//!
//! Like GitHub Desktop (via dugite), every operation shells out to the git
//! executable. This keeps hooks, credential helpers, LFS, signing and every
//! other piece of user configuration working exactly as on the command line.

use crate::error::{description_for_error, parse_error, GitError};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// Errors from the git layer.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Git exited with an unexpected exit code.
    #[error("{description}")]
    Git {
        /// The parsed, known error (if any).
        kind: Option<GitError>,
        /// Human readable description.
        description: String,
        stderr: String,
        stdout: String,
        exit_code: i32,
        /// The command that was run, for logging.
        command: String,
    },
    /// Could not spawn git or read/write its pipes.
    #[error("Failed to run git: {0}")]
    Io(#[from] std::io::Error),
    /// Unexpected output from git.
    #[error("Could not parse git output: {0}")]
    Parse(String),
    /// The operation was cancelled by the user.
    #[error("The operation was cancelled")]
    Cancelled,
    /// Anything else.
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn kind(&self) -> Option<GitError> {
        match self {
            Error::Git { kind, .. } => *kind,
            _ => None,
        }
    }

    pub fn stderr(&self) -> &str {
        match self {
            Error::Git { stderr, .. } => stderr,
            _ => "",
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A cooperative cancellation token for long-running git operations.
#[derive(Clone, Default, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Credentials supplied by the user for an HTTPS remote (the "generic git
/// auth" dialog in Desktop). They are handed to git through the `GIT_ASKPASS`
/// trampoline in [`crate::askpass`].
///
/// `origin` is the `scheme://host[:port]` they were entered for (see
/// [`crate::askpass::credential_origin`]). Only prompts for exactly that
/// origin are answered, so a fetch that reaches another server (a second
/// remote, a submodule URL, a redirect) or the same host over plain `http://`
/// never receives them.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
    pub origin: String,
}

impl std::fmt::Debug for Credentials {
    // Never print the password, even in debug logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("username", &self.username).field("password", &"***").field("origin", &self.origin).finish()
    }
}

/// Options for a git invocation.
#[derive(Default)]
pub struct GitOptions<'a> {
    /// Bytes written to git's stdin.
    pub stdin: Option<Vec<u8>>,
    /// Extra environment variables.
    pub env: Vec<(OsString, OsString)>,
    /// Exit codes treated as success. Defaults to `[0]`.
    pub success_exit_codes: Option<&'a [i32]>,
    /// Errors that the caller handles; when one of these is detected the call
    /// returns `Ok` with `git_error` set instead of an `Err`.
    pub expected_errors: &'a [GitError],
    /// Called with each line (split on `\r` or `\n`) git writes to stderr. Used
    /// for progress reporting.
    pub on_stderr_line: Option<&'a mut dyn FnMut(&str)>,
    /// Cancellation token; the process is killed when cancelled.
    pub cancel: Option<CancelToken>,
    /// Credentials provided through askpass.
    pub credentials: Option<Credentials>,
}

/// The result of running git.
#[derive(Debug, Clone)]
pub struct GitOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub exit_code: i32,
    /// The parsed git error when the exit code wasn't a success code but the
    /// error was expected by the caller.
    pub git_error: Option<GitError>,
}

impl GitOutput {
    /// stdout as UTF-8 (lossy).
    pub fn stdout_str(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

static GIT_PATH: OnceLock<PathBuf> = OnceLock::new();
static ASKPASS_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Override the git executable (default: `git` on PATH, or `$GIT_DESKTOP_GIT`).
pub fn set_git_path(path: PathBuf) {
    let _ = GIT_PATH.set(path);
}

/// Register the program used as `GIT_ASKPASS` (the app re-executes itself with
/// `--askpass`).
pub fn set_askpass_path(path: Option<PathBuf>) {
    let _ = ASKPASS_PATH.set(path);
}

pub fn git_path() -> &'static Path {
    GIT_PATH.get_or_init(|| {
        std::env::var_os("GIT_DESKTOP_GIT")
            .map(PathBuf::from)
            .unwrap_or_else(default_git_path)
    })
}

/// Environment the Git for Windows launcher would have set, when we bypass it
/// (see [`resolve_git_for_windows`]).
static GIT_ENV: OnceLock<Vec<(OsString, OsString)>> = OnceLock::new();

#[cfg(not(windows))]
fn default_git_path() -> PathBuf {
    PathBuf::from("git")
}

#[cfg(windows)]
fn default_git_path() -> PathBuf {
    match resolve_git_for_windows() {
        Some((exe, env)) => {
            let _ = GIT_ENV.set(env);
            exe
        }
        None => PathBuf::from("git"),
    }
}

/// `git` on PATH is normally Git for Windows' `cmd\git.exe` (or `bin\git.exe`):
/// a launcher that sets up the environment and then starts the real
/// `mingw64\bin\git.exe` as a second process. Every call paid for two process
/// creations, roughly 10 ms extra on Windows, and a status refresh runs about
/// ten git commands. Start the real binary directly and set the launcher's
/// environment ourselves: `<root>\mingw64\bin` and `<root>\usr\bin` (bundled
/// ssh, sh for hooks) in front of PATH, plus `MSYSTEM`, `PLINK_PROTOCOL` and
/// `HOME` when unset.
#[cfg(windows)]
fn resolve_git_for_windows() -> Option<(PathBuf, Vec<(OsString, OsString)>)> {
    let path_var = std::env::var_os("PATH")?;
    let found = std::env::split_paths(&path_var).map(|d| d.join("git.exe")).find(|p| p.is_file())?;
    let dir = found.parent()?;
    let dir_name = dir.file_name()?.to_string_lossy().to_ascii_lowercase();
    if dir_name != "cmd" && dir_name != "bin" {
        // Already the real binary (e.g. ...\mingw64\bin) or another git build.
        return None;
    }
    let root = dir.parent()?;
    let (msystem, mingw) = [("MINGW64", "mingw64"), ("CLANGARM64", "clangarm64"), ("MINGW32", "mingw32")].into_iter().find(|(_, m)| root.join(m).join("bin").join("git.exe").is_file())?;
    let mingw_bin = root.join(mingw).join("bin");
    let exe = mingw_bin.join("git.exe");
    let mut dirs = vec![mingw_bin, root.join("usr").join("bin")];
    dirs.extend(std::env::split_paths(&path_var));
    let mut env = vec![(OsString::from("PATH"), std::env::join_paths(dirs).ok()?)];
    if std::env::var_os("MSYSTEM").is_none() {
        env.push(("MSYSTEM".into(), msystem.into()));
    }
    if std::env::var_os("PLINK_PROTOCOL").is_none() {
        env.push(("PLINK_PROTOCOL".into(), "ssh".into()));
    }
    if std::env::var_os("HOME").is_none() {
        let home = match (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH")) {
            (Some(d), Some(p)) if Path::new(&d).join(&p).is_dir() => Some(Path::new(&d).join(&p).into_os_string()),
            _ => std::env::var_os("USERPROFILE"),
        };
        if let Some(home) = home {
            env.push(("HOME".into(), home));
        }
    }
    log::info!("Using {} directly instead of the {} launcher", exe.display(), found.display());
    Some((exe, env))
}

fn base_command(cwd: &Path) -> Command {
    let mut cmd = Command::new(git_path());
    if let Some(env) = GIT_ENV.get() {
        for (k, v) in env {
            cmd.env(k, v);
        }
    }
    cmd.current_dir(cwd);
    // Never block waiting for a terminal prompt; there is no terminal.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("TERM", "dumb");
    // Error detection matches git's English messages; with a translated
    // git (e.g. LANG=de_DE) known errors would go unrecognised. LANGUAGE only
    // affects message catalogs and wins over LC_ALL/LANG for them, so the
    // rest of the user's locale (encodings seen by hooks) is left alone.
    cmd.env("LANGUAGE", "en_US:en");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Mask the userinfo of a URL-like argument: `https://u:t@h/p` →
/// `https://***@h/p`. Other arguments are returned unchanged.
fn redact_url_credentials(arg: &str) -> String {
    if let Some(scheme_end) = arg.find("://") {
        let rest = &arg[scheme_end + 3..];
        let authority_end = rest.find('/').unwrap_or(rest.len());
        if let Some(at) = rest[..authority_end].rfind('@') {
            return format!("{}://***{}", &arg[..scheme_end], &rest[at..]);
        }
    }
    arg.to_string()
}

/// Run git with default options.
pub fn git<I, S>(args: I, cwd: &Path, name: &str) -> Result<GitOutput>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    git_with(args, cwd, name, GitOptions::default())
}

/// Run git with options. Port of `git()` in `core.ts`.
pub fn git_with<I, S>(args: I, cwd: &Path, name: &str, mut opts: GitOptions<'_>) -> Result<GitOutput>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<OsString> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
    // Used for logs and error messages, so credentials embedded in a URL
    // (`https://user:token@host/...`) are masked.
    let command_line = format!(
        "git {}",
        args.iter()
            .map(|a| redact_url_credentials(&a.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let started = Instant::now();

    let mut cmd = base_command(cwd);
    cmd.args(&args);
    for (k, v) in &opts.env {
        cmd.env(k, v);
    }
    // Held until git exits: dropping it revokes the askpass token.
    let mut _askpass_session = None;
    if let Some(creds) = opts.credentials.take() {
        if let Some(Some(askpass)) = ASKPASS_PATH.get() {
            // Only a one-time token reaches git's environment; the helper
            // trades it for the answer over a loopback socket.
            if let Some(session) = crate::askpass::register(creds) {
                cmd.env("GIT_ASKPASS", askpass);
                cmd.env(crate::askpass::ASKPASS_PORT_ENV, session.port().to_string());
                cmd.env(crate::askpass::ASKPASS_TOKEN_ENV, session.token());
                // Make sure git asks our helper rather than a credential manager.
                cmd.env("GCM_INTERACTIVE", "never");
                _askpass_session = Some(session);
            }
        }
    }
    cmd.stdin(if opts.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::Other(
                "Git could not be found. Install Git from https://git-scm.com/downloads and make sure it is on your PATH, or set GIT_DESKTOP_GIT."
                    .into(),
            )
        } else {
            Error::Io(e)
        }
    })?;

    // Feed stdin on a separate thread to avoid pipe deadlocks.
    let stdin_thread = match (opts.stdin.take(), child.stdin.take()) {
        (Some(data), Some(mut pipe)) => Some(std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
            drop(pipe);
        })),
        _ => None,
    };

    let mut stdout_pipe = child.stdout.take().expect("piped stdout");
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });

    // Read stderr on this thread so progress callbacks run synchronously.
    let mut stderr_pipe = child.stderr.take().expect("piped stderr");
    let mut stderr_bytes = Vec::new();
    let cancel = opts.cancel.clone();
    let cancelled_flag = Arc::new(AtomicBool::new(false));

    // Watchdog for cancellation: kills the process when the token flips.
    let watchdog = cancel.as_ref().map(|token| {
        let token = token.clone();
        let pid = child.id();
        let flag = cancelled_flag.clone();
        let done = Arc::new(AtomicBool::new(false));
        let done2 = done.clone();
        let handle = std::thread::spawn(move || {
            while !done2.load(Ordering::SeqCst) {
                if token.is_cancelled() {
                    flag.store(true, Ordering::SeqCst);
                    kill_pid(pid);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        (done, handle)
    });

    {
        let mut chunk = [0u8; 8192];
        let mut line_buf: Vec<u8> = Vec::new();
        loop {
            let n = match stderr_pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            stderr_bytes.extend_from_slice(&chunk[..n]);
            if let Some(cb) = opts.on_stderr_line.as_mut() {
                for &b in &chunk[..n] {
                    if b == b'\r' || b == b'\n' {
                        if !line_buf.is_empty() {
                            cb(&String::from_utf8_lossy(&line_buf));
                            line_buf.clear();
                        }
                    } else {
                        line_buf.push(b);
                    }
                }
            }
        }
        if let Some(cb) = opts.on_stderr_line.as_mut() {
            if !line_buf.is_empty() {
                cb(&String::from_utf8_lossy(&line_buf));
            }
        }
    }

    let status = child.wait();
    // Stop the watchdog as soon as git has exited, so a cancel arriving while
    // the pipe threads finish neither reports a finished operation as
    // cancelled nor kills a PID that is no longer ours.
    if let Some((done, handle)) = watchdog {
        done.store(true, Ordering::SeqCst);
        let _ = handle.join();
    }
    let status = status?;
    let stdout = stdout_thread.join().unwrap_or_default();
    if let Some(t) = stdin_thread {
        let _ = t.join();
    }

    if cancelled_flag.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }

    let exit_code = status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    let elapsed = started.elapsed();
    if elapsed.as_millis() > 1000 {
        log::info!("{name}: '{command_line}' took {} ms", elapsed.as_millis());
    } else {
        log::debug!("{name}: '{command_line}' took {} ms", elapsed.as_millis());
    }

    let success_codes = opts.success_exit_codes.unwrap_or(&[0]);
    if success_codes.contains(&exit_code) {
        return Ok(GitOutput {
            stdout,
            stderr,
            exit_code,
            git_error: None,
        });
    }

    let stdout_text = String::from_utf8_lossy(&stdout).into_owned();
    let kind = parse_error(&stderr).or_else(|| parse_error(&stdout_text));

    if let Some(k) = kind {
        if opts.expected_errors.contains(&k) {
            return Ok(GitOutput {
                stdout,
                stderr,
                exit_code,
                git_error: Some(k),
            });
        }
    }

    let description = match kind {
        Some(k) => description_for_error(k, &stderr),
        None => {
            let msg = if stderr.trim().is_empty() {
                stdout_text.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            if msg.is_empty() {
                format!("Git exited with code {exit_code} ({name})")
            } else {
                msg
            }
        }
    };

    log::error!("{name}: '{command_line}' exited with {exit_code}: {}", stderr.trim());

    Err(Error::Git {
        kind,
        description,
        stderr,
        stdout: stdout_text,
        exit_code,
        command: command_line,
    })
}

#[cfg(windows)]
fn kill_pid(pid: u32) {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

#[cfg(not(windows))]
fn kill_pid(pid: u32) {
    let _ = Command::new("kill").arg("-TERM").arg(pid.to_string()).status();
}

/// Parse the SHA of a newly created commit from `git commit` output.
/// Port of `parseCommitSHA` from `core.ts`.
pub fn parse_commit_sha(output: &GitOutput) -> Option<String> {
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\[.+?\s+(?:\(root-commit\)\s+)?([0-9a-f]+)\]").unwrap());
    let text = output.stdout_str();
    text.lines()
        .find_map(|l| RE.captures(l).map(|m| m[1].to_string()))
}

/// Returns the version of git, e.g. `2.45.1.windows.1`.
pub fn git_version() -> Result<String> {
    let cwd = std::env::temp_dir();
    let out = git(["--version"], &cwd, "gitVersion")?;
    let s = out.stdout_str();
    Ok(s.trim().trim_start_matches("git version ").to_string())
}

/// Split a NUL-delimited buffer.
pub fn split_nul(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    data.split(|b| *b == 0)
}

/// Lossy UTF-8 conversion helper.
pub fn lossy(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

#[cfg(test)]
mod redact_tests {
    use super::redact_url_credentials;

    #[test]
    fn masks_userinfo_only() {
        assert_eq!(redact_url_credentials("https://user:tok@github.com/o/r.git"), "https://***@github.com/o/r.git");
        assert_eq!(redact_url_credentials("https://github.com/o/r.git"), "https://github.com/o/r.git");
        assert_eq!(redact_url_credentials("git@github.com:o/r.git"), "git@github.com:o/r.git");
        assert_eq!(redact_url_credentials("--depth"), "--depth");
    }
}
