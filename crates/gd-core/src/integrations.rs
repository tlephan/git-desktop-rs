//! Port of `lib/editors/*`, `lib/shells/*` and `lib/app-shell.ts`: detecting
//! and launching external editors and shells, revealing files and opening
//! URLs.

use std::path::{Path, PathBuf};
use std::process::Command;

/// An external editor that was found on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundEditor {
    pub name: String,
    pub path: PathBuf,
    /// Whether the editor expects to be launched through a shell (`.cmd`).
    pub uses_shell: bool,
}

struct EditorSpec {
    name: &'static str,
    /// Executable names to look up on PATH.
    commands: &'static [&'static str],
    /// Install locations relative to well-known roots (Windows).
    #[allow(dead_code)]
    windows_paths: &'static [&'static str],
    /// macOS application bundles.
    #[allow(dead_code)]
    mac_apps: &'static [&'static str],
}

const EDITORS: &[EditorSpec] = &[
    EditorSpec {
        name: "Visual Studio Code",
        commands: &["code"],
        windows_paths: &[r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe", r"%PROGRAMFILES%\Microsoft VS Code\Code.exe"],
        mac_apps: &["/Applications/Visual Studio Code.app"],
    },
    EditorSpec {
        name: "Visual Studio Code (Insiders)",
        commands: &["code-insiders"],
        windows_paths: &[r"%LOCALAPPDATA%\Programs\Microsoft VS Code Insiders\Code - Insiders.exe"],
        mac_apps: &["/Applications/Visual Studio Code - Insiders.app"],
    },
    EditorSpec {
        name: "VSCodium",
        commands: &["codium"],
        windows_paths: &[r"%LOCALAPPDATA%\Programs\VSCodium\VSCodium.exe", r"%PROGRAMFILES%\VSCodium\VSCodium.exe"],
        mac_apps: &["/Applications/VSCodium.app"],
    },
    EditorSpec {
        name: "Cursor",
        commands: &["cursor"],
        windows_paths: &[r"%LOCALAPPDATA%\Programs\cursor\Cursor.exe"],
        mac_apps: &["/Applications/Cursor.app"],
    },
    EditorSpec {
        name: "Zed",
        commands: &["zed", "zeditor"],
        windows_paths: &[r"%LOCALAPPDATA%\Programs\Zed\Zed.exe"],
        mac_apps: &["/Applications/Zed.app"],
    },
    EditorSpec {
        name: "Sublime Text",
        commands: &["subl"],
        windows_paths: &[r"%PROGRAMFILES%\Sublime Text\sublime_text.exe", r"%PROGRAMFILES%\Sublime Text 3\sublime_text.exe"],
        mac_apps: &["/Applications/Sublime Text.app"],
    },
    EditorSpec {
        name: "Notepad++",
        commands: &["notepad++"],
        windows_paths: &[r"%PROGRAMFILES%\Notepad++\notepad++.exe", r"%PROGRAMFILES(X86)%\Notepad++\notepad++.exe"],
        mac_apps: &[],
    },
    EditorSpec {
        name: "JetBrains IntelliJ IDEA",
        commands: &["idea", "idea64"],
        windows_paths: &[],
        mac_apps: &["/Applications/IntelliJ IDEA.app", "/Applications/IntelliJ IDEA CE.app"],
    },
    EditorSpec {
        name: "JetBrains Rider",
        commands: &["rider", "rider64"],
        windows_paths: &[],
        mac_apps: &["/Applications/Rider.app"],
    },
    EditorSpec {
        name: "JetBrains RustRover",
        commands: &["rustrover", "rustrover64"],
        windows_paths: &[],
        mac_apps: &["/Applications/RustRover.app"],
    },
    EditorSpec {
        name: "JetBrains WebStorm",
        commands: &["webstorm", "webstorm64"],
        windows_paths: &[],
        mac_apps: &["/Applications/WebStorm.app"],
    },
    EditorSpec {
        name: "Vim (gVim)",
        commands: &["gvim"],
        windows_paths: &[],
        mac_apps: &[],
    },
    EditorSpec {
        name: "Neovim (Neovide)",
        commands: &["neovide"],
        windows_paths: &[],
        mac_apps: &["/Applications/Neovide.app"],
    },
    EditorSpec {
        name: "Kate",
        commands: &["kate"],
        windows_paths: &[],
        mac_apps: &[],
    },
    EditorSpec {
        name: "Emacs",
        commands: &["emacs"],
        windows_paths: &[],
        mac_apps: &["/Applications/Emacs.app"],
    },
];

/// Look up an executable on PATH (honouring PATHEXT on Windows).
pub fn which(command: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: Vec<String> = std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into())
        .split(';')
        .map(|s| s.to_lowercase())
        .collect();
    for dir in std::env::split_paths(&path) {
        #[cfg(windows)]
        {
            for ext in &exts {
                let candidate = dir.join(format!("{command}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let candidate = dir.join(command);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(windows)]
fn expand_env(path: &str) -> PathBuf {
    let re = regex::Regex::new(r"%([^%]+)%").unwrap();
    let expanded = re.replace_all(path, |c: &regex::Captures| std::env::var(&c[1]).unwrap_or_default());
    PathBuf::from(expanded.into_owned())
}

/// Find all supported editors installed on this machine.
pub fn find_editors() -> Vec<FoundEditor> {
    let mut found = Vec::new();
    for spec in EDITORS {
        #[cfg(windows)]
        {
            if let Some(p) = spec.windows_paths.iter().map(|p| expand_env(p)).find(|p| p.is_file()) {
                found.push(FoundEditor {
                    name: spec.name.into(),
                    path: p,
                    uses_shell: false,
                });
                continue;
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(app) = spec.mac_apps.iter().find(|a| Path::new(a).exists()) {
                found.push(FoundEditor {
                    name: spec.name.into(),
                    path: PathBuf::from(app),
                    uses_shell: false,
                });
                continue;
            }
        }
        if let Some(p) = spec.commands.iter().find_map(|c| which(c)) {
            let uses_shell = p
                .extension()
                .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
                .unwrap_or(false);
            found.push(FoundEditor {
                name: spec.name.into(),
                path: p,
                uses_shell,
            });
        }
    }
    found
}

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Split a custom command line into program + args; `%TARGET_PATH%` is
/// replaced with the target, otherwise the target is appended.
fn custom_command(template: &str, target: &Path) -> Option<Command> {
    let target_s = target.to_string_lossy();
    let mut parts = shell_words(template);
    if parts.is_empty() {
        return None;
    }
    let has_placeholder = parts.iter().any(|p| p.contains("%TARGET_PATH%"));
    for p in parts.iter_mut() {
        *p = p.replace("%TARGET_PATH%", &target_s);
    }
    if !has_placeholder {
        parts.push(target_s.into_owned());
    }
    let mut cmd = Command::new(&parts[0]);
    cmd.args(&parts[1..]);
    Some(cmd)
}

/// Minimal shell-like word splitting supporting double quotes.
fn shell_words(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for c in s.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Open `target` (a file or folder) in an external editor.
pub fn launch_editor(editor: &FoundEditor, target: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    if editor.path.extension().map(|e| e == "app").unwrap_or(false) {
        Command::new("open").arg("-a").arg(&editor.path).arg(target).spawn()?;
        return Ok(());
    }
    let mut cmd = Command::new(&editor.path);
    cmd.arg(target);
    if editor.uses_shell {
        // A .cmd/.bat launcher. Spawning it directly (not via `cmd /C`) lets
        // std escape the argument for cmd.exe (Rust ≥ 1.77), so a path with
        // spaces, `&` or `%` is passed through as one literal argument
        // instead of being interpreted by the shell.
        no_window(&mut cmd);
    }
    cmd.spawn()?;
    Ok(())
}

/// Open `target` using a user-provided command template.
pub fn launch_custom(template: &str, target: &Path, cwd: Option<&Path>) -> std::io::Result<()> {
    let mut cmd = custom_command(template, target).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Empty custom command"))?;
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.spawn()?;
    Ok(())
}

/// A shell that can be opened in a repository folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundShell {
    pub name: String,
    pub path: PathBuf,
}

/// Find supported shells. Port of `lib/shells/*`.
pub fn find_shells() -> Vec<FoundShell> {
    let mut shells = Vec::new();
    #[cfg(windows)]
    {
        if let Some(p) = which("wt") {
            shells.push(FoundShell {
                name: "Windows Terminal".into(),
                path: p,
            });
        }
        if let Some(p) = which("pwsh") {
            shells.push(FoundShell {
                name: "PowerShell Core".into(),
                path: p,
            });
        }
        if let Some(p) = which("powershell") {
            shells.push(FoundShell {
                name: "PowerShell".into(),
                path: p,
            });
        }
        shells.push(FoundShell {
            name: "Command Prompt".into(),
            path: PathBuf::from("cmd.exe"),
        });
        let git_bash = [
            expand_env(r"%PROGRAMFILES%\Git\git-bash.exe"),
            expand_env(r"%LOCALAPPDATA%\Programs\Git\git-bash.exe"),
        ];
        if let Some(p) = git_bash.into_iter().find(|p| p.is_file()) {
            shells.push(FoundShell {
                name: "Git Bash".into(),
                path: p,
            });
        }
    }
    #[cfg(target_os = "macos")]
    {
        shells.push(FoundShell {
            name: "Terminal".into(),
            path: PathBuf::from("/System/Applications/Utilities/Terminal.app"),
        });
        for (name, app) in [("iTerm2", "/Applications/iTerm.app"), ("Warp", "/Applications/Warp.app"), ("Ghostty", "/Applications/Ghostty.app")] {
            if Path::new(app).exists() {
                shells.push(FoundShell {
                    name: name.into(),
                    path: PathBuf::from(app),
                });
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (name, cmd) in [
            ("GNOME Terminal", "gnome-terminal"),
            ("Konsole", "konsole"),
            ("XFCE Terminal", "xfce4-terminal"),
            ("Alacritty", "alacritty"),
            ("Kitty", "kitty"),
            ("WezTerm", "wezterm"),
            ("Tilix", "tilix"),
            ("XTerm", "xterm"),
        ] {
            if let Some(p) = which(cmd) {
                shells.push(FoundShell { name: name.into(), path: p });
            }
        }
    }
    shells
}

/// Open a shell in `dir`.
pub fn launch_shell(shell: &FoundShell, dir: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let mut cmd = match shell.name.as_str() {
            "Windows Terminal" => {
                // wt splits its command line into subcommands at `;` even
                // inside an argument; escape it so a folder name can't add
                // `; new-tab <program>` to the command line.
                let mut c = Command::new(&shell.path);
                c.arg("-d").arg(dir.to_string_lossy().replace(';', "\\;"));
                c
            }
            "Git Bash" => {
                let mut c = Command::new(&shell.path);
                c.arg(format!("--cd={}", dir.display()));
                c
            }
            "Command Prompt" => {
                let mut c = Command::new("cmd.exe");
                c.creation_flags(CREATE_NEW_CONSOLE);
                c
            }
            _ => {
                let mut c = Command::new(&shell.path);
                c.arg("-NoExit").creation_flags(CREATE_NEW_CONSOLE);
                c
            }
        };
        cmd.current_dir(dir).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-a").arg(&shell.path).arg(dir).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new(&shell.path);
        match shell.name.as_str() {
            "GNOME Terminal" | "XFCE Terminal" | "Tilix" => {
                cmd.arg("--working-directory").arg(dir);
            }
            "Konsole" => {
                cmd.arg("--workdir").arg(dir);
            }
            _ => {}
        }
        cmd.current_dir(dir).spawn()?;
        Ok(())
    }
}

/// Reveal a file in the platform file manager. Port of
/// `shell.showItemInFolder`.
pub fn show_item_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer only understands backslashes here (paths joined with a
        // git-relative path contain '/'), and wants `/select,"path"` for
        // paths with spaces. Windows paths cannot contain '"', so wrapping
        // the path in quotes verbatim is safe.
        let native = path.to_string_lossy().replace('/', "\\");
        Command::new("explorer").raw_arg(format!("/select,\"{native}\"")).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        open::that(dir)
    }
}

/// Open a folder in the platform file manager.
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    open::that(path)
}

/// Extensions Windows executes (or hands to a script host) when a file is
/// "opened". Files in a cloned repository are untrusted, so "Open with
/// default program" never launches these.
const EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "com", "scr", "pif", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp", "msc", "lnk",
    "url", "reg", "cpl", "jar", "appref-ms", "application", "settingcontent-ms", "library-ms", "scf", "inf", "gadget", "diagcab",
];

/// Whether opening `path` with its default program would run code.
pub fn is_executable_file(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if cfg!(windows) {
        EXECUTABLE_EXTENSIONS.contains(&ext.as_str())
    } else if cfg!(target_os = "macos") {
        matches!(ext.as_str(), "app" | "command" | "tool" | "terminal" | "pkg" | "mpkg" | "workflow" | "scpt" | "jar")
    } else {
        matches!(ext.as_str(), "desktop" | "sh" | "run" | "appimage" | "jar")
    }
}

/// Open a file with its default application. Executable files are refused.
pub fn open_with_default_app(path: &Path) -> std::io::Result<()> {
    if is_executable_file(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "This file can run code, so it is not opened with its default program. Open it in your editor or reveal it in the file manager instead.",
        ));
    }
    open::that(path)
}

/// Where to download git for this platform, shown when git is not found.
pub const GIT_DOWNLOAD_URL: &str = if cfg!(windows) {
    "https://git-scm.com/downloads/win"
} else if cfg!(target_os = "macos") {
    "https://git-scm.com/downloads/mac"
} else {
    "https://git-scm.com/downloads/linux"
};

/// Open a URL in the default browser (only http/https are allowed).
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Only http(s) URLs can be opened"));
    }
    open::that(url)
}

/// The name of the platform's file manager, for menu labels.
pub fn file_manager_name() -> &'static str {
    if cfg!(windows) {
        "Explorer"
    } else if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "your File Manager"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_to_open_executables() {
        assert!(!is_executable_file(Path::new("docs/readme.md")));
        assert!(!is_executable_file(Path::new("img.png")));
        #[cfg(windows)]
        {
            assert!(is_executable_file(Path::new(r"C:\repo\setup.EXE")));
            assert!(is_executable_file(Path::new("tools/run.cmd")));
            assert!(is_executable_file(Path::new("README.txt.lnk")));
            assert!(open_with_default_app(Path::new("x.bat")).is_err());
        }
    }

    #[test]
    fn splits_words() {
        assert_eq!(shell_words(r#""C:\Program Files\x.exe" --flag %TARGET_PATH%"#), vec![r"C:\Program Files\x.exe", "--flag", "%TARGET_PATH%"]);
    }
}
