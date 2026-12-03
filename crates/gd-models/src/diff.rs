//! Port of `app/src/models/diff/*`.

use crate::status::SubmoduleStatus;
use std::collections::BTreeSet;

/// Diffs larger than this are not rendered at all.
pub const MAXIMUM_DIFF_STRING_SIZE: usize = 268_435_441;

/// Diffs with more characters than this are shown as "large" and require the
/// user to opt in to rendering them.
pub const MAX_REASONABLE_DIFF_SIZE: usize = 3_000_000 / 2;

/// Diffs with more lines than this are considered "large".
pub const MAX_DIFF_LINES: usize = 500_000 / 2;

/// The number of lines expanded per click when expanding a hunk.
pub const DEFAULT_DIFF_EXPANSION_STEP: usize = 20;

// ---------------------------------------------------------------------------
// Diff lines and hunks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffLineType {
    Context,
    Add,
    Delete,
    Hunk,
}

/// A single line in a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// The raw text, including the leading `+`, `-` or ` ` prefix.
    pub text: String,
    pub line_type: DiffLineType,
    /// Line number in the original diff patch (before expanding it), or
    /// `None` if it was added as part of a diff expansion action.
    pub original_line_number: Option<usize>,
    pub old_line_number: Option<usize>,
    pub new_line_number: Option<usize>,
    pub no_trailing_newline: bool,
}

impl DiffLine {
    pub fn new(
        text: impl Into<String>,
        line_type: DiffLineType,
        original_line_number: Option<usize>,
        old_line_number: Option<usize>,
        new_line_number: Option<usize>,
    ) -> Self {
        Self {
            text: text.into(),
            line_type,
            original_line_number,
            old_line_number,
            new_line_number,
            no_trailing_newline: false,
        }
    }

    pub fn is_includeable_line(&self) -> bool {
        matches!(self.line_type, DiffLineType::Add | DiffLineType::Delete)
    }

