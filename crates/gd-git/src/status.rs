//! Port of `lib/status-parser.ts`, `lib/git/status.ts` and
//! `lib/git/diff-check.ts`.

use crate::core::{git_with, split_nul, GitOptions, Result};
use crate::multi::{get_rebase_internal_state, is_cherry_pick_head_found, is_merge_head_set, is_revert_head_found, is_squash_msg_set};
use crate::repo::Repo;
use gd_models::*;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Porcelain v2 parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusItem {
    Header(String),
    Entry(StatusEntry),
}

/// A parsed status entry from `git status --porcelain=2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: String,
    /// The two character status code, e.g. `.M`.
    pub status_code: String,
    /// The four character submodule status code, e.g. `N...` or `SC..`.
    pub submodule_status_code: String,
    pub old_path: Option<String>,
    pub rename_or_copy_score: Option<u32>,
}

static CHANGED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^1 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) (\d+) (\d+) (\d+) ([a-f0-9]+) ([a-f0-9]+) ([\s\S]*?)$").unwrap()
});
static RENAMED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^2 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) (\d+) (\d+) (\d+) ([a-f0-9]+) ([a-f0-9]+) ([RC]\d+) ([\s\S]*?)$").unwrap()
});
static UNMERGED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^u ([DAU]{2}) (N\.\.\.|S[C.][M.][U.]) (\d+) (\d+) (\d+) (\d+) ([a-f0-9]+) ([a-f0-9]+) ([a-f0-9]+) ([\s\S]*?)$").unwrap()
});

/// Parse output from `git status --porcelain=2 -z`.
pub fn parse_porcelain_status(output: &[u8]) -> Vec<StatusItem> {
    let tokens: Vec<String> = split_nul(output)
        .map(|t| String::from_utf8_lossy(t).into_owned())
        .collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let field = &tokens[i];
        if field.starts_with("# ") && field.len() > 2 {
            entries.push(StatusItem::Header(field[2..].to_string()));
            i += 1;
            continue;
        }
        match field.chars().next() {
            Some('1') => {
                if let Some(m) = CHANGED_RE.captures(field) {
                    entries.push(StatusItem::Entry(StatusEntry {
                        status_code: m[1].to_string(),
                        submodule_status_code: m[2].to_string(),
                        path: m[8].to_string(),
                        old_path: None,
                        rename_or_copy_score: None,
                    }));
                } else {
                    log::warn!("parseChangedEntry parse error: {field}");
                }
            }
            Some('2') => {
                i += 1;
                let old_path = tokens.get(i).cloned();
                if let (Some(m), Some(old)) = (RENAMED_RE.captures(field), old_path) {
                    entries.push(StatusItem::Entry(StatusEntry {
                        status_code: m[1].to_string(),
                        submodule_status_code: m[2].to_string(),
                        old_path: Some(old),
                        rename_or_copy_score: m[8][1..].parse().ok(),
                        path: m[9].to_string(),
                    }));
                } else {
                    log::warn!("parsedRenamedOrCopiedEntry parse error: {field}");
                }
            }
            Some('u') => {
                if let Some(m) = UNMERGED_RE.captures(field) {
                    entries.push(StatusItem::Entry(StatusEntry {
                        status_code: m[1].to_string(),
                        submodule_status_code: m[2].to_string(),
                        path: m[10].to_string(),
                        old_path: None,
                        rename_or_copy_score: None,
                    }));
                } else {
                    log::warn!("parseUnmergedEntry parse error: {field}");
                }
            }
            Some('?') => {
                entries.push(StatusItem::Entry(StatusEntry {
                    status_code: "??".into(),
                    submodule_status_code: "????".into(),
                    path: field.get(2..).unwrap_or("").to_string(),
                    old_path: None,
                    rename_or_copy_score: None,
                }));
            }
            _ => {} // ignored ('!') entries and the trailing empty token
        }
        i += 1;
    }
    entries
}

