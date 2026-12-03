//! Every non-ASCII character in the UI source must exist in egui's bundled
//! fonts, otherwise it renders as a tofu box.

use std::path::Path;

fn collect(dir: &Path, out: &mut std::collections::BTreeSet<char>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
            out.extend(std::fs::read_to_string(&path).unwrap().chars().filter(|c| !c.is_ascii()));
        }
    }
}

/// Icons are SVGs (`assets/icons`), never emoji or symbol characters. Only
/// typographic punctuation may appear in UI source.
#[test]
fn ui_source_has_no_emoji_or_symbol_icons() {
    const ALLOWED: &str = "\u{2014}\u{2013}\u{2026}\u{203a}\u{b7}\u{2212}\u{d7}\u{2019}\u{201c}\u{201d}";
    let mut chars = std::collections::BTreeSet::new();
    collect(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut chars);
    let bad: String = chars.into_iter().filter(|c| !ALLOWED.contains(*c)).collect();
    assert!(bad.is_empty(), "use crate::icons (SVG) instead of these characters: {bad}");
}

#[test]
fn ui_glyphs_exist_in_default_fonts() {
    let ctx = egui::Context::default();
    // egui asserts that texture updates are consumed; a headless test drops them.
    ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
    let mut chars = std::collections::BTreeSet::new();
    collect(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut chars);
    let font = egui::FontId::proportional(14.0);
    let missing: String = chars.into_iter().filter(|c| !ctx.fonts_mut(|f| f.has_glyph(&font, *c))).collect();
    assert!(missing.is_empty(), "glyphs missing from egui's default fonts: {missing}");
}
