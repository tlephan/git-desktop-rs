//! Port of `lib/diff-parser.ts` and `lib/git/diff.ts`.

use crate::config::get_config_value;
use crate::core::{git_with, GitOptions, Result};
use crate::repo::Repo;
use gd_models::*;
use regex::Regex;
use std::path::Path;
use std::sync::{Arc, LazyLock};

/// Buffers larger than this can't be rendered at all.
pub const MAX_DIFF_BUFFER_SIZE: usize = 70_000_000;
/// Diffs larger than this are shown as "large" and rendered on demand.
pub const MAX_REASONABLE_DIFF_SIZE: usize = MAX_DIFF_BUFFER_SIZE / 16;
/// Diffs with lines longer than this are considered "large".
pub const MAX_CHARACTERS_PER_LINE: usize = 5000;

const IMAGE_FILE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "ico", "webp", "bmp", "avif"];

/// Treat file names literally. Port of `ensureRelativePath`.
pub fn literal_pathspec(path: &str) -> String {
    if Path::new(path).is_absolute() {
        format!(":(top,literal){path}")
    } else {
        format!(":(literal){path}")
    }
}

// ---------------------------------------------------------------------------
// Unified diff parser
// ---------------------------------------------------------------------------

static HUNK_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap());
static HIDDEN_BIDI_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\u{202A}-\u{202E}\u{2066}-\u{2069}]").unwrap());

/// Whether the text contains invisible bidirectional unicode characters.
pub fn has_hidden_bidi_chars(text: &str) -> bool {
    HIDDEN_BIDI_RE.is_match(text)
}

/// Parse a hunk header line like `@@ -84,10 +82,8 @@ heading`.
pub fn parse_hunk_header(line: &str) -> Option<DiffHunkHeader> {
    let m = HUNK_HEADER_RE.captures(line)?;
    let num = |i: usize, default: Option<usize>| -> Option<usize> {
        match m.get(i) {
            Some(s) => s.as_str().parse().ok(),
            None => default,
        }
    };
    Some(DiffHunkHeader {
        old_start_line: num(1, None)?,
        old_line_count: num(2, Some(1))?,
        new_start_line: num(3, None)?,
        new_line_count: num(4, Some(1))?,
    })
}