    /// The line content without the diff prefix.
    pub fn content(&self) -> &str {
        if self.line_type == DiffLineType::Hunk {
            &self.text
        } else {
            self.text.get(1..).unwrap_or("")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffHunkExpansionType {
    /// The hunk header cannot be expanded at all.
    None,
    /// The hunk header can be expanded up exclusively.
    Up,
    /// The hunk header can be expanded down exclusively.
    Down,
    /// The hunk header can be expanded both up and down.
    Both,
    /// The gap to the previous hunk is short enough that it's expanded all at once.
    Short,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DiffHunkHeader {
    pub old_start_line: usize,
    pub old_line_count: usize,
    pub new_start_line: usize,
    pub new_line_count: usize,
}

impl DiffHunkHeader {
    pub fn to_diff_line_representation(&self) -> String {
        format!(
            "@@ -{},{} +{},{} @@",
            self.old_start_line, self.old_line_count, self.new_start_line, self.new_line_count
        )
    }
}

/// A hunk is a contiguous section of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: DiffHunkHeader,
    /// All lines of the hunk, starting with the `@@` header line.
    pub lines: Vec<DiffLine>,
    /// Index (in the whole unified diff) of the first line of this hunk.
    pub unified_diff_start: usize,
    /// Index (in the whole unified diff) of the last line of this hunk.
    pub unified_diff_end: usize,
    pub expansion_type: DiffHunkExpansionType,
}

/// Computes how a hunk header can be expanded. Port of
/// `getHunkHeaderExpansionType` from `ui/diff/text-diff-expansion.ts`.
pub fn hunk_header_expansion_type(
    hunk_index: usize,
    header: &DiffHunkHeader,
    previous: Option<&DiffHunk>,
) -> DiffHunkExpansionType {
    let distance_to_previous = previous.map(|p| {
        header.old_start_line as i64
            - p.header.old_start_line as i64
            - p.header.old_line_count as i64
    });

    if hunk_index == 0 {
        if header.old_start_line > 1 && header.new_start_line > 1 {
            DiffHunkExpansionType::Up
        } else {
            DiffHunkExpansionType::None
        }
    } else if distance_to_previous
        .map(|d| d <= DEFAULT_DIFF_EXPANSION_STEP as i64)
        .unwrap_or(false)
    {
        DiffHunkExpansionType::Short
    } else {
        DiffHunkExpansionType::Both
    }
}

/// The parsed output of a unified diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawDiff {
    /// The plain text diff header (`diff --git ...`, `index ...`, `---`, `+++`).
    pub header: String,
    /// The diff contents (everything after the header), without
    /// "no newline at end of file" markers.
    pub contents: String,
    pub hunks: Vec<DiffHunk>,
    pub is_binary: bool,
    pub max_line_number: usize,
    pub has_hidden_bidi_chars: bool,
}

pub fn largest_line_number(hunks: &[DiffHunk]) -> usize {
    for hunk in hunks.iter().rev() {
        for line in hunk.lines.iter().rev() {
            if line.line_type == DiffLineType::Hunk {
                continue;
            }
            let n = line.new_line_number.unwrap_or(0);
            let o = line.old_line_number.unwrap_or(0);
            return n.max(o);
        }
    }
    0
}

// ---------------------------------------------------------------------------
// Rendered diff kinds
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Cr,
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "CR" => Some(Self::Cr),
            "LF" => Some(Self::Lf),
            "CRLF" => Some(Self::CrLf),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cr => "CR",
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEndingsChange {
    pub from: LineEnding,
    pub to: LineEnding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDiff {
    pub text: String,
    pub hunks: Vec<DiffHunk>,
    pub line_endings_change: Option<LineEndingsChange>,
    pub max_line_number: usize,
    pub has_hidden_bidi_chars: bool,
}

impl TextDiff {
    /// Total number of rows in the unified rendering of this diff.
    pub fn line_count(&self) -> usize {
        self.hunks.iter().map(|h| h.lines.len()).sum()
    }

    /// Indices (in the unified diff) of every line that can be included in a
    /// partial commit.
    pub fn selectable_lines(&self) -> BTreeSet<usize> {
        let mut set = BTreeSet::new();
        for hunk in &self.hunks {
            for (i, line) in hunk.lines.iter().enumerate() {
                if line.is_includeable_line() {
                    set.insert(hunk.unified_diff_start + i);
                }
            }
        }
        set
    }

    /// Find the hunk containing the given unified-diff line index.
    pub fn hunk_for_line(&self, index: usize) -> Option<&DiffHunk> {
        self.hunks
            .iter()
            .find(|h| index >= h.unified_diff_start && index <= h.unified_diff_end)
    }

    /// Get a line by its unified-diff index.
    pub fn line_at(&self, index: usize) -> Option<&DiffLine> {
        let hunk = self.hunk_for_line(index)?;
        hunk.lines.get(index - hunk.unified_diff_start)
    }
}

/// An image blob, ready for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffImage {
    pub contents: std::sync::Arc<Vec<u8>>,
    pub media_type: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleDiff {
    pub full_path: String,
    pub path: String,
    pub url: Option<String>,
    pub status: SubmoduleStatus,
    pub old_sha: Option<String>,
    pub new_sha: Option<String>,
}

/// The union of diff types that can be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diff {
    Text(TextDiff),
    Image {
        previous: Option<DiffImage>,
        current: Option<DiffImage>,
    },
    Binary,
    Submodule(SubmoduleDiff),
    LargeText(TextDiff),
    Unrenderable,
}

impl Diff {
    pub fn as_text(&self) -> Option<&TextDiff> {
        match self {
            Diff::Text(t) | Diff::LargeText(t) => Some(t),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Diff selection (which lines of a file are included in the next commit)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffSelectionType {
    All,
    Partial,
    None,
}

fn type_matches_selection(t: DiffSelectionType, selected: bool) -> bool {
    match t {
        DiffSelectionType::All => selected,
        DiffSelectionType::None => !selected,
        DiffSelectionType::Partial => false,
    }
}

/// Encapsulates the selection of changes to a modified file in the working
/// directory. Uses significantly less memory than tracking every line by
/// storing only the lines that diverge from a default selection state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSelection {
    /// Either `All` or `None`.
    default_selection_type: DiffSelectionType,
    diverging_lines: Option<BTreeSet<usize>>,
    selectable_lines: Option<BTreeSet<usize>>,
}

impl Default for DiffSelection {
    fn default() -> Self {
        Self::from_initial_selection(DiffSelectionType::All)
    }
}

impl DiffSelection {
    /// `initial` must be `All` or `None`.
    pub fn from_initial_selection(initial: DiffSelectionType) -> Self {
        assert!(
            initial != DiffSelectionType::Partial,
            "Can only instantiate a DiffSelection with All or None as the initial selection"
        );
        Self {
            default_selection_type: initial,
            diverging_lines: None,
            selectable_lines: None,
        }
    }

    pub fn selection_type(&self) -> DiffSelectionType {
        let diverging = match &self.diverging_lines {
            None => return self.default_selection_type,
            Some(d) if d.is_empty() => return self.default_selection_type,
            Some(d) => d,
        };

        if let Some(selectable) = &self.selectable_lines {
            if selectable.len() == diverging.len() && selectable.iter().all(|i| diverging.contains(i))
            {
                return if self.default_selection_type == DiffSelectionType::All {
                    DiffSelectionType::None
                } else {
                    DiffSelectionType::All
                };
            }
        }

        DiffSelectionType::Partial
    }

    pub fn is_selected(&self, line_index: usize) -> bool {
        let divergent = self
            .diverging_lines
            .as_ref()
            .map(|d| d.contains(&line_index))
            .unwrap_or(false);
        match self.default_selection_type {
            DiffSelectionType::All => !divergent,
            _ => divergent,
        }
    }

    pub fn is_range_selected(&self, from: usize, length: usize) -> DiffSelectionType {
        if length == 0 {
            return DiffSelectionType::None;
        }
        let computed = self.selection_type();
        if computed != DiffSelectionType::Partial {
            return computed;
        }
        if length == 1 {
            return if self.is_selected(from) {
                DiffSelectionType::All
            } else {
                DiffSelectionType::None
            };
        }
        let mut found_selected = false;
        let mut found_deselected = false;
        // Only selectable lines count: a hunk range includes its `@@` header
        // and context lines, which would otherwise always read as "not
        // selected" (default None) or "selected" (default All) and make a
        // fully (de)selected hunk look Partial, so its toggle never flips.
        for i in (from..from + length).filter(|&i| self.is_selectable(i)) {
            if self.is_selected(i) {
                found_selected = true;
            } else {
                found_deselected = true;
            }
            if found_selected && found_deselected {
                return DiffSelectionType::Partial;
            }
        }
        if found_selected {
            DiffSelectionType::All
        } else {
            DiffSelectionType::None
        }
    }

    pub fn is_selectable(&self, line_index: usize) -> bool {
        self.selectable_lines
            .as_ref()
            .map(|s| s.contains(&line_index))
            .unwrap_or(true)
    }

    pub fn with_line_selection(&self, line_index: usize, selected: bool) -> Self {
        self.with_range_selection(line_index, 1, selected)
    }

    /// Lower inclusive, upper exclusive.
    pub fn with_range_selection(&self, from: usize, length: usize, selected: bool) -> Self {
        let computed = self.selection_type();
        let to = from + length;

        if type_matches_selection(computed, selected) {
            return self.clone();
        }

        if computed == DiffSelectionType::Partial {
            let mut diverging = self.diverging_lines.clone().unwrap_or_default();
            if type_matches_selection(self.default_selection_type, selected) {
                for i in from..to {
                    diverging.remove(&i);
                }
            } else {
                for i in from..to {
                    if self.is_selectable(i) {
                        diverging.insert(i);
                    }
                }
            }
            Self {
                default_selection_type: self.default_selection_type,
                diverging_lines: if diverging.is_empty() {
                    None
                } else {
                    Some(diverging)
                },
                selectable_lines: self.selectable_lines.clone(),
            }
        } else {
            let mut diverging = BTreeSet::new();
            for i in from..to {
                if self.is_selectable(i) {
                    diverging.insert(i);
                }
            }
            Self {
                default_selection_type: computed,
                diverging_lines: Some(diverging),
                selectable_lines: self.selectable_lines.clone(),
            }
        }
    }

    pub fn with_toggle_line_selection(&self, line_index: usize) -> Self {
        self.with_line_selection(line_index, !self.is_selected(line_index))
    }

    pub fn with_select_all(&self) -> Self {
        Self {
            default_selection_type: DiffSelectionType::All,
            diverging_lines: None,
            selectable_lines: self.selectable_lines.clone(),
        }
    }

    pub fn with_select_none(&self) -> Self {
        Self {
            default_selection_type: DiffSelectionType::None,
            diverging_lines: None,
            selectable_lines: self.selectable_lines.clone(),
        }
    }

    pub fn with_selectable_lines(&self, selectable: BTreeSet<usize>) -> Self {
        let diverging = self
            .diverging_lines
            .as_ref()
            .map(|d| d.iter().copied().filter(|x| selectable.contains(x)).collect());
        Self {
            default_selection_type: self.default_selection_type,
            diverging_lines: diverging,
            selectable_lines: Some(selectable),
        }
    }

    pub fn has_selectable_lines(&self) -> bool {
        self.selectable_lines.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selectable(lines: &[usize]) -> BTreeSet<usize> {
        lines.iter().copied().collect()
    }

    #[test]
    fn toggling_all_lines_off_becomes_none() {
        let sel = DiffSelection::from_initial_selection(DiffSelectionType::All)
            .with_selectable_lines(selectable(&[1, 2, 3]));
        let sel = sel.with_line_selection(1, false);
        assert_eq!(sel.selection_type(), DiffSelectionType::Partial);
        let sel = sel.with_range_selection(2, 2, false);
        assert_eq!(sel.selection_type(), DiffSelectionType::None);
        assert!(!sel.is_selected(2));
    }

    #[test]
    fn range_selection_reports_partial() {
        let sel = DiffSelection::from_initial_selection(DiffSelectionType::None)
            .with_selectable_lines(selectable(&[1, 2, 3, 4]))
            .with_line_selection(2, true);
        assert_eq!(sel.is_range_selected(1, 3), DiffSelectionType::Partial);
        assert_eq!(sel.is_range_selected(2, 1), DiffSelectionType::All);
        assert_eq!(sel.is_range_selected(3, 2), DiffSelectionType::None);
    }

    #[test]
    fn hunk_range_ignores_header_and_context_lines() {
        // Hunk: line 0 = `@@` header, 1 = context, 2-3 = changes.
        let base = DiffSelection::from_initial_selection(DiffSelectionType::None).with_selectable_lines(selectable(&[2, 3, 6, 7]));
        let sel = base.with_range_selection(0, 4, true);
        assert_eq!(sel.is_range_selected(0, 4), DiffSelectionType::All);
        let sel = sel.with_range_selection(0, 4, false);
        assert_eq!(sel.is_range_selected(0, 4), DiffSelectionType::None);
        let all = DiffSelection::from_initial_selection(DiffSelectionType::All).with_selectable_lines(selectable(&[2, 3, 6, 7]));
        let sel = all.with_range_selection(0, 4, false);
        assert_eq!(sel.is_range_selected(0, 4), DiffSelectionType::None);
    }

    #[test]
    fn unselectable_lines_are_ignored() {
        let sel = DiffSelection::from_initial_selection(DiffSelectionType::None)
            .with_selectable_lines(selectable(&[2]))
            .with_range_selection(0, 5, true);
        assert_eq!(sel.selection_type(), DiffSelectionType::All);
    }
}
