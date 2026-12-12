# Git Desktop RS: User Guide

Git Desktop RS is a desktop app for working with local git repositories. It follows the same
layout and workflows as GitHub Desktop: see your changes, commit them, browse history, and
work with branches. You don't need a GitHub account.

![Git Desktop RS](../git-desktop-rs.png)

## Contents

1. [Before you start](#1-before-you-start)
2. [The main window](#2-the-main-window)
3. [Adding repositories](#3-adding-repositories)
4. [Making a commit](#4-making-a-commit)
5. [Syncing with a remote](#5-syncing-with-a-remote)
6. [Branches](#6-branches)
7. [Stashing changes](#7-stashing-changes)
8. [History](#8-history)
9. [Resolving conflicts](#9-resolving-conflicts)
10. [Worktrees](#10-worktrees)
11. [Options](#11-options)
12. [Keyboard shortcuts](#12-keyboard-shortcuts)
13. [Troubleshooting](#13-troubleshooting)

---

## 1. Before you start

- **Install Git 2.38 or newer** and make sure `git` is on your `PATH`. Run `git --version` in a
  terminal to check.
- **Set your name and email.** The first time you open **File > Options > Git**, enter the
  name and email your commits will carry. They are saved to your global git config.
- **Start the app** by running `git-desktop-rs.exe` on Windows or `git-desktop-rs` on macOS and
  Linux. To open a folder straight away, pass its path: `git-desktop-rs C:\code\my-project`.

Signing in to remotes uses the credential helpers you already have, such as Git Credential
Manager or an SSH agent. If an HTTPS remote still needs a password, the app asks for one. It
keeps the password in memory only, until you close the app.

## 2. The main window

```
+--------------------------------------------------------------------------+
| File  View  Repository  Branch  Help                                     |
+--------------------------------------------------------------------------+
| Current repository v | Current branch v | Fetch / Push / Pull            |  <- toolbar
+-----------------------+--------------------------------------------------+
| [Changes] [History]   |                                                  |
|                       |                                                  |
|  file list            |              diff of the selected file           |
|  or commit list       |                                                  |
|                       |                                                  |
|  commit form          |                                                  |
+-----------------------+--------------------------------------------------+
```

- **Toolbar**
  - **Current repository**: switch between repositories, or add new ones.
  - **Current worktree**: appears when the repository has linked worktrees (see
    [Worktrees](#10-worktrees)).
  - **Current branch**: switch, create or manage branches.
  - **Sync button**: changes between Publish, Fetch, Pull and Push depending on the state of
    your branch. The arrow next to it has more options, such as force push and push tags.
- **Left panel**
  - **Changes tab** (Ctrl+1): the files you have modified, and the commit form.
  - **History tab** (Ctrl+2): the commits on the current branch.
- **Right panel**: the diff for the selected file or commit.

Right-click almost anything (files, commits, branches, repositories, diff lines) to see what you
can do with it.

## 3. Adding repositories

All three options are in the **File** menu and in the **Current repository** dropdown.

| To... | Use | Shortcut |
|---|---|---|
| Add a folder that is already a git repository | **Add local repository…** | Ctrl+O |
| Start a new repository (optionally with a README, `.gitignore` and license) | **New repository…** | Ctrl+N |
| Copy a repository from a URL | **Clone repository…** | Ctrl+Shift+O |

You can also drag a folder from Explorer, Finder or your file manager onto the window.

The **Current repository** list (Ctrl+T) lets you:

- Type to filter repositories.
- Right-click a repository to **Create alias…** (a display name), change its group name, copy
  its path, open it in a terminal, or **Remove…** it.

Removing a repository only takes it off the list. Its files on disk are not touched.

## 4. Making a commit

1. Open the **Changes** tab. Every modified, added, deleted or renamed file is listed, with a
   checkbox next to it.
2. Click a file to see its diff on the right.
3. Choose what to commit:
   - **Whole files**: tick or untick the file's checkbox.
   - **Individual lines**: click a line's gutter (the line-number area) in the diff to include
     or exclude it. Drag across the gutter to toggle a range.
   - **A whole hunk**: click the hunk handle (the strip at the far left of the diff) or the
     hunk header line (`@@ ... @@`).
4. Type a **summary** (required) and, optionally, a **description**.
5. Click **Commit to *branch*** or press **Ctrl+Enter**.

Other options in the commit form:

- **Add co-authors**: credit other people with `Co-authored-by` trailers.
- **Amend last commit**: fold your changes into the previous commit instead of creating a new
  one.
- **Undo**: right after committing, a banner lets you undo the last commit. This only works for
  commits you haven't pushed yet. The changes come back as uncommitted files.

### Discarding and ignoring

- Right-click a file and choose **Discard changes…** to throw its changes away. Discarded
  changes go to the Recycle Bin or Trash, so you can still get them back.
- In the diff, right-click a line to **Discard added line**, **Discard removed line** or
  **Discard hunk**.
- **Branch > Discard all changes…** (Ctrl+Shift+Backspace) discards everything.
- To stop git tracking a file, right-click it and choose **Ignore file**, **Ignore folder** or
  **Ignore all .*ext* files**. This adds an entry to `.gitignore`.

### Diff view

The gear icon above the diff lets you:

- Switch between **Unified** and **Split** (side-by-side) views.
- Hide whitespace changes.
- Show check marks next to selected lines.

Images are shown side by side, with **Swipe** and **Onion skin** modes for comparing the old and
new versions.

## 5. Syncing with a remote

| Action | What it does | Shortcut |
|---|---|---|
| **Fetch** | Downloads new commits from the remote without changing your files | Ctrl+Shift+T |
| **Pull** | Fetches and brings remote commits into your branch | Ctrl+Shift+P |
| **Push** | Uploads your commits to the remote | Ctrl+P |
| **Publish branch** | Pushes a new local branch to the remote for the first time | Ctrl+P |

- The toolbar shows how many commits you are **ahead** (to push) and **behind** (to pull).
- **Force push…** is in the **Repository** menu and the sync button's dropdown. It uses
  `--force-with-lease`, so it refuses to overwrite commits on the remote that you haven't
  seen yet. Only use it when you have rewritten history, for example after an amend or a
  rebase.
- The app fetches in the background every few minutes. Change the interval in
  **Options > Advanced**.
- If the repository has no remote yet, add one in **Repository > Repository settings…**.

## 6. Branches

Open the branch list with the **Current branch** dropdown or **Ctrl+B**.

- **Switch**: click a branch. If you have uncommitted changes, the app asks whether to
  **leave them on the current branch** (they are stashed) or **bring them to the new
  branch**. You can set a default answer in **Options > Prompts**.
- **Create**: **Branch > New branch…** (Ctrl+Shift+N). You choose which branch the new one
  starts from.
- **Rename**: **Branch > Rename…** (Ctrl+Shift+R).
- **Delete**: **Branch > Delete…** (Ctrl+Shift+D). You can choose to delete the branch on the
  remote as well.

### Bringing in work from another branch

These actions are in the **Branch** menu.

| Action | Result | Shortcut |
|---|---|---|
| **Merge into current branch…** | Adds the other branch's commits to yours, with a merge commit if needed | Ctrl+Shift+M |
| **Squash and merge into current branch…** | Combines the other branch's changes into a single new commit | Ctrl+Shift+H |
| **Rebase current branch…** | Replays your commits on top of another branch | Ctrl+Shift+E |
| **Update from default branch** | Merges the default branch (for example `main`) into yours | Ctrl+Shift+U |

Before you merge, the dialog checks for conflicts and tells you whether the merge will be
clean.

**Compare to branch** (Ctrl+Shift+B) shows the commits that differ between your branch and
another one, without changing anything.

## 7. Stashing changes

A stash puts your uncommitted changes aside so you can come back to them later.

- **Branch > Stash all changes** (Ctrl+Shift+S) stashes everything.
- When a branch has a stash, a **Stashed changes** entry appears at the bottom of the Changes
  tab. You can also open it from **View > Show stashed changes**.
- From there, choose **Restore** to bring the changes back or **Discard** to delete them.
  You can only restore when there are no other uncommitted changes.

## 8. History

The **History** tab (Ctrl+2) lists the commits on the current branch.

- Click a commit to see its changed files and their diffs.
- Type in the filter box to search by message, author or SHA.
- Ctrl+click or Shift+click to select several commits.

Right-click a commit for these actions:

| Action | Use it to |
|---|---|
| **Revert changes in commit** | Create a new commit that undoes this one |
| **Reset to commit…** | Move your branch back to this commit |
| **Check out commit** | Look at the project as it was at this commit (detached HEAD) |
| **Create branch from commit** / **Create tag…** | Start a branch or tag at this commit |
| **Cherry-pick commit…** | Copy this commit onto another branch |
| **Squash *n* commits…** | Combine the selected commits into one |
| **Reorder > Move up / Move down** | Change the order of unpushed commits |
| **Amend commit…** | Edit the message of the latest commit |
| **Copy SHA** / **Copy tag** | Copy identifiers to the clipboard |

Squash, reorder and amend rewrite history. Use them only on commits you haven't pushed, or be
ready to force push.

## 9. Resolving conflicts

A merge, rebase, cherry-pick or revert can stop because the same lines changed on both sides.
When that happens:

1. A banner appears in the Changes tab and the **Resolve conflicts** dialog opens.
2. For each conflicted file, do one of the following:
   - Choose **Use the modified file from *branch*** to keep one side's version as it is.
   - Open the file in your editor and fix the conflict markers (`<<<<<<<`, `=======`,
     `>>>>>>>`) by hand. The dialog shows how many markers are left.
3. When every file is resolved, click **Continue *merge*** (or rebase, cherry-pick, revert) to
   finish, or click **Abort** to go back to how things were before you started.

You can close the dialog and come back to it later from the banner.

## 10. Worktrees

A worktree is a second working folder that shares the same repository. It lets you have two
branches checked out at once.

- **Repository > New worktree…** (Ctrl+Shift+W) creates one.
- The **Current worktree** dropdown in the toolbar (Ctrl+Alt+W) lists the main and linked
  worktrees, and lets you switch between them.
- Right-click a worktree to rename it, delete it, or copy its name or path. Worktrees whose
  folder no longer exists can be removed from the list.
- If you switch to a branch that another worktree already has checked out, the app switches
  to that worktree instead.

## 11. Options

Open **File > Options…** (Ctrl+,). Click **Save** to apply your changes.

| Tab | Settings |
|---|---|
| **Integrations** | External editor and shell. If yours isn't detected, choose **Custom…** and enter a command; `%TARGET_PATH%` is replaced with the path to open. |
| **Git** | Your name, email and the default branch name for new repositories (all stored in `~/.gitconfig`). Whether to add a `Signed-off-by` trailer to commits. |
| **Appearance** | Light, Dark or System theme; unified or split diff; diff font size and tab size; syntax highlighting; zoom; always show the worktree dropdown. |
| **Prompts** | Which actions ask for confirmation first (removing repositories, discarding, force pushing and more). What to do with changes when you switch branches. |
| **Advanced** | Background fetch interval (0 turns it off); the commit summary length warning; hiding whitespace in diffs; grouping repositories by remote; checking for updates. |

**Updates.** Automatic update checks are off until you tick **Check for updates automatically**.
When on, the app checks at launch and once a day by downloading a small file that describes the
latest release from the project's GitHub repository (raw.githubusercontent.com); nothing about you or your repositories is sent. When a newer
version exists, a bar under the tabs links to its release page, where you download the installer.
**Skip this version** hides the bar until the next release. You can also check by hand with
**Help > Check for updates** or from **About**. The check uses the system `curl`, so it follows
your proxy settings (`HTTPS_PROXY`).

Settings that belong to one repository, such as its remote URL, `.gitignore` and a local
name and email, are in **Repository > Repository settings…**.

## 12. Keyboard shortcuts

On macOS, use Cmd where this table says Ctrl.

| Action | Shortcut |
|---|---|
| New / add / clone repository | Ctrl+N / Ctrl+O / Ctrl+Shift+O |
| Changes / History tab | Ctrl+1 / Ctrl+2 |
| Repository list / Branch list / Worktree list | Ctrl+T / Ctrl+B / Ctrl+Alt+W |
| New / rename / delete branch | Ctrl+Shift+N / Ctrl+Shift+R / Ctrl+Shift+D |
| New worktree | Ctrl+Shift+W |
| Push / Pull / Fetch | Ctrl+P / Ctrl+Shift+P / Ctrl+Shift+T |
| Merge / Squash and merge / Rebase | Ctrl+Shift+M / Ctrl+Shift+H / Ctrl+Shift+E |
| Compare to branch / Update from default branch | Ctrl+Shift+B / Ctrl+Shift+U |
| Stash all / Discard all | Ctrl+Shift+S / Ctrl+Shift+Backspace |
| Open in editor / terminal / file manager | Ctrl+Shift+A / Ctrl+` / Ctrl+Shift+F |
| Commit (in the commit form) | Ctrl+Enter |
| Options | Ctrl+, |
| Zoom in / out / reset | Ctrl+= / Ctrl+- / Ctrl+0 |
| Full screen | F11 |

## 13. Troubleshooting

| Problem | What to try |
|---|---|
| "git not found", or the app can't open repositories | Install Git 2.38 or newer and make sure it is on `PATH`. To use a specific git executable, set the `GIT_DESKTOP_GIT` environment variable to its path. |
| Merge previews don't appear | Your git is older than 2.38. Update it. |
| Push or pull asks for a password every time | Set up a credential helper (for example Git Credential Manager) or use SSH keys. The app only remembers passwords until it closes. |
| Your editor or terminal isn't listed | In **Options > Integrations**, choose **Custom…** and enter its command. |
| The file list doesn't update | The app watches the folder for changes. Switching tabs or pressing Fetch also refreshes it. |
| You want to reset the app or back up its settings | **Help > Show app data folder** opens the folder where repositories and preferences are stored: `%APPDATA%\git-desktop-rs` on Windows, `~/.config/git-desktop-rs` on Linux, `~/Library/Application Support/git-desktop-rs` on macOS. Close the app before you edit or delete files there. |

To check your version, see the window title (for example "Git Desktop RS v0.1.0") or open
**Help > About**.
