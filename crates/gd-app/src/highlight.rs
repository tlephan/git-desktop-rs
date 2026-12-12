//! Syntax highlighting of diff lines. Port of
//! `app/src/lib/highlighter` (Desktop runs CodeMirror modes in a worker; we
//! use syntect and cache results per diff).

use egui::Color32;
use gd_models::{DiffLineType, TextDiff};
use std::collections::HashMap;
use std::sync::Arc;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;

/// Highlighted segments of one line: (color, text).
pub type Segments = Vec<(Color32, String)>;

/// Highlight results for each line index of a diff (`None` = plain).
pub type DiffHighlights = Arc<Vec<Option<Segments>>>;

/// Don't highlight huge diffs; it isn't worth the time.
const MAX_HIGHLIGHT_LINES: usize = 20_000;
/// Syntect runs on the UI thread; a single very long line (minified code in
/// a "large" diff shown anyway) can take seconds, so such diffs stay plain.
const MAX_HIGHLIGHT_LINE_LEN: usize = 2_000;

/// Syntect's syntax and theme sets take a noticeable time to deserialize, so
/// they load on a background thread at startup (see [`Highlighter::new`])
/// instead of delaying the first frame; the first diff waits only if it
/// arrives before they are ready.
struct Assets {
    syntaxes: SyntaxSet,
    light: Theme,
    dark: Theme,
}

static ASSETS: std::sync::OnceLock<Assets> = std::sync::OnceLock::new();

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let mut themes = ThemeSet::load_defaults();
        let light = themes.themes.remove("InspiredGitHub").unwrap_or_default();
        let dark = themes.themes.remove("base16-ocean.dark").unwrap_or_default();
        Assets { syntaxes, light, dark }
    })
}

pub struct Highlighter {
    /// `None` records that a diff isn't highlighted (plain text, unknown
    /// syntax, too large), so that isn't re-decided every frame.
    cache: HashMap<(String, bool), Option<DiffHighlights>>,
    /// Same results by (path, diff text) hash: a reload with unchanged
    /// content (every status refresh gives the diff a new key) reuses them
    /// instead of re-running syntect on the UI thread.
    by_content: HashMap<(u64, bool), DiffHighlights>,
}

fn content_hash(path: &str, diff: &TextDiff) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    diff.text.hash(&mut h);
    h.finish()
}

impl Highlighter {
    pub fn new() -> Self {
        std::thread::Builder::new().name("syntect-load".into()).spawn(|| {
            assets();
        }).ok();
        Self {
            cache: HashMap::new(),
            by_content: HashMap::new(),
        }
    }

    /// Highlights for `diff` of `path`. `key` identifies the diff content.
    pub fn highlight(&mut self, key: &str, path: &str, diff: &TextDiff, dark: bool) -> Option<DiffHighlights> {
        if let Some(h) = self.cache.get(&(key.to_string(), dark)) {
            return h.clone();
        }
        if self.cache.len() > 64 {
            self.cache.clear();
        }
        let result = self.compute(path, diff, dark);
        self.cache.insert((key.to_string(), dark), result.clone());
        result
    }

    fn compute(&mut self, path: &str, diff: &TextDiff, dark: bool) -> Option<DiffHighlights> {
        let too_large = diff.hunks.iter().map(|h| h.lines.len()).sum::<usize>() > MAX_HIGHLIGHT_LINES
            || diff.hunks.iter().any(|h| h.lines.iter().any(|l| l.text.len() > MAX_HIGHLIGHT_LINE_LEN));
        if too_large {
            return None;
        }
        let content = (content_hash(path, diff), dark);
        if let Some(h) = self.by_content.get(&content).cloned() {
            return Some(h);
        }
        let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
        let file_name = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("");
        let syntaxes = &assets().syntaxes;
        let syntax = syntaxes
            .find_syntax_by_extension(ext)
            .or_else(|| syntaxes.find_syntax_by_extension(file_name))
            .or_else(|| match ext {
                "ts" | "tsx" | "mjs" | "cjs" | "jsx" => syntaxes.find_syntax_by_extension("js"),
                "toml" | "cfg" | "conf" | "ini" => syntaxes.find_syntax_by_extension("ini").or_else(|| syntaxes.find_syntax_by_name("YAML")),
                "kt" | "kts" => syntaxes.find_syntax_by_extension("java"),
                "vue" | "svelte" => syntaxes.find_syntax_by_extension("html"),
                "scss" | "less" => syntaxes.find_syntax_by_extension("css"),
                _ => None,
            })?;
        if syntax.name == "Plain Text" {
            return None;
        }
        let theme = if dark { &assets().dark } else { &assets().light };
        // Two passes over the diff: one for the old side (context + deleted
        // lines), one for the new side (context + added lines), so each
        // side's lexer state follows a coherent file.
        let mut old = HighlightLines::new(syntax, theme);
        let mut new = HighlightLines::new(syntax, theme);
        let mut out: Vec<Option<Segments>> = Vec::with_capacity(diff.line_count());
        for hunk in &diff.hunks {
            for line in &hunk.lines {
                let content = format!("{}\n", line.content());
                let seg = match line.line_type {
                    DiffLineType::Hunk => None,
                    DiffLineType::Context => {
                        let _ = old.highlight_line(&content, &assets().syntaxes);
                        new.highlight_line(&content, &assets().syntaxes).ok().map(to_segments)
                    }
                    DiffLineType::Add => new.highlight_line(&content, &assets().syntaxes).ok().map(to_segments),
                    DiffLineType::Delete => old.highlight_line(&content, &assets().syntaxes).ok().map(to_segments),
                };
                out.push(seg);
            }
        }
        let result: DiffHighlights = Arc::new(out);
        if self.by_content.len() > 64 {
            self.by_content.clear();
        }
        self.by_content.insert(content, result.clone());
        Some(result)
    }
}

fn to_segments(ranges: Vec<(syntect::highlighting::Style, &str)>) -> Segments {
    ranges
        .into_iter()
        .map(|(style, text)| {
            let c = style.foreground;
            (Color32::from_rgb(c.r, c.g, c.b), text.trim_end_matches(['\n', '\r']).to_string())
        })
        .filter(|(_, t)| !t.is_empty())
        .collect()
}