fn map_submodule_status(code: &str) -> Option<SubmoduleStatus> {
    let b = code.as_bytes();
    if b.first() != Some(&b'S') || b.len() < 4 {
        return None;
    }
    Some(SubmoduleStatus {
        commit_changed: b[1] == b'C',
        modified_changes: b[2] == b'M',
        untracked_changes: b[3] == b'U',
    })
}

/// Map the raw status text from git to a [`FileEntry`]. Port of `mapStatus`.
pub fn map_status(status_code: &str, submodule_status_code: &str, score: Option<u32>) -> FileEntry {
    use GitStatusEntry as G;
    let sm = map_submodule_status(submodule_status_code);
    let ordinary = |kind, index, wt| FileEntry::Ordinary {
        kind,
        index: Some(index),
        working_tree: Some(wt),
        submodule_status: sm,
    };
    let conflicted = |action, us, them| {
        FileEntry::Conflicted(UnmergedEntry {
            action,
            us,
            them,
            submodule_status: sm,
        })
    };
    let renamed = |index, wt| FileEntry::Renamed {
        index: Some(index),
        working_tree: Some(wt),
        submodule_status: sm,
        rename_or_copy_score: score,
    };
    let copied = |index, wt| FileEntry::Copied {
        index: Some(index),
        working_tree: Some(wt),
        submodule_status: sm,
    };
    match status_code {
        "??" => FileEntry::Untracked { submodule_status: sm },
        ".M" => ordinary(OrdinaryType::Modified, G::Unchanged, G::Modified),
        "M." => ordinary(OrdinaryType::Modified, G::Modified, G::Unchanged),
        ".A" => ordinary(OrdinaryType::Added, G::Unchanged, G::Added),
        "A." => ordinary(OrdinaryType::Added, G::Added, G::Unchanged),
        ".D" => ordinary(OrdinaryType::Deleted, G::Unchanged, G::Deleted),
        "D." => ordinary(OrdinaryType::Deleted, G::Deleted, G::Unchanged),
        "R." => renamed(G::Renamed, G::Unchanged),
        ".R" => renamed(G::Unchanged, G::Renamed),
        "C." => copied(G::Copied, G::Unchanged),
        ".C" => copied(G::Unchanged, G::Copied),
        "AD" => ordinary(OrdinaryType::Added, G::Added, G::Deleted),
        "AM" => ordinary(OrdinaryType::Added, G::Added, G::Modified),
        "RM" => renamed(G::Renamed, G::Modified),
        "RD" => renamed(G::Renamed, G::Deleted),
        "DD" => conflicted(UnmergedEntrySummary::BothDeleted, G::Deleted, G::Deleted),
        "AU" => conflicted(UnmergedEntrySummary::AddedByUs, G::Added, G::UpdatedButUnmerged),
        "UD" => conflicted(UnmergedEntrySummary::DeletedByThem, G::UpdatedButUnmerged, G::Deleted),
        "UA" => conflicted(UnmergedEntrySummary::AddedByThem, G::UpdatedButUnmerged, G::Added),
        "DU" => conflicted(UnmergedEntrySummary::DeletedByUs, G::Deleted, G::UpdatedButUnmerged),
        "AA" => conflicted(UnmergedEntrySummary::BothAdded, G::Added, G::Added),
        "UU" => conflicted(UnmergedEntrySummary::BothModified, G::UpdatedButUnmerged, G::UpdatedButUnmerged),
        _ => FileEntry::Ordinary {
            kind: OrdinaryType::Modified,
            index: None,
            working_tree: None,
            submodule_status: sm,
        },
    }
}

const CONFLICT_STATUS_CODES: [&str; 7] = ["DD", "AU", "UD", "UA", "DU", "AA", "UU"];

// ---------------------------------------------------------------------------
// git status
// ---------------------------------------------------------------------------

