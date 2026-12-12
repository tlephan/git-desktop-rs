# Parity with GitHub Desktop

This maps GitHub Desktop's source tree (`desktop/app/src`) to its counterpart in
git-desktop-rs, with a status for each module.

**Status legend**
- ✅ ported
- 🟡 partial (the differences are noted)
- ⬜ not ported yet
- 🚫 excluded by scope

**Out of scope:** GitHub.com / GitHub Enterprise integration (accounts, OAuth, the API,
pull requests, checks, forks, publishing, issue and user lookup, Copilot) and telemetry or
analytics. Everything else is in scope for parity.

## Process and architecture

| Desktop | git-desktop-rs | Status | Notes |
|---|---|---|---|
| `main-process/main.ts`, `app-window.ts` | `gd-app/src/main.rs` (eframe) | ✅ | Single native process; window size and position persisted by eframe |
| `main-process/menu/*` | `gd-app/src/app.rs` (`menu_bar`, `run_menu_action`, `handle_shortcuts`) | ✅ | Same menu structure and accelerators (Windows layout) |
| `main-process/squirrel-updater.ts`, `ui/lib/update-store.ts`, `ui/banners/update-available.tsx` | `gd-core/src/updater.rs`, `store.rs` (`check_for_updates`), `gd-app/src/app.rs` (`update_banner`) | 🟡 | Opt-in check (Options > Advanced, off by default) of the `latest.json` committed at the repository root (fetched raw from `main`); banner links to the release page. No download or install |
| `ui/installing-update`, `ui/release-notes` | `dialogs/misc.rs` (`about`) | 🟡 | About shows the update status and the manifest's release notes |
| `main-process/exception-reporting.ts`, `lib/stats/*`, `crash/*` | – | 🚫 | Telemetry. Worker panics are caught and shown as an error dialog (`gd-core/src/worker.rs`) |
| `ui/dispatcher/dispatcher.ts` | `gd-core/src/store.rs` (`AppStore` methods) | ✅ | Actions run on per-repo read/write worker threads |
| `lib/stores/app-store.ts`, `git-store.ts` | `gd-core/src/store.rs` | ✅ | |
| `lib/stores/repositories-store.ts`, `lib/databases/*` | `gd-core/src/persist.rs` | ✅ | JSON files instead of IndexedDB |
| `lib/stores/cloning-repositories-store.ts` | `AppStore::clone_repository`, `CloningRepository` | ✅ | |
| `lib/stores/helpers/background-fetcher.ts` | `AppStore::tick` | ✅ | Interval is configurable in Options › Advanced |
| `lib/stores/helpers/repository-indicator-updater.ts` | `toolbar.rs` repository list | 🟡 | Indicators shown only for repositories loaded this session |
| Focus-based status refresh | `gd-core/src/watcher.rs` | ✅ | File-system watcher plus throttled `git status` |
| `lib/app-state.ts` | `gd-core/src/repo_state.rs` | ✅ | |
| `lib/local-storage.ts`, preferences | `persist.rs`, `gd-models/src/preferences.rs` | ✅ | |
| `lib/trampoline/*`, `ask-pass/*` | `main.rs --askpass`, `gd-git/src/core.rs` | 🟡 | Username/password prompt; SSH host-key prompts are declined (uses `known_hosts`) |
| `cli/*` (`github` CLI) | `git-desktop-rs <path>` | 🟡 | Opens or adds a repository; no shell CLI installer |
| `lib/stores/{accounts,sign-in,api-repositories,pull-request,commit-status,issues,alive,notifications}-store.ts`, `lib/api.ts`, `lib/http.ts` | – | 🚫 | GitHub integration |

## Git layer (`lib/git` → `gd-git`)

All operations shell out to `git`, as Desktop does through `dugite`.