/// Parse a well-formed unified diff into hunks and lines. Port of
/// `DiffParser.parse`.
pub fn parse_raw_diff(text: &str) -> RawDiff {
    // Split into lines without their terminators, remembering offsets.
    let lines: Vec<&str> = text.split('\n').collect();
    let mut idx = 0;

    // Header: everything up to and including the `+++` line, or a
    // "Binary files ... differ" marker.
    let mut is_binary = false;
    let mut found_header_end = false;
    while idx < lines.len() {
        let line = lines[idx];
        idx += 1;
        if line.starts_with("Binary files ") && line.trim_end().ends_with("differ") {
            is_binary = true;
            found_header_end = true;
            break;
        }
        if line.starts_with("+++") {
            found_header_end = true;
            break;
        }
    }
    let header = lines[..idx.min(lines.len())].join("\n");

    if !found_header_end || is_binary {
        return RawDiff {
            header,
            contents: String::new(),
            hunks: Vec::new(),
            is_binary,
            max_line_number: 0,
            has_hidden_bidi_chars: false,
        };
    }

    let content_start = idx;
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut lines_consumed = 0usize;

    while idx < lines.len() {
        let header_line = lines[idx];
        if header_line.is_empty() {
            // Trailing newline at the end of the diff.
            idx += 1;
            continue;
        }
        let Some(hunk_header) = parse_hunk_header(header_line) else {
            log::warn!("Invalid hunk header format: {header_line}");
            break;
        };
        idx += 1;

        let mut hunk_lines = vec![DiffLine::new(header_line, DiffLineType::Hunk, Some(1), None, None)];
        let mut rolling_before = hunk_header.old_start_line;
        let mut rolling_after = hunk_header.new_start_line;
        let mut diff_line_number = lines_consumed;

        while idx < lines.len() {
            let line = lines[idx];
            let Some(prefix) = line.chars().next() else {
                break;
            };
            match prefix {
                '\\' => {
                    if let Some(last) = hunk_lines.last_mut() {
                        last.no_trailing_newline = true;
                    }
                    idx += 1;
                    continue;
                }
                '+' => {
                    diff_line_number += 1;
                    hunk_lines.push(DiffLine::new(line, DiffLineType::Add, Some(diff_line_number), None, Some(rolling_after)));
                    rolling_after += 1;
                }
                '-' => {
                    diff_line_number += 1;
                    hunk_lines.push(DiffLine::new(line, DiffLineType::Delete, Some(diff_line_number), Some(rolling_before), None));
                    rolling_before += 1;
                }
                ' ' => {
                    diff_line_number += 1;
                    hunk_lines.push(DiffLine::new(
                        line,
                        DiffLineType::Context,
                        Some(diff_line_number),
                        Some(rolling_before),
                        Some(rolling_after),
                    ));
                    rolling_before += 1;
                    rolling_after += 1;
                }
                _ => break,
            }
            idx += 1;
        }

        if hunk_lines.len() == 1 {
            log::warn!("Malformed diff, empty hunk");
            break;
        }

        let expansion = hunk_header_expansion_type(hunks.len(), &hunk_header, hunks.last());
        let count = hunk_lines.len();
        hunks.push(DiffHunk {
            header: hunk_header,
            lines: hunk_lines,
            unified_diff_start: lines_consumed,
            unified_diff_end: lines_consumed + count - 1,
            expansion_type: expansion,
        });
        lines_consumed += count;
    }

    let contents = lines[content_start.min(lines.len())..]
        .iter()
        .filter(|l| !l.starts_with("\\ No newline at end of file"))
        .copied()
        .collect::<Vec<_>>()
        .join("\n");

    let max_line_number = largest_line_number(&hunks);
    RawDiff {
        header,
        contents,
        hunks,
        is_binary: false,
        max_line_number,
        has_hidden_bidi_chars: has_hidden_bidi_chars(text),
    }
}

// ---------------------------------------------------------------------------
// Producing diffs
// ---------------------------------------------------------------------------

static LINE_ENDINGS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"', (CRLF|CR|LF) will be replaced by (CRLF|CR|LF) the .*").unwrap());

fn parse_line_endings_warning(stderr: &str) -> Option<LineEndingsChange> {
    let m = LINE_ENDINGS_RE.captures(stderr)?;
    Some(LineEndingsChange {
        from: LineEnding::parse(&m[1])?,
        to: LineEnding::parse(&m[2])?,
    })
}

/// Desktop splits `--patch-with-raw -z` output on NUL and uses the last piece.
fn raw_diff_from_output(output: &[u8]) -> RawDiff {
    let text = String::from_utf8_lossy(output);
    let last = text.rsplit('\0').next().unwrap_or("");
    parse_raw_diff(last)
}

fn extension_of(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn media_type_for_extension(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => "text/plain",
    }
}

pub fn is_image_path(path: &str) -> bool {
    IMAGE_FILE_EXTENSIONS.contains(&extension_of(path).as_str())
}

/// Which side of a diff we are building.
enum DiffSource<'a> {
    WorkingDirectory,
    Commit { parent_commitish: &'a str },
}

