
<img src="./assets/logo.png" alt="Git Desktop RS" width="100px"/>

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

![Git Desktop RS Screenshot](./assets/git-desktop-rs.png)

## Features

- **Repositories:** add, create, clone, alias, group and filter; drag and drop to add.
- **Tabs:** keep several repositories open and switch between them while fetches, pushes and
  other operations keep running in the background. Pin the ones you always keep open.
- **Changes:** partial commits by file, hunk or line; unified and split diffs; discard to the
  Recycle Bin or Trash; co-authors, amend, sign-off, undo last commit; stash.
- **History:** commit list with search, compare to branch, and revert, reset, cherry-pick,
  squash, reorder and tag from the context menu.
- **Branches and worktrees:** create, rename, delete, switch, merge, squash-merge, rebase;
  add and switch worktrees from the toolbar.
- **Conflicts:** resolve with ours or theirs; continue or abort merge, rebase, cherry-pick and revert.
- **Network:** fetch, pull, push, publish, force push with lease, push tags, background fetch.
- **Diffs:** syntax highlighting, image diffs (2-up, swipe, onion skin), binary and submodule diffs.
- **Integrations:** external editors, shells and custom commands; reveal in file manager.
- **Interface:** light, dark and system themes, zoom, SVG icons, AccessKit screen reader
  support, and a file watcher that keeps status current.

## Install

Download the file for your system from the
[latest release](https://github.com/tlephan/git-desktop-rs/releases/latest):

- **Windows:** run `git-desktop-rs-<version>-setup.exe`.
- **macOS 11 or newer** (Apple silicon and Intel): open
  `git-desktop-rs-<version>-macos-universal.dmg` and drag **Git Desktop RS** onto
  **Applications**. The app is not notarized by Apple, so macOS blocks the first launch: try to
  open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway**.
  If a release has no `.dmg`, [build it yourself](#build-and-run).
- **Linux:** unpack `git-desktop-rs-<version>-x86_64-unknown-linux-gnu.tar.gz` and run
  `git-desktop-rs`.

You also need Git; see [Requirements](#requirements).

## Workspace layout

| Crate | Purpose | Ports from Desktop |
|---|---|---|
| `crates/gd-models` | Plain data types (status, diff, branch, commit, …) | `app/src/models` |
| `crates/gd-git` | Git operations by spawning the `git` CLI, plus output parsers | `app/src/lib/git`, `dugite` |
| `crates/gd-core` | App state, per-repository background workers, persistence, integrations | `app/src/lib/stores`, `ui/dispatcher` |
| `crates/gd-app` | egui UI and the `git-desktop-rs` binary | `app/src/ui`, `main-process` |

### Why it's faster

Measured on Windows 11 against GitHub Desktop 4.0.0, on the same machine:

| | Git Desktop RS | GitHub Desktop |
|---|---|---|
| Memory when idle (private bytes) | **~95 MB**, 1 process | ~330 MB, 4 processes |
| Installed size | **23 MB** | 692 MB |
| Launch to visible window (warm) | **0.43 s** | 0.76 s |

That is about 3.5 times less memory and a 30 times smaller install. GitHub Desktop's install
includes its own copy of git (108 MB), and Git Desktop RS uses the git you already have installed.

- One native process instead of Electron's main, GPU, network and renderer processes.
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

**macOS:** building needs the Xcode Command Line Tools (`xcode-select --install`), which also
include git. To build a disk image with one app for Apple silicon and Intel:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
packaging/macos/build-dmg.sh    # writes dist/git-desktop-rs-<version>-macos-universal.dmg
```

An app started from Finder or the Dock doesn't get the `PATH` from your shell profile. The app
adds the Homebrew and MacPorts folders and those in `/etc/paths` and `/etc/paths.d` itself. If a
git hook needs a tool from somewhere else, such as a Node version installed with nvm, start the
app from a terminal:
`"/Applications/Git Desktop RS.app/Contents/MacOS/git-desktop-rs"`.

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

On macOS, use Cmd where this table says Ctrl, except for Open in terminal (Ctrl+`).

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

MIT