| Desktop | gd-git | Status |
|---|---|---|
| `core.ts`, `spawn.ts`, `environment.ts`, `execution-environment.ts` | `core.rs` | ✅ |
| `dugite` `GitError` and `description.ts` error mapping | `error.rs` | ✅ |
| `status.ts`, `lib/status-parser.ts` | `status.rs` | ✅ |
| `diff.ts`, `diff-index.ts`, `diff-check.ts`, `lib/diff-parser.ts` | `diff.rs` | ✅ |
| `apply.ts`, `lib/patch-formatter.ts` | `patch.rs`, `stage.rs` | ✅ |
| `add.ts`, `stage.ts`, `update-index.ts`, `reset.ts`, `rm.ts`, `checkout-index.ts` | `stage.rs` | ✅ |
| `commit.ts` | `stage.rs::create_commit`, `create_merge_commit` | ✅ |
| `log.ts`, `rev-list.ts`, `show.ts`, `git-delimiter-parser.ts` | `log.rs` | ✅ |
| `for-each-ref.ts`, `branch.ts`, `checkout.ts`, `refs.ts`, `remote.ts`, `tag.ts`, `reflog.ts`, `update-ref.ts`, `rev-parse.ts` | `refs.rs`, `repo.rs` | ✅ |
| `fetch.ts`, `pull.ts`, `push.ts`, `clone.ts`, `authentication.ts`, `credential.ts` | `network.rs` | ✅ |
| `lib/progress/*` | `progress.rs` | ✅ |
| `merge.ts`, `merge-tree.ts`, `rebase.ts`, `cherry-pick.ts`, `revert.ts`, `squash.ts`, `reorder.ts` | `multi.rs` | ✅ |
| `stash.ts` | `stash.rs` | ✅ |
| `config.ts`, `var.ts` | `config.rs` | ✅ |
| `submodule.ts` | `submodule.rs` | ✅ |
| `init.ts`, `gitignore.ts`, `lfs.ts`, `worktree.ts`, `format-patch.ts` | `misc.rs` | ✅ |
| `interpret-trailers.ts` | `gd-models/src/commit.rs` | ✅ (trailers parsed and formatted in-process) |
| `assisted-commit/*` | – | 🚫 Copilot |
| `coerce-to-*.ts`, `create-tail-stream.ts`, `owned-file-lock.ts`, `repository-operation*.ts` | – | n/a (Node-specific plumbing) |

Tests: `gd-git` has 14 unit tests and 51 integration tests against a real `git` covering
status, diffs, partial commits, discard, reset, branches, remotes, clone/fetch/pull/push, merge,
rebase, cherry-pick, revert, squash, reorder, undo, stash, worktrees, ignore and config.
`gd-models` has 12 unit tests.

## Models (`models` → `gd-models`)

| Desktop | gd-models | Status |
|---|---|---|
| `status.ts`, `diff/*` (diff data, selection, image, raw) | `status.rs`, `diff.rs` | ✅ |
| `branch.ts`, `commit.ts`, `commit-identity.ts`, `git-author.ts`, `tip.ts` | `branch.rs`, `commit.rs`, `tip.rs` | ✅ |
| `repository.ts`, `remote.ts`, `stash-entry.ts`, `progress.ts` | `repository.rs`, `remote.rs`, `stash.rs`, `progress.rs` | ✅ |
| `multi-commit-operation.ts`, `conflicts.ts`, `merge.ts`, `rebase.ts`, `manual-conflict-resolution.ts` | `multi_commit.rs` | ✅ |
| `lib/remote-parsing.ts` | `repository.rs::parse_remote` | ✅ |
| `account.ts`, `github-repository.ts`, `pull-request.ts`, `owner.ts`, … | – | 🚫 |

## UI (`ui` → `gd-app`)

