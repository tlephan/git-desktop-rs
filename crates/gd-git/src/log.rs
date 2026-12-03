//! Port of `lib/git/log.ts` and `lib/git/git-delimiter-parser.ts`.

use crate::core::{git, git_with, split_nul, GitOptions, Result};
use crate::repo::Repo;
use gd_models::*;
use regex::Regex;
use std::sync::LazyLock;

/// File mode git uses for submodules.
const SUBMODULE_FILE_MODE: &str = "160000";

/// Build `-z --format=` arguments for a set of format placeholders and a
/// parser that splits the output into records of that many fields.
pub struct LogParser {
    fields: usize,
    pub format_args: Vec<String>,
}

impl LogParser {
    pub fn new(placeholders: &[&str]) -> Self {
        Self {
            fields: placeholders.len(),
            format_args: vec!["-z".into(), format!("--format={}", placeholders.join("%x00"))],
        }
    }

    /// Split output into records of `fields` fields each.
    pub fn parse<'a>(&self, output: &'a [u8]) -> Vec<Vec<&'a [u8]>> {
        // With `-z` and a tformat, every record is NUL-terminated, so the final
        // piece after splitting is empty.
        let mut records: Vec<&[u8]> = split_nul(output).collect();
        if records.last().map(|r| r.is_empty()).unwrap_or(false) {
            records.pop();
        }
        records
            .chunks_exact(self.fields)
            .map(|c| c.to_vec())
            .collect()
    }
}

/// Parser for `git for-each-ref --format=%00<fields>%00`.
pub struct ForEachRefParser {
    fields: usize,
    pub format_args: Vec<String>,
}

impl ForEachRefParser {
    pub fn new(placeholders: &[&str]) -> Self {
        Self {
            fields: placeholders.len(),
            format_args: vec![format!("--format=%00{}%00", placeholders.join("%00"))],
        }
    }