fn build_diff(
    output: &[u8],
    repo: &Repo,
    file: &FileChange,
    newest: &str,
    oldest: &str,
    source: DiffSource<'_>,
    line_endings_change: Option<LineEndingsChange>,
) -> Result<Diff> {
    if let Some(sm) = file.status.submodule_status {
        return Ok(build_submodule_diff(output, repo, file, sm));
    }

    if output.len() > MAX_DIFF_BUFFER_SIZE {
        return Ok(Diff::Unrenderable);
    }

    let raw = raw_diff_from_output(output);
    let too_large = output.len() > MAX_REASONABLE_DIFF_SIZE
        || raw
            .hunks
            .iter()
            .any(|h| h.lines.iter().any(|l| l.text.len() > MAX_CHARACTERS_PER_LINE));

    let text = TextDiff {
        text: raw.contents.clone(),
        hunks: raw.hunks.clone(),
        line_endings_change,
        max_line_number: raw.max_line_number,
        has_hidden_bidi_chars: raw.has_hidden_bidi_chars,
    };

    if too_large {
        return Ok(Diff::LargeText(text));
    }

    if raw.is_binary {
        if !is_image_path(&file.path) {
            return Ok(Diff::Binary);
        }
        return image_diff(repo, file, newest, oldest, source);
    }

    Ok(Diff::Text(text))
}

fn build_submodule_diff(output: &[u8], repo: &Repo, file: &FileChange, status: SubmoduleStatus) -> Diff {
    let path = file.path.clone();
    let full_path = repo.workdir.join(&path).to_string_lossy().into_owned();
    let url = get_config_value(repo, &format!("submodule.{path}.url"), true).ok().flatten();
    let mut old_sha = None;
    let mut new_sha = None;
    if status.commit_changed || file.status.kind == AppFileStatusKind::New || file.status.kind == AppFileStatusKind::Deleted {
        let text = String::from_utf8_lossy(output);
        static OLD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-Subproject commit ([^-\s]+)(-dirty)?$").unwrap());
        static NEW_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+Subproject commit ([^-\s]+)(-dirty)?$").unwrap());
        let (old_re, new_re) = (&*OLD_RE, &*NEW_RE);
        for line in text.split(['\n', '\0']) {
            if old_sha.is_none() {
                if let Some(m) = old_re.captures(line) {
                    old_sha = Some(m[1].to_string());
                }
            }
            if new_sha.is_none() {
                if let Some(m) = new_re.captures(line) {
                    new_sha = Some(m[1].to_string());
                }
            }
        }
    }
    Diff::Submodule(SubmoduleDiff {
        full_path,
        path,
        url,
        status,
        old_sha,
        new_sha,
    })
}

fn image_diff(repo: &Repo, file: &FileChange, newest: &str, oldest: &str, source: DiffSource<'_>) -> Result<Diff> {
    let kind = file.status.kind;
    let old_path = file.status.old_path.as_deref().unwrap_or(&file.path);
    let mut previous = None;
    let mut current = None;
    match source {
        DiffSource::WorkingDirectory => {
            if kind != AppFileStatusKind::Deleted {
                current = working_directory_image(repo, &file.path);
            }
            if kind != AppFileStatusKind::New && kind != AppFileStatusKind::Untracked {
                previous = blob_image(repo, old_path, "HEAD");
            }
        }
        DiffSource::Commit { parent_commitish } => {
            if kind != AppFileStatusKind::Deleted {
                current = blob_image(repo, &file.path, newest);
            }
            if kind != AppFileStatusKind::New && kind != AppFileStatusKind::Untracked && kind != AppFileStatusKind::Deleted {
                previous = blob_image(repo, old_path, &format!("{oldest}^"));
            }
            if kind == AppFileStatusKind::Deleted {
                previous = blob_image(repo, old_path, parent_commitish);
            }
        }
    }
    Ok(Diff::Image { previous, current })
}

fn blob_image(repo: &Repo, path: &str, commitish: &str) -> Option<DiffImage> {
    let contents = get_blob_contents(repo, commitish, path).ok()?;
    let ext = extension_of(path);
    Some(DiffImage {
        bytes: contents.len(),
        contents: Arc::new(contents),
        media_type: media_type_for_extension(&ext).into(),
    })
}

fn working_directory_image(repo: &Repo, path: &str) -> Option<DiffImage> {
    let contents = std::fs::read(repo.workdir.join(path)).ok()?;
    let ext = extension_of(path);
    Some(DiffImage {
        bytes: contents.len(),
        contents: Arc::new(contents),
        media_type: media_type_for_extension(&ext).into(),
    })
}

