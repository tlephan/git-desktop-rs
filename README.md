# Git Desktop RS

A native Rust rewrite of [GitHub Desktop](https://github.com/desktop/desktop) as a
**local git client**. It keeps Desktop's workflows, layout and keyboard shortcuts, and replaces
Electron, React and TypeScript with a single native binary built on
[egui](https://github.com/emilk/egui).

**Not included:** GitHub.com / GitHub Enterprise integration (sign-in, accounts, pull
requests, CI checks, publishing to GitHub, issue linking, Copilot) and telemetry. The app never
sends usage data anywhere. Remote operations go through the `git` CLI, so your existing
credential helpers (Git Credential Manager, `osxkeychain`, `libsecret`, SSH agents) keep working.
If HTTPS authentication fails, the app asks for a username and password and keeps them in
memory only.

![Git Desktop RS Screenshot](git-desktop-rs.png)

## Features

- Repository list: add, create, clone, remove, alias, group, filter, drag & drop.
- Changes: file list with partial inclusion; unified and split diffs with line and hunk
  selection for partial commits; discard files, lines or hunks to the Recycle Bin; ignore by
  path or extension; commit with co-authors, amend, sign-off; undo the last commit.
- Stash: stash on branch switch, view, restore or discard.
- History: paged commit list, multi-select, changed files and diffs.
  - Context menu: revert, reset, check out, cherry-pick, squash, reorder, amend, create a
    branch or tag from a commit, delete a tag, copy SHA.
  - Search and compare to branch (ahead/behind, merge preview).
- Branches: create, rename, delete (optionally on the remote), switch with an
  uncommitted-changes strategy, merge and squash-merge (conflict preview via `merge-tree`),
  rebase.
- Worktrees: a "Current worktree" toolbar dropdown lists the main and linked worktrees
  (branch, path, missing or locked state) and switches between them; add, rename and delete
  worktrees, and remove ones whose folder is gone. Checking out a branch that another
  worktree holds switches to that worktree.
- Conflicts: resolution dialog with marker counts; use ours or theirs; continue or abort for
  merge, rebase, cherry-pick and revert.
- Network: fetch, pull, push, publish branch, force push (with lease), push tags,
  periodic background fetch, progress reporting.
- Syntax highlighting (syntect); image diffs (2-up, swipe, onion skin); binary and submodule
  diffs; large-diff guard.
- Integrations: detects external editors and shells, supports custom commands, and can reveal
  files in Explorer, Finder or the file manager.
- Light, dark and system themes with a light blue-tinted toolbar in the light theme; zoom; options
  dialog; repository settings (remote, `.gitignore`, local identity).
- Interface: GitHub Primer colors and system UI fonts (Segoe UI and Cascadia Mono on
  Windows, with fallbacks). Icons are a bundled set of 16x16 SVG line icons
  (`crates/gd-app/assets/icons`) tinted to the theme. The UI uses no emoji or symbol
  characters as icons, and `tests/glyphs.rs` enforces this.
- Accessibility: custom widgets (toolbar buttons, tabs, list rows, icon buttons,
  checkboxes) expose names to screen readers through AccessKit.
- A file watcher refreshes status as files change on disk.

See [docs/PARITY.md](docs/PARITY.md) for a module-by-module map from GitHub Desktop to this
codebase.

## Workspace layout

| Crate | Purpose | Ports from Desktop |
|---|---|---|
| `crates/gd-models` | Plain data types (status, diff, branch, commit, …) | `app/src/models` |
| `crates/gd-git` | Git operations by spawning the `git` CLI, plus output parsers | `app/src/lib/git`, `dugite` |
| `crates/gd-core` | App state, per-repository background workers, persistence, integrations | `app/src/lib/stores`, `ui/dispatcher` |
| `crates/gd-app` | egui UI and the `git-desktop-rs` binary | `app/src/ui`, `main-process` |

### Why it's faster

- One native process instead of Electron's main process plus renderer. The binary is a few MB
  and starts in well under a second.
- Git commands run on per-repository worker threads: a serial read queue for status, diffs and
  history, and a serial write queue for commits, checkouts and network operations. The UI thread
  never blocks.
- Long lists (files, commits, diff lines) are virtualized. Only visible rows are laid out.
- Syntax highlighting is computed once per loaded diff and cached.

## Requirements

- Git 2.38 or newer on `PATH` (merge previews need `merge-tree --write-tree`). Set
  `GIT_DESKTOP_GIT` to use another git executable.
- Rust 1.95 or newer (required by egui/eframe 0.38).

## Build and run

```sh
cargo run -p gd-app --release            # builds and starts `git-desktop-rs`
cargo run -p gd-app --release -- <path>  # open/add a repository on launch
cargo test --workspace                   # unit + git integration tests (needs git)
cargo build -p gd-app --release          # release binary only
```

The release binary is `target/release/git-desktop-rs.exe` on Windows (`git-desktop-rs` elsewhere).
On Windows the C runtime is linked statically (see `.cargo/config.toml`), so the `.exe`
runs on its own without the Visual C++ Redistributable. Git still has to be installed.

**Windows:** build from a *Developer Command Prompt for VS* (or after running `vcvars64.bat`)
so the MSVC linker and the Windows SDK libraries are found. If you have a Visual Studio
preview/insiders install without the desktop C++ workload, point the environment at a full
VS / Build Tools install, otherwise linking fails with `LNK1104: cannot open file 'libcmt.lib'`
(or `msvcrt.lib`).

**Windows installer:** releases ship `git-desktop-rs-<version>-setup.exe`, built by the
`Build` workflow with [Inno Setup 6](https://jrsoftware.org/isinfo.php) from
`packaging/windows/git-desktop-rs.iss`. By default it installs for the current user into
`%LOCALAPPDATA%\Programs\Git Desktop RS` with no admin rights; it can also install for all
users. It adds a Start Menu entry, an optional desktop shortcut and an uninstaller.
To build the installer locally, run `iscc` after a release build (the script's header
lists the arguments).

**Linux:** eframe needs the usual X11/Wayland development packages (for example
`libxkbcommon-dev`). File dialogs go through the XDG desktop portal, so a portal
implementation (`xdg-desktop-portal-gtk`, `-kde` or `-gnome`) must be running.

## Data locations

Repositories, preferences and session state are JSON files under the platform config
directory (`%APPDATA%\git-desktop-rs`, `~/.config/git-desktop-rs`,
`~/Library/Application Support/git-desktop-rs`). Override the location with
`GIT_DESKTOP_DATA_DIR`. To add your own `.gitignore` templates, drop `<Name>.gitignore` files in
`<data dir>/gitignore/`.

## Keyboard shortcuts

| Action | Shortcut |
|---|---|
| New / add / clone repository | Ctrl+N / Ctrl+O / Ctrl+Shift+O |
| Changes / History | Ctrl+1 / Ctrl+2 |
| Repository list / Branch list | Ctrl+T / Ctrl+B |
| New / rename / delete branch | Ctrl+Shift+N / Ctrl+Shift+R / Ctrl+Shift+D |
| Push / Pull / Fetch | Ctrl+P / Ctrl+Shift+P / Ctrl+Shift+T |
| Merge / Squash and merge / Rebase into current | Ctrl+Shift+M / Ctrl+Shift+H / Ctrl+Shift+E |
| Compare to branch / Update from default | Ctrl+Shift+B / Ctrl+Shift+U |
| Stash all / Discard all | Ctrl+Shift+S / Ctrl+Shift+Backspace |
| Open in editor / terminal / file manager | Ctrl+Shift+A / Ctrl+` / Ctrl+Shift+F |
| Commit | Ctrl+Enter (in the commit form) |
| Options | Ctrl+, |
| Zoom in / out / reset | Ctrl+= / Ctrl+- / Ctrl+0 |

## License

MIT, like GitHub Desktop, on which this is based.