    pub fn parse(&self, output: &str) -> Vec<Vec<String>> {
        let records: Vec<&str> = output.split('\0').collect();
        let mut entries = Vec::new();
        let mut entry = Vec::with_capacity(self.fields);
        let n = records.len();
        for (i, rec) in records.iter().enumerate().take(n.saturating_sub(1)).skip(1) {
            if i % (self.fields + 1) == 0 {
                // separator: "\n"
                continue;
            }
            entry.push(rec.to_string());
            if entry.len() == self.fields {
                entries.push(std::mem::take(&mut entry));
            }
        }
        entries
    }
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Get commits for a revision range. Port of `getCommits`.
pub fn get_commits(
    repo: &Repo,
    revision_range: Option<&str>,
    limit: Option<usize>,
    skip: Option<usize>,
    additional_args: &[&str],
) -> Result<Vec<Commit>> {
    let parser = LogParser::new(&[
        "%H",
        "%h",
        "%s",
        "%b",
        "%an <%ae> %ad",
        "%cn <%ce> %cd",
        "%P",
        "%(trailers:unfold,only)",
        "%D",
    ]);
    let mut args: Vec<String> = vec!["log".into(), "--date=raw".into()];
    if let Some(l) = limit {
        args.push(format!("--max-count={l}"));
    }
    if let Some(s) = skip {
        args.push(format!("--skip={s}"));
    }
    args.extend(parser.format_args.iter().cloned());
    args.push("--no-show-signature".into());
    args.push("--no-color".into());
    args.extend(additional_args.iter().map(|s| s.to_string()));
    if let Some(range) = revision_range {
        let excluding = additional_args.iter().filter(|a| **a == "--not").count() % 2 == 1;
        if excluding {
            args.push("--not".into());
        }
        args.push("--end-of-options".into());
        args.push(range.into());
    }
    args.push("--".into());

    let out = git_with(
        &args,
        &repo.workdir,
        "getCommits",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        return Ok(Vec::new());
    }

    let mut commits = Vec::new();
    for rec in parser.parse(&out.stdout) {
        let sha = lossy(rec[0]);
        let short_sha = lossy(rec[1]);
        let summary = lossy(&rec[2][..rec[2].len().min(100 * 1024)]);
        let body = lossy(&rec[3][..rec[3].len().min(100 * 1024)]);
        let author = CommitIdentity::parse(&lossy(rec[4]));
        let committer = CommitIdentity::parse(&lossy(rec[5]));
        let parents: Vec<String> = lossy(rec[6]).split(' ').filter(|s| !s.is_empty()).map(String::from).collect();
        let trailers = parse_raw_unfolded_trailers(&lossy(rec[7]), ":");
        let tags: Vec<String> = lossy(rec[8])
            .split(", ")
            .filter_map(|r| r.strip_prefix("tag: ").map(String::from))
            .collect();
        let (Some(author), Some(committer)) = (author, committer) else {
            log::warn!("could not parse identity for commit {sha}");
            continue;
        };
        // Strip the leading newline git emits between records.
        let sha = sha.trim_start_matches('\n').to_string();
        commits.push(Commit::new(
            sha,
            short_sha,
            summary,
            body,
            author,
            committer,
            parents,
            trailers,
            tags,
        ));
    }
    Ok(commits)
}

/// Get a single commit.
pub fn get_commit(repo: &Repo, reference: &str) -> Result<Option<Commit>> {
    Ok(get_commits(repo, Some(reference), Some(1), None, &[])?.into_iter().next())
}

/// Files changed in a commit plus line statistics. Port of `IChangesetData`.
#[derive(Debug, Clone, Default)]
pub struct ChangesetData {
    pub files: Vec<CommittedFileChange>,
    pub lines_added: usize,
    pub lines_deleted: usize,
}

fn map_log_status(raw: &str, old_path: Option<String>, src_mode: &str, dst_mode: &str) -> AppFileStatus {
    let status = raw.trim();
    let submodule = if src_mode == SUBMODULE_FILE_MODE && dst_mode == SUBMODULE_FILE_MODE && status == "M" {
        Some(SubmoduleStatus {
            commit_changed: true,
            ..Default::default()
        })
    } else if (src_mode == SUBMODULE_FILE_MODE && status == "D") || (dst_mode == SUBMODULE_FILE_MODE && status == "A") {
        Some(SubmoduleStatus::default())
    } else {
        None
    };
    match (status, old_path) {
        ("M", _) => AppFileStatus::plain(AppFileStatusKind::Modified, submodule),
        ("A", _) => AppFileStatus::plain(AppFileStatusKind::New, submodule),
        ("?", _) => AppFileStatus::plain(AppFileStatusKind::Untracked, submodule),
        ("D", _) => AppFileStatus::plain(AppFileStatusKind::Deleted, submodule),
        (s, Some(old)) if s.starts_with('R') => {
            AppFileStatus::copied_or_renamed(AppFileStatusKind::Renamed, old, s != "R100" && s != "R", submodule)
        }
        (s, Some(old)) if s.starts_with('C') => AppFileStatus::copied_or_renamed(AppFileStatusKind::Copied, old, false, submodule),
        _ => AppFileStatus::plain(AppFileStatusKind::Modified, submodule),
    }
}

static NUMSTAT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+|-)\t(\d+|-)\t").unwrap());

/// Parse `--raw --numstat -z` output. Port of `parseRawLogWithNumstat`.
pub fn parse_raw_log_with_numstat(stdout: &str, sha: &str, parent_commitish: &str) -> ChangesetData {
    let mut data = ChangesetData::default();
    let mut numstat_count = 0;
    let lines: Vec<&str> = stdout.split('\0').collect();
    let mut i = 0;
    while i + 1 < lines.len() {
        let line = lines[i].trim_start_matches('\n');
        if line.starts_with(':') {
            let comps: Vec<&str> = line.split(' ').collect();
            let src_mode = comps.first().map(|s| s.trim_start_matches(':')).unwrap_or("");
            let dst_mode = comps.get(1).copied().unwrap_or("");
            let status = comps.last().copied().unwrap_or("");
            let old_path = if status.starts_with('R') || status.starts_with('C') {
                i += 1;
                lines.get(i).map(|s| s.to_string())
            } else {
                None
            };
            i += 1;
            let path = lines.get(i).copied().unwrap_or("").to_string();
            data.files.push(CommittedFileChange::new(
                path,
                map_log_status(status, old_path, src_mode, dst_mode),
                sha,
                parent_commitish,
            ));
        } else if let Some(m) = NUMSTAT_RE.captures(line) {
            data.lines_added += m[1].parse::<usize>().unwrap_or(0);
            data.lines_deleted += m[2].parse::<usize>().unwrap_or(0);
            if let Some(f) = data.files.get(numstat_count) {
                if matches!(f.status().kind, AppFileStatusKind::Renamed | AppFileStatusKind::Copied) {
                    i += 2;
                }
            }
            numstat_count += 1;
        }
        i += 1;
    }
    data
}