| Desktop | gd-app | Status | Notes |
|---|---|---|---|
| `app.tsx`, `repository.tsx`, `tab-bar.tsx` | `app.rs` | ✅ | |
| `toolbar/*` (repository, branch, push/pull buttons) | `toolbar.rs` | ✅ | Push/pull dropdown includes force push and push tags |
| `repositories-list/*`, `change-repository-alias` | `toolbar.rs::repository_list`, `dialogs/repo.rs` | ✅ | Grouping by remote host and first owner path element, or a custom group |
| `branches/*` | `toolbar.rs::branch_list` | ✅ | Pull Requests tab excluded |
| `changes/*`, `commit-message/*` | `changes.rs` | ✅ | Co-authors take free-form `Name <email>`, with no GitHub user lookup |
| `diff/*` (text, side-by-side, image, binary, submodule, selection) | `diff_view.rs` | 🟡 | Hunk context expansion (expand up/down) isn't ported yet |
| `lib/highlighter`, syntax worker | `highlight.rs` (syntect) | ✅ | |
| `history/*` (commit list, summary, file list, compare) | `history.rs` | 🟡 | Drag & drop reorder/cherry-pick/squash replaced by context menus |
| `drag-elements/*` | – | ⬜ | See above |
| `no-repositories/*`, `missing-repository.tsx` | `app.rs` | ✅ | |
| `suggested-actions/*`, `changes/no-changes.tsx` | `changes.rs::no_changes` | ✅ | |
| `stashing/*`, `stash-changes/*` | `changes.rs::stash_view`, `dialogs/branch.rs::switch_branch` | ✅ | |
| `merge-conflicts/*`, `multi-commit-operation/*` | `dialogs/misc.rs::conflicts`, `dialogs/branch.rs::choose` | ✅ | |
| `rebase/*`, `reset/*`, `undo/*` | `dialogs/branch.rs`, `dialogs/misc.rs::confirm` | ✅ | |
| `create-branch`, `rename-branch`, `delete-branch`, `create-tag`, `delete-tag` | `dialogs/branch.rs` | ✅ | |
| `local-changes-overwritten`, `push-needs-pull`, `discard-changes` | `dialogs/*` | ✅ | |
| `clone-repository/*`, `add-repository/*`, `remove-repository/*` | `dialogs/repo.rs` | ✅ | Clone by URL/path only (GitHub.com/Enterprise tabs excluded) |
| `repository-settings/*` | `dialogs/repo.rs::settings` | ✅ | Remote, ignored files, git config. Fork behavior excluded |
| `preferences/*` | `dialogs/misc.rs::preferences` | ✅ | Accounts and Notifications tabs excluded |
| `welcome/*` | `dialogs/misc.rs::welcome` | 🟡 | Only the "Configure Git" step; sign-in excluded |
| `generic-git-auth/*` | `dialogs/misc.rs::auth` | ✅ | |
| `about/*`, `app-error.tsx` | `dialogs/misc.rs` | ✅ | |
| `editor`, `open-with-external-editor`, `shell`, `lib/editors`, `lib/shells` | `gd-core/src/integrations.rs` | ✅ | Plus custom editor and shell commands |
| `app-theme.tsx`, `styles/*` | `theme.rs` | ✅ | Light, dark, system; Primer palette; system fonts; light toolbar in light theme (deliberate difference) |
| `relative-time.tsx`, `lib/*` widgets | `widgets.rs` | ✅ | |
| `octicons` | `icons.rs` + `assets/icons/*.svg` | ✅ | Own 16x16 SVG line icon set, tinted per theme |
| `keyboard-shortcut/*` | `app.rs::handle_shortcuts` | ✅ | |
| `lfs/*` (initialize LFS prompt) | – | 🟡 | LFS is detected (`uses_lfs`) but no install-hooks prompt yet |
| `hook-failed/*`, `commit-progress` | error dialog | 🟡 | Hook output appears in the generic error dialog |
| `worktrees/*` | `toolbar.rs` (`worktree_list`), `dialogs/worktree.rs` | ✅ | Current-worktree toolbar dropdown (shown when linked worktrees exist, or always via Preferences › Appearance), main/linked sections with branch, path, missing/locked state; add, rename, delete (with force retry) and remove-missing dialogs; checking out a branch held by another worktree switches to it; Ctrl+Shift+W / Ctrl+Alt+W |
| `ssh/*`, `untrusted-certificate/*` | – | ⬜ | Relies on system SSH and git configuration |
| `autocompletion/*` | – | ⬜ | Emoji autocompletion not ported (issue/user lookup is GitHub-only) |
| `tutorial/*`, `thank-you`, `terms-and-conditions`, `acknowledgements`, `move-to-applications-folder.tsx`, `cli-installed` | – | ⬜ / n/a | |
| `sign-in`, `account-picker`, `publish-repository`, `open-pull-request`, `pull-request-quick-view.tsx`, `check-runs`, `forks`, `choose-fork-settings`, `repository-rules`, `secret-scanning`, `workflow-push-rejected`, `saml-reauth-required`, `invalidated-token`, `upstream-already-exists`, `unknown-authors`, `copilot*`, `generate-commit-message`, `notifications`, `test-notifications`, `repository-account` | – | 🚫 | GitHub integration |

## Behavior differences worth knowing

- **Credentials:** the system credential helper is used first. If HTTPS authentication still
  fails, credentials typed into the auth dialog are passed to git through `GIT_ASKPASS` and are
  never written to disk.
- **Repository tabs (addition):** several repositories can be open at once as tabs under the
  toolbar (`gd-app/src/tabs.rs`, `AppStore::open_tabs`). Each keeps its state and worker
  queues, so an operation keeps running in a tab that isn't shown, and background fetch runs
  for every loaded tab. Ctrl+Tab / Ctrl+Shift+Tab (or Ctrl+PageDown / PageUp) cycle, Ctrl+W
  closes, middle-click or the close button closes, and dragging reorders. A tab can be pinned
  (tab context menu or View > Pin tab, `AppStore::pin_tab`): pinned tabs stay at the left,
  show a pin in place of the close button (click it to unpin), and are skipped by Ctrl+W,
  middle-click and "Close other tabs". Open and pinned tabs are saved in `repositories.json`.
- **Persistence:** repositories, preferences and session state are JSON files in the data
  directory. Nothing is migrated from an existing GitHub Desktop install.
- **Conflict continuation for merges:** "Continue merge" creates the merge commit with git's
  default message. You can also commit from the Changes form, as in Desktop.