/// The result of `git status`. Port of `IStatusResult`.
#[derive(Debug, Clone, Default)]
pub struct StatusResult {
    pub current_branch: Option<String>,
    pub current_upstream_branch: Option<String>,
    pub current_tip: Option<String>,
    pub branch_ahead_behind: Option<AheadBehind>,
    pub exists: bool,
    pub merge_head_found: bool,
    pub squash_msg_found: bool,
    pub rebase_internal_state: Option<RebaseInternalState>,
    pub is_cherry_picking_head_found: bool,
    pub is_reverting_head_found: bool,
    pub working_directory: WorkingDirectoryStatus,
    pub do_conflicted_files_exist: bool,
}

#[derive(Default)]
struct ConflictFilesDetails {
    conflict_counts_by_path: HashMap<String, usize>,
    binary_file_paths: HashSet<String>,
}

/// Retrieve the status of the repository. Returns `Ok(None)` if the location
/// is not a git repository anymore.
pub fn get_status(repo: &Repo, include_untracked: bool) -> Result<Option<StatusResult>> {
    let mut args = vec!["--no-optional-locks", "status"];
    if include_untracked {
        args.push("--untracked-files=all");
    }
    args.extend(["--branch", "--porcelain=2", "-z"]);

    let out = git_with(
        args,
        &repo.workdir,
        "getStatus",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        log::debug!(
            "'git status' returned 128 for '{}' and is likely missing its .git directory",
            repo.workdir.display()
        );
        return Ok(None);
    }

    let parsed = parse_porcelain_status(&out.stdout);
    let mut headers = Vec::new();
    let mut entries = Vec::new();
    for item in parsed {
        match item {
            StatusItem::Header(h) => headers.push(h),
            StatusItem::Entry(e) => entries.push(e),
        }
    }

    let merge_head_found = is_merge_head_set(repo);
    let conflicted_in_index: Vec<&StatusEntry> = entries
        .iter()
        .filter(|e| CONFLICT_STATUS_CODES.contains(&e.status_code.as_str()))
        .collect();
    let rebase_internal_state = get_rebase_internal_state(repo);

    let conflict_details = get_conflict_details(
        repo,
        merge_head_found,
        &conflicted_in_index,
        rebase_internal_state.is_some(),
    );

    // Build the file map, preserving insertion order.
    let mut order: Vec<String> = Vec::new();
    let mut files: HashMap<String, WorkingDirectoryFileChange> = HashMap::new();
    for entry in &entries {
        let status = map_status(
            &entry.status_code,
            &entry.submodule_status_code,
            entry.rename_or_copy_score,
        );

        if let FileEntry::Ordinary {
            index: Some(GitStatusEntry::Added),
            working_tree: Some(GitStatusEntry::Deleted),
            ..
        } = status
        {
            // Added in the index but removed in the working directory: the
            // file won't be part of the commit, skip it.
            continue;
        }

        if matches!(status, FileEntry::Untracked { .. }) && files.remove(&entry.path).is_some() {
            // A staged delete plus an untracked file at the same path: only
            // show one entry.
            order.retain(|p| p != &entry.path);
        }

        let app_status = convert_to_app_status(&entry.path, &status, &conflict_details, entry.old_path.clone());

        let initial = if app_status.kind == AppFileStatusKind::Modified
            && app_status
                .submodule_status
                .map(|s| !s.commit_changed)
                .unwrap_or(false)
        {
            DiffSelectionType::None
        } else {
            DiffSelectionType::All
        };
        let selection = DiffSelection::from_initial_selection(initial);
        if !files.contains_key(&entry.path) {
            order.push(entry.path.clone());
        }
        files.insert(
            entry.path.clone(),
            WorkingDirectoryFileChange::new(entry.path.clone(), app_status, selection),
        );
    }
    let files: Vec<WorkingDirectoryFileChange> = order.into_iter().filter_map(|p| files.remove(&p)).collect();

    let mut result = StatusResult {
        exists: true,
        merge_head_found,
        rebase_internal_state,
        is_cherry_picking_head_found: is_cherry_pick_head_found(repo),
        is_reverting_head_found: is_revert_head_found(repo),
        squash_msg_found: is_squash_msg_set(repo),
        do_conflicted_files_exist: !conflicted_in_index.is_empty(),
        working_directory: WorkingDirectoryStatus::from_files(files),
        ..Default::default()
    };

    static AB_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^branch\.ab \+(\d+) -(\d+)$").unwrap());
    for header in headers {
        if let Some(oid) = header.strip_prefix("branch.oid ") {
            if oid != "(initial)" && oid.chars().all(|c| c.is_ascii_hexdigit()) {
                result.current_tip = Some(oid.to_string());
            }
        } else if let Some(head) = header.strip_prefix("branch.head ") {
            if head != "(detached)" {
                result.current_branch = Some(head.to_string());
            }
        } else if let Some(up) = header.strip_prefix("branch.upstream ") {
            result.current_upstream_branch = Some(up.to_string());
        } else if let Some(m) = AB_RE.captures(&header) {
            if let (Ok(ahead), Ok(behind)) = (m[1].parse(), m[2].parse()) {
                result.branch_ahead_behind = Some(AheadBehind { ahead, behind });
            }
        }
    }

    Ok(Some(result))
}