/// Files changed in a single commit. Port of `getChangedFiles`.
pub fn get_changed_files(repo: &Repo, sha: &str) -> Result<ChangesetData> {
    let out = git(
        [
            "log",
            sha,
            "-C",
            "-M",
            "-m",
            "-1",
            "--no-show-signature",
            "--first-parent",
            "--raw",
            "--format=format:",
            "--numstat",
            "-z",
            "--",
        ],
        &repo.workdir,
        "getChangedFiles",
    )?;
    Ok(parse_raw_log_with_numstat(&out.stdout_str(), sha, &format!("{sha}^")))
}

/// Files changed across a range of commits (inclusive), for multi-select in
/// History. Port of `getCommitRangeChangedFiles`.
pub fn get_commit_range_changed_files(repo: &Repo, oldest: &str, newest: &str) -> Result<ChangesetData> {
    let base = format!("{oldest}^");
    let out = git_with(
        ["diff", &base, newest, "-C", "-M", "-z", "--raw", "--numstat", "--"],
        &repo.workdir,
        "getCommitRangeChangedFiles",
        GitOptions {
            success_exit_codes: Some(&[0, 128]),
            ..Default::default()
        },
    )?;
    if out.exit_code == 128 {
        // Oldest is the root commit: diff against the empty tree.
        let out = git(
            ["diff", crate::stage::NULL_TREE_SHA, newest, "-C", "-M", "-z", "--raw", "--numstat", "--"],
            &repo.workdir,
            "getCommitRangeChangedFiles",
        )?;
        return Ok(parse_raw_log_with_numstat(&out.stdout_str(), newest, crate::stage::NULL_TREE_SHA));
    }
    Ok(parse_raw_log_with_numstat(&out.stdout_str(), newest, &base))
}

/// Count commits in a range.
pub fn get_commit_count(repo: &Repo, range: &str) -> Result<usize> {
    let out = git(["rev-list", "--count", range, "--"], &repo.workdir, "getCommitCount")?;
    Ok(out.stdout_str().trim().parse().unwrap_or(0))
}

/// Search commits by message/author/SHA. Returns matching commits.
pub fn search_commits(repo: &Repo, query: &str, limit: usize) -> Result<Vec<Commit>> {
    let grep = format!("--grep={query}");
    let author = format!("--author={query}");
    let mut by_message = get_commits(repo, Some("HEAD"), Some(limit), None, &["-i", "--fixed-strings", &grep])?;
    let by_author = get_commits(repo, Some("HEAD"), Some(limit), None, &["-i", "--fixed-strings", &author])?;
    for c in by_author {
        if !by_message.iter().any(|m| m.sha == c.sha) {
            by_message.push(c);
        }
    }
    if query.len() >= 4 && query.chars().all(|c| c.is_ascii_hexdigit()) {
        if let Ok(Some(c)) = get_commit(repo, query) {
            if !by_message.iter().any(|m| m.sha == c.sha) {
                by_message.insert(0, c);
            }
        }
    }
    by_message.sort_by(|a, b| b.committer.timestamp.cmp(&a.committer.timestamp));
    by_message.truncate(limit);
    Ok(by_message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numstat() {
        let raw = ":100644 100644 aaa bbb M\0src/a.rs\0:000000 100644 000 ccc A\0new.txt\0:100644 100644 ddd eee R087\0old.txt\0renamed.txt\0\
3\t1\tsrc/a.rs\0" .to_string()
            + "5\t0\tnew.txt\0" + "1\t1\t\0old.txt\0renamed.txt\0";
        let d = parse_raw_log_with_numstat(&raw, "abc", "abc^");
        assert_eq!(d.files.len(), 3);
        assert_eq!(d.files[2].status().kind, AppFileStatusKind::Renamed);
        assert_eq!(d.files[2].status().old_path.as_deref(), Some("old.txt"));
        assert!(d.files[2].status().rename_includes_modifications);
        assert_eq!(d.lines_added, 9);
        assert_eq!(d.lines_deleted, 2);
    }

    #[test]
    fn for_each_ref_parser() {
        let p = ForEachRefParser::new(&["%(refname)", "%(objectname)"]);
        let out = "\0refs/heads/main\0abc\0\n\0refs/heads/dev\0def\0\n";
        let parsed = p.parse(out);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1][0], "refs/heads/dev");
        assert_eq!(parsed[1][1], "def");
    }

    #[test]
    fn log_parser_splits_records() {
        let p = LogParser::new(&["%H", "%s"]);
        let out = b"aaa\0first\0bbb\0second\0";
        let parsed = p.parse(out);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1][1], b"second");
    }
}