/// Read the contents of a file at a given commit-ish (`git show <rev>:<path>`).
pub fn get_blob_contents(repo: &Repo, commitish: &str, path: &str) -> Result<Vec<u8>> {
    let spec = format!("{commitish}:{path}");
    let out = git_with(
        ["show", &spec],
        &repo.workdir,
        "getBlobContents",
        GitOptions::default(),
    )?;
    Ok(out.stdout)
}

/// Read the contents of the file in the index (`git show :<path>`), or a
/// specific merge stage (`:2:` ours, `:3:` theirs).
pub fn get_index_contents(repo: &Repo, path: &str, stage: Option<u8>) -> Result<Vec<u8>> {
    let spec = match stage {
        Some(s) => format!(":{s}:{path}"),
        None => format!(":{path}"),
    };
    let out = git_with(["show", &spec], &repo.workdir, "getIndexContents", GitOptions::default())?;
    Ok(out.stdout)
}

/// Render the diff for a file in the working directory, relative to HEAD.
pub fn get_working_directory_diff(repo: &Repo, file: &WorkingDirectoryFileChange, hide_whitespace: bool) -> Result<Diff> {
    let status = file.status();
    let mut args: Vec<String> = vec!["diff".into()];
    if hide_whitespace {
        args.push("-w".into());
    }
    args.extend(["--no-ext-diff", "--patch-with-raw", "-z", "--no-color"].map(String::from));
    let mut success: &[i32] = &[0];
    let is_submodule = status.submodule_status.is_some();

    if !is_submodule && matches!(status.kind, AppFileStatusKind::New | AppFileStatusKind::Untracked) {
        success = &[0, 1];
        args.extend(["--no-index".into(), "--".into(), "/dev/null".into(), file.path().to_string()]);
    } else if status.kind == AppFileStatusKind::Renamed {
        args.push("--".into());
        args.push(literal_pathspec(file.path()));
    } else {
        args.push("HEAD".into());
        args.push("--".into());
        args.push(literal_pathspec(file.path()));
    }

    let out = git_with(
        &args,
        &repo.workdir,
        "getWorkingDirectoryDiff",
        GitOptions {
            success_exit_codes: Some(success),
            ..Default::default()
        },
    );

    let out = match out {
        Ok(o) => o,
        Err(e) => {
            // An unborn HEAD makes `git diff HEAD` fail; fall back to the index.
            let unborn = e.stderr().contains("bad revision 'HEAD'") || e.stderr().contains("ambiguous argument 'HEAD'");
            if unborn && !matches!(status.kind, AppFileStatusKind::New | AppFileStatusKind::Untracked) {
                let mut args2: Vec<String> = vec!["diff".into(), "--no-ext-diff".into(), "--patch-with-raw".into(), "-z".into(), "--no-color".into(), "--cached".into(), "--".into(), literal_pathspec(file.path())];
                if hide_whitespace {
                    args2.insert(1, "-w".into());
                }
                git_with(&args2, &repo.workdir, "getWorkingDirectoryDiff", GitOptions::default())?
            } else {
                return Err(e);
            }
        }
    };

    let line_endings_change = parse_line_endings_warning(&out.stderr);
    build_diff(&out.stdout, repo, &file.change, "HEAD", "HEAD", DiffSource::WorkingDirectory, line_endings_change)
}

/// Render the difference between a file in the given commit and its parent.
pub fn get_commit_diff(repo: &Repo, file: &CommittedFileChange, commitish: &str, hide_whitespace: bool) -> Result<Diff> {
    let mut args: Vec<String> = vec!["log".into(), commitish.into()];
    if hide_whitespace {
        args.push("-w".into());
    }
    args.extend(["-m", "-1", "--first-parent", "--patch-with-raw", "--format=", "-z", "--no-color", "--"].map(String::from));
    args.push(literal_pathspec(file.path()));
    if let Some(old) = &file.status().old_path {
        args.push(literal_pathspec(old));
    }
    let out = git_with(&args, &repo.workdir, "getCommitDiff", GitOptions::default())?;
    build_diff(
        &out.stdout,
        repo,
        &file.change,
        commitish,
        commitish,
        DiffSource::Commit {
            parent_commitish: &file.parent_commitish,
        },
        None,
    )
}

