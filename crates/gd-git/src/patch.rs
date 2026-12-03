//! Port of `lib/patch-formatter.ts`: generate patches from partial
//! selections, for partial commits and for discarding selected lines.

use gd_models::*;

/// Quote a patch file name the way git does (`quote_c_style`) when it holds
/// characters that would otherwise break the header: a newline in a file
/// name could inject header or hunk lines into the patch given to
/// `git apply`, and a tab would end the name early.
fn quote_patch_name(name: &str) -> String {
    if !name.chars().any(|c| c == '"' || c == '\\' || c.is_ascii_control()) {
        return name.to_string();
    }
    let mut out = String::with_capacity(name.len() + 2);
    out.push('"');
    for c in name.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn format_patch_header(from: Option<&str>, to: Option<&str>) -> String {
    let from = from.map(|p| quote_patch_name(&format!("a/{p}"))).unwrap_or_else(|| "/dev/null".into());
    let to = to.map(|p| quote_patch_name(&format!("b/{p}"))).unwrap_or_else(|| "/dev/null".into());
    format!("--- {from}\n+++ {to}\n")
}

fn format_patch_header_for_file(file: &WorkingDirectoryFileChange) -> String {
    match file.status().kind {
        AppFileStatusKind::New | AppFileStatusKind::Untracked => format_patch_header(None, Some(file.path())),
        // Renamed files must target the new path since the patch is applied
        // along with the rename.
        _ => format_patch_header(Some(file.path()), Some(file.path())),
    }
}

fn format_hunk_header(old_start: usize, old_count: usize, new_start: usize, new_count: usize) -> String {
    let before = if old_count == 1 {
        format!("{old_start}")
    } else {
        format!("{old_start},{old_count}")
    };
    let after = if new_count == 1 {
        format!("{new_start}")
    } else {
        format!("{new_start},{new_count}")
    };
    format!("@@ -{before} +{after} @@\n")
}

/// Build a patch containing only the selected lines of `file`, suitable for
/// `git apply --cached`.
pub fn format_patch(file: &WorkingDirectoryFileChange, diff: &TextDiff) -> Option<String> {
    let mut patch = String::new();
    let is_new = matches!(file.status().kind, AppFileStatusKind::New | AppFileStatusKind::Untracked);

    for hunk in &diff.hunks {
        let mut buf = String::new();
        let mut old_count = 0;
        let mut new_count = 0;
        let mut any_changes = false;

        for (line_index, line) in hunk.lines.iter().enumerate() {
            let absolute = hunk.unified_diff_start + line_index;
            match line.line_type {
                DiffLineType::Hunk => continue,
                DiffLineType::Context => {
                    buf.push_str(&line.text);
                    buf.push('\n');
                    old_count += 1;
                    new_count += 1;
                }
                _ if file.selection.is_selected(absolute) => {
                    buf.push_str(&line.text);
                    buf.push('\n');
                    if line.line_type == DiffLineType::Add {
                        new_count += 1;
                    } else {
                        old_count += 1;
                    }
                    any_changes = true;
                }
                DiffLineType::Add => {
                    // Unselected addition: pretend it never happened.
                    continue;
                }
                DiffLineType::Delete => {
                    if is_new {
                        continue;
                    }
                    let selected_add_follows = || {
                        hunk.lines.iter().enumerate().skip(line_index + 1).any(|(i, l)| l.line_type == DiffLineType::Add && file.selection.is_selected(hunk.unified_diff_start + i))
                    };
                    if line.no_trailing_newline && selected_add_follows() {
                        // The old file's last line (no newline) is kept, but
                        // selected lines are added after it: as context it
                        // would keep its "no newline" marker and the next
                        // line would be glued onto it. Re-add it with a
                        // newline instead.
                        buf.push('-');
                        buf.push_str(line.content());
                        buf.push_str("\n\\ No newline at end of file\n+");
                        buf.push_str(line.content());
                        buf.push('\n');
                        old_count += 1;
                        new_count += 1;
                        continue;
                    }
                    // Unselected deletion: keep the line as context.
                    buf.push(' ');
                    buf.push_str(line.content());
                    buf.push('\n');
                    old_count += 1;
                    new_count += 1;
                }
            }
            if line.no_trailing_newline {
                buf.push_str("\\ No newline at end of file\n");
            }
        }

        if !any_changes {
            continue;
        }
        patch.push_str(&format_hunk_header(
            hunk.header.old_start_line,
            old_count,
            hunk.header.new_start_line,
            new_count,
        ));
        patch.push_str(&buf);
    }

    if patch.is_empty() {
        log::debug!("formatPatch: empty patch for {}", file.path());
        return None;
    }
    Some(format_patch_header_for_file(file) + &patch)
}

/// Build a reverse patch that discards the selected lines of a file from the
/// working directory.
pub fn format_patch_to_discard_changes(file_path: &str, diff: &TextDiff, selection: &DiffSelection) -> Option<String> {
    let mut patch = String::new();
    for hunk in &diff.hunks {
        let mut buf = String::new();
        let mut old_count = 0;
        let mut new_count = 0;
        let mut any_changes = false;

        for (line_index, line) in hunk.lines.iter().enumerate() {
            let absolute = hunk.unified_diff_start + line_index;
            match line.line_type {
                DiffLineType::Hunk => continue,
                DiffLineType::Context => {
                    buf.push_str(&line.text);
                    buf.push('\n');
                    old_count += 1;
                    new_count += 1;
                }
                _ if selection.is_selected(absolute) => {
                    if line.line_type == DiffLineType::Add {
                        buf.push('-');
                        buf.push_str(line.content());
                        buf.push('\n');
                        new_count += 1;
                    } else {
                        buf.push('+');
                        buf.push_str(line.content());
                        buf.push('\n');
                        old_count += 1;
                    }
                    any_changes = true;
                }
                DiffLineType::Add => {
                    // Stays in the file: emit as context.
                    old_count += 1;
                    new_count += 1;
                    buf.push(' ');
                    buf.push_str(line.content());
                    buf.push('\n');
                }
                DiffLineType::Delete => continue,
            }
            if line.no_trailing_newline {
                buf.push_str("\\ No newline at end of file\n");
            }
        }

        if !any_changes {
            continue;
        }
        patch.push_str(&format_hunk_header(
            hunk.header.new_start_line,
            new_count,
            hunk.header.old_start_line,
            old_count,
        ));
        patch.push_str(&buf);
    }

    if patch.is_empty() {
        None
    } else {
        Some(format_patch_header(Some(file_path), Some(file_path)) + &patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_raw_diff;

    fn text_diff(raw: &str) -> TextDiff {
        let d = parse_raw_diff(raw);
        TextDiff {
            text: d.contents,
            hunks: d.hunks,
            line_endings_change: None,
            max_line_number: d.max_line_number,
            has_hidden_bidi_chars: false,
        }
    }

    const RAW: &str = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";

    #[test]
    fn partial_patch_keeps_unselected_delete_as_context() {
        let diff = text_diff(RAW);
        let selection = DiffSelection::from_initial_selection(DiffSelectionType::All)
            .with_selectable_lines(diff.selectable_lines())
            .with_line_selection(2, false); // deselect "-b"
        let file = WorkingDirectoryFileChange::new("f", AppFileStatus::plain(AppFileStatusKind::Modified, None), selection);
        let patch = format_patch(&file, &diff).unwrap();
        assert_eq!(patch, "--- a/f\n+++ b/f\n@@ -1,3 +1,4 @@\n a\n b\n+B\n c\n");
    }

    #[test]
    fn unselected_last_line_without_newline_is_readded_before_selected_lines() {
        // HEAD: "a\nb" (no newline); working copy: "a\nb\nc" (no newline).
        let raw = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n a\n-b\n\\ No newline at end of file\n+b\n+c\n\\ No newline at end of file\n";
        let diff = text_diff(raw);
        // Lines: 0 @@, 1 " a", 2 "-b", 3 "+b", 4 "+c". Stage only "+c".
        let selection = DiffSelection::from_initial_selection(DiffSelectionType::None)
            .with_selectable_lines(diff.selectable_lines())
            .with_line_selection(4, true);
        let file = WorkingDirectoryFileChange::new("f", AppFileStatus::plain(AppFileStatusKind::Modified, None), selection);
        let patch = format_patch(&file, &diff).unwrap();
        assert_eq!(patch, "--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n a\n-b\n\\ No newline at end of file\n+b\n+c\n\\ No newline at end of file\n");
    }

    #[test]
    fn header_quotes_names_that_would_break_the_patch() {
        assert_eq!(format_patch_header(Some("a b.txt"), Some("a b.txt")), "--- a/a b.txt\n+++ b/a b.txt\n");
        assert_eq!(
            format_patch_header(Some("x\n+++ b/evil"), Some("q\"\\\t")),
            "--- \"a/x\\n+++ b/evil\"\n+++ \"b/q\\\"\\\\\\t\"\n"
        );
    }

    #[test]
    fn discard_patch_reverses_selected_lines() {
        let diff = text_diff(RAW);
        let selection = DiffSelection::from_initial_selection(DiffSelectionType::None)
            .with_selectable_lines(diff.selectable_lines())
            .with_line_selection(3, true); // select "+B"
        let patch = format_patch_to_discard_changes("f", &diff, &selection).unwrap();
        assert_eq!(patch, "--- a/f\n+++ b/f\n@@ -1,3 +1,2 @@\n a\n-B\n c\n");
    }
}