fn convert_to_app_status(
    path: &str,
    entry: &FileEntry,
    details: &ConflictFilesDetails,
    old_path: Option<String>,
) -> AppFileStatus {
    match entry {
        FileEntry::Ordinary {
            kind,
            submodule_status,
            ..
        } => AppFileStatus::plain(
            match kind {
                OrdinaryType::Added => AppFileStatusKind::New,
                OrdinaryType::Modified => AppFileStatusKind::Modified,
                OrdinaryType::Deleted => AppFileStatusKind::Deleted,
            },
            *submodule_status,
        ),
        FileEntry::Copied { submodule_status, .. } => match old_path {
            Some(old) => AppFileStatus::copied_or_renamed(AppFileStatusKind::Copied, old, false, *submodule_status),
            None => AppFileStatus::plain(AppFileStatusKind::New, *submodule_status),
        },
        FileEntry::Renamed {
            working_tree,
            rename_or_copy_score,
            submodule_status,
            ..
        } => match old_path {
            Some(old) => AppFileStatus::copied_or_renamed(
                AppFileStatusKind::Renamed,
                old,
                *working_tree == Some(GitStatusEntry::Modified)
                    || rename_or_copy_score.map(|s| s < 100).unwrap_or(false),
                *submodule_status,
            ),
            None => AppFileStatus::plain(AppFileStatusKind::New, *submodule_status),
        },
        FileEntry::Untracked { submodule_status } => {
            AppFileStatus::plain(AppFileStatusKind::Untracked, *submodule_status)
        }
        FileEntry::Conflicted(unmerged) => {
            let has_markers = matches!(
                unmerged.action,
                UnmergedEntrySummary::BothAdded | UnmergedEntrySummary::BothModified
            ) && !details.binary_file_paths.contains(path);
            let count = if has_markers {
                Some(details.conflict_counts_by_path.get(path).copied().unwrap_or(0))
            } else {
                None
            };
            AppFileStatus::conflicted(*unmerged, count)
        }
    }
}

fn get_conflict_details(
    repo: &Repo,
    merge_head_found: bool,
    conflicted: &[&StatusEntry],
    rebasing: bool,
) -> ConflictFilesDetails {
    let reference = if merge_head_found {
        Some("MERGE_HEAD")
    } else if rebasing {
        Some("REBASE_HEAD")
    } else if !conflicted.is_empty() {
        Some("HEAD")
    } else {
        None
    };
    let Some(reference) = reference else {
        return ConflictFilesDetails::default();
    };
    let counts = get_files_with_conflict_markers(repo).unwrap_or_default();
    let paths: Vec<&str> = conflicted.iter().map(|e| e.path.as_str()).collect();
    let binary = get_binary_paths(repo, reference, &paths).unwrap_or_default();
    ConflictFilesDetails {
        conflict_counts_by_path: counts,
        binary_file_paths: binary,
    }
}

