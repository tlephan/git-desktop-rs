# Architecture

Git Desktop RS is a native Rust desktop git client. It is a port of GitHub Desktop without the GitHub.com integration. It is built on egui/eframe and does every git operation by running the `git` command-line tool.

This document explains how the pieces fit together. For build commands and coding conventions, see [AGENTS.md](AGENTS.md). For how each GitHub Desktop module maps to this code, see [docs/PARITY.md](docs/PARITY.md).

## Crates

The workspace has four crates. Each depends only on the crates before it.

```mermaid
flowchart LR
    models["gd-models<br/><i>plain data types</i>"]
    git["gd-git<br/><i>git operations</i>"]
    core["gd-core<br/><i>state, workers, persistence</i>"]
    app["gd-app<br/><i>egui UI + binary</i>"]

    app --> core --> git --> models
    app --> git
    app --> models
    core --> models

    git -. spawns .-> cli[["git CLI"]]
    core -. watches .-> fs[("working directory")]
    core -. reads/writes .-> data[("data dir JSON")]
    app -. renders with .-> egui[["egui / eframe"]]
```

| Crate | What it holds | Main modules |
|---|---|---|
| `gd-models` | Domain types with no I/O: `Repository`, `Branch`, `Commit`, `Diff`, `WorkingDirectoryStatus`, `Preferences`, `Progress` and similar. | `status`, `diff`, `commit`, `branch`, `repository` |
| `gd-git` | One function per git operation. Each one runs `git` through `core::git_with`, then parses what it prints into `gd-models` types. | `core` (process spawning, errors), `status`, `diff`, `patch`, `stage`, `log`, `refs`, `network`, `multi` (merge, rebase, cherry-pick, squash, reorder), `askpass` |
| `gd-core` | `AppStore`, the single source of application state, plus the background workers, the file watcher, persistence and the editor/shell integrations. | `store`, `repo_state`, `worker`, `watcher`, `persist`, `integrations`, `templates` |
| `gd-app` | The egui UI and `main.rs`. It reads state from `AppStore` and calls its methods; it never runs git itself. | `app` (shell, menu, shortcuts), `toolbar`, `changes`, `history`, `diff_view`, `dialogs/*`, `theme`, `widgets`, `icons`, `highlight` |

## Threads

The UI thread owns all state. Git runs on worker threads, and their results come back to the UI thread as closures sent over a channel.

```mermaid
flowchart TB
    subgraph UI["UI thread"]
        direction TB
        App["GitDesktopApp<br/>(eframe::App)"]
        UiState["UiState<br/>dialogs, foldouts, filters, diff view state"]
        Store["AppStore<br/>repositories, repo_states, preferences, notices"]
        App --- UiState
        App --- Store
    end

    subgraph Workers["Per-repository workers (created on first use)"]
        direction TB
        R["repo-N-Read<br/>status, diffs"]
        H["repo-N-History<br/>history list, commit details"]
        W["repo-N-Write<br/>commit, checkout, fetch, push..."]
    end

    D["Detached threads<br/>clone, create, add, environment detection"]
    Watcher["notify watcher thread"]
    Askpass["askpass server thread<br/>127.0.0.1:random port"]
    Git[["git child processes"]]

    Store -- "Job" --> R
    Store -- "Job" --> H
    Store -- "Job" --> W
    Store -- "Job" --> D
    R -- "Update" --> Chan(["updates channel"])
    H -- "Update" --> Chan
    W -- "Update" --> Chan
    D -- "Update" --> Chan
    Chan -- "process_updates()" --> Store

    R --> Git
    H --> Git
    W --> Git
    D --> Git
    Git -.->|GIT_ASKPASS| Askpass

    Watcher -- "dirty flag" --> Store
    R & H & W & D & Watcher -.->|"waker: request_repaint()"| App
```

The types that connect them are in `gd-core/src/worker.rs`:

```rust
pub type Job    = Box<dyn FnOnce() -> Update + Send>;   // runs on a worker thread
pub type Update = Box<dyn FnOnce(&mut AppStore) + Send>; // runs on the UI thread
pub type Waker  = Arc<dyn Fn() + Send + Sync>;           // wraps ctx.request_repaint()
```

- **Three serial queues per repository.** `Queue::Read` handles work that only reads, such as status and diffs. `Queue::History` also only reads: it loads the history list and the selected commit's files and diff, so they load beside a status refresh instead of after it. `Queue::Write` handles work that changes the repository. Each queue runs one job at a time, in order, so two writes to the same repository can never run at once, and a slow push does not hold up status refreshes.
- **Detached jobs** are for work that belongs to no repository yet, such as cloning, creating a repository, adding folders, or finding git, editors and shells. Each one gets its own short-lived thread.
- **Panics are contained.** `AppStore::run` wraps every job in `catch_unwind`. If a job panics, the update clears that repository's busy flags and shows an error. Without this, the UI would stay stuck "in progress" for the rest of the session.
- **Stale results are dropped.** Each repository has a generation number, which goes up when its record starts pointing at a different working directory (after a worktree switch or relocation). An `Update` from an older generation does nothing. Diffs carry their own key for the same reason, and the syntax-highlight cache uses that key.

## How a user action runs

Most actions follow the same path. Committing is an example:

1. The UI calls `store.commit(id)`.
2. The store reads the commit message and the selected files, sets `is_committing`, and queues a job on the repository's Write queue.
3. On the worker thread, the job calls `gd_git::stage::create_commit`, which runs `git`, and returns an `Update`.
4. The worker sends the `Update` over the channel and calls the waker.
5. On the next frame, `process_updates` runs the `Update`. It clears the message or shows the error, then calls `full_refresh` and `load_history`, which queue more Read jobs.

`full_refresh` collects status, branches, tip, remotes, tags, the stash entry, worktrees and LFS use in one job. Inside that job the git commands run on scoped threads side by side, because each one costs a process start (tens of milliseconds on Windows). The refresh therefore takes as long as its slowest command, not the sum of all of them. Status refreshes are merged: if one is already running, exactly one more runs after it.

## Frame loop

`main` builds the `AppStore` before eframe creates the window, so the last repository starts loading while the window and OpenGL context are being set up. Syntect's syntax sets load on a background thread.

`GitDesktopApp::ui` runs once per frame, in this order:

1. Apply queued updates (`process_updates`) and run timed work (`tick`): the watcher refresh and the background-fetch check.
2. Turn store `Notice`s into dialogs. The store does not know about dialogs. When it needs the user, for example after a failed login or a conflict, it pushes a `Notice`.
3. Draw the menu bar, toolbar, main content, foldouts, dialogs and toasts.
4. Run deferred actions. Rendering code often holds a borrow of the store, so actions that need `&mut AppStore` go through `UiState::defer` and run after drawing.
5. Schedule the next repaint: after 100 ms while an operation shows progress, otherwise at the next timed job (at most 15 s). Background results and file changes wake the UI sooner through the waker.

## Repositories and the file watcher

Selecting a repository opens it on the Read queue and opens a tab for it (`AppStore::open_tabs`). The open job also gathers the full refresh and the first history page, so at startup this git work overlaps window creation instead of waiting for the first frame. Detecting git's version, editors, shells and the global identity waits until that first load has finished. Other tabs keep their `RepositoryState` and worker queues, so their operations carry on while hidden. Switching back to a loaded tab only runs `full_refresh`. That refresh still notices a deleted repository or a moved HEAD. Closing an idle tab drops its loaded state. Its load state becomes `Ready`, `Missing`, `Unsafe` (owned by another user) or `Error`. Only the selected repository has a file watcher. The watcher ignores most of `.git` except `HEAD`, `index`, refs and the files that mark a merge, rebase, cherry-pick or revert in progress. Changes under a directory that git ignores and that holds no tracked files, such as `target/` or `node_modules/`, are skipped. Each directory is checked once with `git check-ignore`, and the cache is cleared when a `.gitignore` or `.git/info/exclude` changes. Any other change sets a dirty flag, and `tick` refreshes status at most once every 1.2 seconds.

## Credentials

The password is never put in git's environment or command line. The app sets `GIT_ASKPASS` to its own executable. Each git process gets only a loopback port and a one-time token. The helper process sends the token and git's prompt to the app's askpass server and prints the answer. The token is revoked when git exits.

Credentials are kept in memory only, keyed by origin (`scheme://host[:port]`). The server answers only prompts for that exact origin, so a second remote, a submodule or a redirect gets an empty answer. When git reports an authentication failure, the store shows the Auth dialog and then runs the fetch, pull, push or clone again.

On Windows, when `git` on PATH is Git for Windows' `cmd\git.exe` launcher, the app runs the real `mingw64\bin\git.exe` directly. It sets the environment the launcher would have set: `mingw64\bin` and `usr\bin` in front of PATH, plus `MSYSTEM`, `PLINK_PROTOCOL` and `HOME` when unset. This saves a second process start on every call. Set `GIT_DESKTOP_GIT` to choose the executable yourself.

On macOS, an app started from Finder gets only the system folders in `PATH`. `main` calls `integrations::use_terminal_path` before anything else, which puts the Homebrew and MacPorts folders and those listed in `/etc/paths` and `/etc/paths.d` in `PATH`. A `PATH` that came from a terminal is left alone.

Every git process also gets `GIT_TERMINAL_PROMPT=0`, so git never waits for a terminal, and `LANGUAGE=en_US:en`, so its error messages match the English patterns in `gd-git/src/error.rs`.

## Persistence

`gd-core/src/persist.rs` stores `repositories.json`, `preferences.json` and `session.json` in the platform config directory, for example `%APPDATA%\git-desktop-rs` on Windows. Set `GIT_DESKTOP_DATA_DIR` to use another directory. Each file is written to a temporary file, flushed, then renamed over the old one. If a file fails to parse, the app keeps a copy as `*.json.corrupt` and starts from defaults. eframe saves the window size and position itself.

## Where to add things

| To add... | Change |
|---|---|
| A new git operation | A function in the right `gd-git` module that calls `git_with` and parses the output, plus a test in `gd-git/tests/integration.rs`. |
| A user action that uses it | A method on `AppStore` that queues a `Job` with `self.run(id, Queue::Read or Queue::Write, ...)` and applies the result in the returned `Update`. |
| Something the store must ask the user | A `Notice` variant, a matching `Dialog` variant, and a case for it in `drain_notices` and `dialogs::show`. |
| UI | `gd-app`. Get colors from `theme::Palette::current(ctx)` and icons from `crate::icons`, and use `widgets::show_rows` for long lists. |
| A ported Desktop feature | Update [docs/PARITY.md](docs/PARITY.md). |
