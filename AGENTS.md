# AGENTS.md

Git Desktop RS is a native Rust rewrite of GitHub Desktop as a local git client: egui/eframe 0.38, Rust 1.95+, MIT. It has no GitHub.com integration and no telemetry. Keep it that way.

## Layout

| Crate | Role |
|---|---|
| `crates/gd-models` | Plain data types. No I/O. |
| `crates/gd-git` | Git operations. Each one spawns the `git` CLI (`gd_git::git` / `git_with`) and parses the output. |
| `crates/gd-core` | `AppStore` state, per-repo worker queues (`worker.rs`), persistence, watcher, integrations. |
| `crates/gd-app` | egui UI and the `git-desktop-rs` binary (`src/main.rs`). |

Dependencies point one way only: models → git → core → app. Module doc comments name the GitHub Desktop source they port. `docs/PARITY.md` maps Desktop modules to this code; update it when you port or change a feature.

## Commands

```sh
cargo build                                   # debug: target/debug/git-desktop-rs(.exe)
cargo build -p gd-app --release               # release binary
cargo test --workspace                        # needs git >= 2.38 on PATH
cargo clippy --workspace --all-targets        # don't add new warnings
```

- **Windows:** build from a VS Developer prompt, or after running `vcvars64.bat` (Build Tools 2022). The CRT is linked statically (`.cargo/config.toml`).
- **Windows:** a running `git-desktop-rs.exe` locks the file and the build fails with "Access is denied". Ask the user to close the app; don't kill it.
- **macOS:** needs the Xcode Command Line Tools. `packaging/macos/build-dmg.sh` builds the universal app and its `.dmg` into `dist/`.
- **Linux:** needs the X11/Wayland dev packages (`libxkbcommon-dev`, `libwayland-dev`, xcb).

## Conventions

- **Formatting:** the code is not `rustfmt`-formatted and uses long lines. Don't run `cargo fmt` on the tree. Match the style of the surrounding code.
- **Threading:** never run git on the UI thread. Queue a `Job` on the repo's `Queue::Read` or `Queue::Write` worker. It returns an `Update` closure, which is applied to `AppStore` on the UI thread.
- **Icons:** SVGs in `crates/gd-app/assets/icons`, used through `crate::icons`. Never use emoji or symbol characters. `tests/glyphs.rs` fails on any non-ASCII character outside a short punctuation allow-list.
- **Colors:** take them from `theme::Palette::current(ctx)`. Global spacing is set in `theme::apply`.
- **Shortcuts:** write labels with the Windows names (`Ctrl+Shift+N`) and show them through `widgets::shortcut_label`, which renames the keys on macOS.
- **Trash:** use `gd_git::misc::move_to_trash`, not the `trash` crate directly. Its default on macOS needs permission to automate Finder.
- **Virtualised lists:** use `crate::widgets::show_rows`, not `ScrollArea::show_rows` directly. The theme's vertical item spacing would leave an empty band at the bottom of the list.
- **Accessibility:** custom widgets expose AccessKit labels. Keep them on new widgets.
- **Security:** credentials stay in memory only. The askpass helper answers prompts only for the origin the credentials were entered for (`gd-git/src/askpass.rs`). Don't weaken this.
- **Tests:** tests that touch git go in `crates/gd-git/tests/integration.rs`. They build temp repos with a local `user.name` and `user.email`.

## CI

- `.github/workflows/ci.yml`: build and test on Linux, plus clippy and an MSRV check. The macOS test job is turned off to save runner minutes, so run the tests on a Mac by hand. Runs on pushes to `main` and on pull requests.
- `.github/workflows/build.yml`: Windows installer and Linux release binary. The macOS disk image is turned off there; build it with `packaging/macos/build-dmg.sh` and attach it to the release by hand. A `v*` tag also publishes a GitHub Release.

See [ARCHITECTURE.md](ARCHITECTURE.md) for how the crates, threads and data flow fit together.

## Git

Commit messages follow `type: summary` (`feat:`, `fix:`, `docs:`, `opt:`). Commit only when asked.