/// Diff of a file across a range of commits (multi-commit selection in
/// History). `oldest` and `newest` are inclusive.
pub fn get_commit_range_diff(
    repo: &Repo,
    file: &CommittedFileChange,
    oldest: &str,
    newest: &str,
    hide_whitespace: bool,
) -> Result<Diff> {
    // The file list (`get_commit_range_changed_files`) already resolved the
    // base: `oldest^`, or the empty tree when `oldest` is the root commit
    // (where `oldest^` doesn't exist).
    let base = if file.parent_commitish.is_empty() { format!("{oldest}^") } else { file.parent_commitish.clone() };
    let mut args: Vec<String> = vec!["diff".into(), base.clone(), newest.into()];
    if hide_whitespace {
        args.push("-w".into());
    }
    args.extend(["--no-ext-diff", "--patch-with-raw", "-z", "--no-color", "--"].map(String::from));
    args.push(literal_pathspec(file.path()));
    if let Some(old) = &file.status().old_path {
        args.push(literal_pathspec(old));
    }
    let out = git_with(&args, &repo.workdir, "getCommitRangeDiff", GitOptions::default())?;
    build_diff(
        &out.stdout,
        repo,
        &file.change,
        newest,
        oldest,
        DiffSource::Commit {
            parent_commitish: &base,
        },
        None,
    )
}

/// Get the full text contents of a file on one side of a diff, used for
/// expanding hunks. Returns lines without terminators.
pub fn get_file_lines(repo: &Repo, commitish: Option<&str>, path: &str) -> Result<Vec<String>> {
    let bytes = match commitish {
        Some(c) => get_blob_contents(repo, c, path)?,
        None => std::fs::read(repo.workdir.join(path))?,
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
    if lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/file.txt b/file.txt
index e69de29..4b825dc 100644
--- a/file.txt
+++ b/file.txt
@@ -1,3 +1,4 @@
 line one
-line two
+line 2
+line 2.5
 line three
@@ -10 +11,2 @@ fn heading()
 ten
+eleven
\\ No newline at end of file
";

    #[test]
    fn parses_hunks() {
        let d = parse_raw_diff(SAMPLE);
        assert!(!d.is_binary);
        assert_eq!(d.hunks.len(), 2);
        let h0 = &d.hunks[0];
        assert_eq!(h0.header.old_start_line, 1);
        assert_eq!(h0.header.new_line_count, 4);
        assert_eq!(h0.lines.len(), 6);
        assert_eq!(h0.unified_diff_start, 0);
        assert_eq!(h0.unified_diff_end, 5);
        assert_eq!(h0.lines[2].line_type, DiffLineType::Delete);
        assert_eq!(h0.lines[2].old_line_number, Some(2));
        assert_eq!(h0.lines[3].new_line_number, Some(2));
        let h1 = &d.hunks[1];
        assert_eq!(h1.header.old_line_count, 1);
        assert_eq!(h1.unified_diff_start, 6);
        assert!(h1.lines.last().unwrap().no_trailing_newline);
        assert_eq!(d.max_line_number, 12);
        assert!(!d.contents.contains("No newline"));
    }

    #[test]
    fn detects_binary() {
        let d = parse_raw_diff("diff --git a/x.png b/x.png\nindex 1..2 100644\nBinary files a/x.png and b/x.png differ\n");
        assert!(d.is_binary);
    }

    #[test]
    fn empty_diff() {
        let d = parse_raw_diff("");
        assert!(d.hunks.is_empty());
    }

    #[test]
    fn detects_bidi() {
        assert!(has_hidden_bidi_chars("a\u{202E}b"));
        assert!(!has_hidden_bidi_chars("plain"));
    }
}