/// Count leftover conflict markers per file via `git diff --check`.
pub fn get_files_with_conflict_markers(repo: &Repo) -> Result<HashMap<String, usize>> {
    let out = git_with(
        ["diff", "--check"],
        &repo.workdir,
        "getFilesWithConflictMarkers",
        GitOptions {
            success_exit_codes: Some(&[0, 2]),
            ..Default::default()
        },
    )?;
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^(.+):\d+: leftover conflict marker").unwrap());
    let text = out.stdout_str();
    let mut files = HashMap::new();
    for m in RE.captures_iter(&text) {
        *files.entry(m[1].to_string()).or_insert(0) += 1;
    }
    Ok(files)
}

/// Files git considers binary relative to `reference`, plus conflicted files
/// using the binary merge driver.
pub fn get_binary_paths(repo: &Repo, reference: &str, conflicted: &[&str]) -> Result<HashSet<String>> {
    let mut set = HashSet::new();
    let out = git_with(
        ["diff", "--numstat", "-z", reference],
        &repo.workdir,
        "getBinaryPaths",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 0 {
        // Records: "-\t-\tpath\0" or for renames "-\t-\t\0old\0new\0"
        let tokens: Vec<String> = split_nul(&out.stdout).map(|t| String::from_utf8_lossy(t).into_owned()).collect();
        let mut i = 0;
        while i < tokens.len() {
            let t = &tokens[i];
            if let Some(rest) = t.strip_prefix("-\t-\t") {
                if rest.is_empty() {
                    // rename: old, new follow
                    if let Some(new) = tokens.get(i + 2) {
                        set.insert(new.clone());
                    }
                    i += 3;
                    continue;
                }
                set.insert(rest.to_string());
            } else if t.ends_with('\t') && t.matches('\t').count() == 2 {
                // non-binary rename record: skip old/new
                i += 3;
                continue;
            }
            i += 1;
        }
    }

    if !conflicted.is_empty() {
        let stdin = conflicted.join("\0").into_bytes();
        let out = git_with(
            ["check-attr", "--stdin", "-z", "merge"],
            &repo.workdir,
            "getConflictedFilesUsingBinaryMergeDriver",
            GitOptions {
                stdin: Some(stdin),
                ..Default::default()
            },
        )?;
        let tokens: Vec<String> = split_nul(&out.stdout).map(|t| String::from_utf8_lossy(t).into_owned()).collect();
        for chunk in tokens.chunks(3) {
            if chunk.len() == 3 && chunk[1] == "merge" && chunk[2] == "binary" {
                set.insert(chunk[0].clone());
            }
        }
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let raw = b"# branch.oid 2c5f0a3c1fbd4e8a1d8b0e5fdc5a0bdbe4c3f9a1\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +1 -2\0\
1 .M N... 100644 100644 100644 abc123 abc123 src/lib.rs\0\
2 R. N... 100644 100644 100644 abc abc R100 new name.txt\0old name.txt\0\
u UU N... 100644 100644 100644 100644 a b c conflicted.txt\0\
? untracked file.txt\0";
        let items = parse_porcelain_status(raw);
        let entries: Vec<_> = items
            .iter()
            .filter_map(|i| match i {
                StatusItem::Entry(e) => Some(e),
                _ => None,
            })
            .collect();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].path, "src/lib.rs");
        assert_eq!(entries[1].path, "new name.txt");
        assert_eq!(entries[1].old_path.as_deref(), Some("old name.txt"));
        assert_eq!(entries[1].rename_or_copy_score, Some(100));
        assert_eq!(entries[2].status_code, "UU");
        assert_eq!(entries[3].path, "untracked file.txt");
        assert_eq!(items.iter().filter(|i| matches!(i, StatusItem::Header(_))).count(), 4);
    }

    #[test]
    fn maps_conflicts() {
        match map_status("UD", "N...", None) {
            FileEntry::Conflicted(u) => assert_eq!(u.action, UnmergedEntrySummary::DeletedByThem),
            other => panic!("unexpected {other:?}"),
        }
        match map_status(".M", "SC..", None) {
            FileEntry::Ordinary { submodule_status, .. } => {
                assert!(submodule_status.unwrap().commit_changed)
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
