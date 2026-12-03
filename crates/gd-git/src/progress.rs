//! Port of `lib/progress/git.ts` and friends: turn git's `--progress`
//! output into a single overall progress value.

use gd_models::Progress;
use regex::Regex;
use std::sync::LazyLock;

/// A callback receiving progress updates.
pub type ProgressSink = dyn Fn(Progress) + Send + Sync;

/// A parsed git progress line such as
/// `Receiving objects:  45% (450/1000), 1.2 MiB | 2.0 MiB/s`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitProgressLine {
    pub title: String,
    pub percent: u32,
    pub done: Option<u64>,
    pub total: Option<u64>,
}

static PROGRESS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?):\s+(\d{1,3})%\s*(?:\((\d+)/(\d+)\))?").unwrap());

pub fn parse_progress_line(line: &str) -> Option<GitProgressLine> {
    let m = PROGRESS_RE.captures(line.trim())?;
    Some(GitProgressLine {
        title: m[1].trim().to_string(),
        percent: m[2].parse().ok()?,
        done: m.get(3).and_then(|s| s.as_str().parse().ok()),
        total: m.get(4).and_then(|s| s.as_str().parse().ok()),
    })
}

/// A weighted step of a git operation.
#[derive(Debug, Clone, Copy)]
pub struct ProgressStep {
    pub title: &'static str,
    pub weight: f32,
}

pub const CLONE_STEPS: &[ProgressStep] = &[
    ProgressStep { title: "remote: Compressing objects", weight: 0.1 },
    ProgressStep { title: "Receiving objects", weight: 0.6 },
    ProgressStep { title: "Resolving deltas", weight: 0.1 },
    ProgressStep { title: "Updating files", weight: 0.2 },
];

pub const FETCH_STEPS: &[ProgressStep] = &[
    ProgressStep { title: "remote: Compressing objects", weight: 0.1 },
    ProgressStep { title: "Receiving objects", weight: 0.7 },
    ProgressStep { title: "Resolving deltas", weight: 0.2 },
];

pub const PUSH_STEPS: &[ProgressStep] = &[
    ProgressStep { title: "Compressing objects", weight: 0.2 },
    ProgressStep { title: "Writing objects", weight: 0.7 },
    ProgressStep { title: "remote: Resolving deltas", weight: 0.1 },
];

pub const CHECKOUT_STEPS: &[ProgressStep] = &[ProgressStep { title: "Updating files", weight: 1.0 }];

/// Older git calls the checkout phase "Checking out files"; newer git
/// "Updating files". Both map to the "Updating files" step.
fn step_title(title: &str) -> &str {
    if title.starts_with("Checking out files") {
        "Updating files"
    } else {
        title
    }
}

/// Accumulates weighted progress across the steps of an operation.
pub struct GitProgressParser {
    steps: &'static [ProgressStep],
    last_step: usize,
    last_percent: u32,
}

impl GitProgressParser {
    pub fn new(steps: &'static [ProgressStep]) -> Self {
        Self {
            steps,
            last_step: 0,
            last_percent: 0,
        }
    }

    /// Feed a stderr line; returns the overall progress (0..1) if the line
    /// belongs to one of the known steps.
    pub fn parse(&mut self, line: &str) -> Option<f32> {
        let p = parse_progress_line(line)?;
        let title = step_title(&p.title);
        let idx = self.steps.iter().position(|s| title.starts_with(s.title))?;
        if idx < self.last_step {
            return None;
        }
        self.last_step = idx;
        self.last_percent = p.percent;
        let mut value = 0.0;
        for (i, step) in self.steps.iter().enumerate() {
            if i < idx {
                value += step.weight;
            } else if i == idx {
                value += step.weight * (p.percent as f32 / 100.0);
            }
        }
        Some(value.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines() {
        let p = parse_progress_line("Receiving objects:  45% (450/1000), 1.2 MiB | 2.0 MiB/s").unwrap();
        assert_eq!(p.title, "Receiving objects");
        assert_eq!(p.percent, 45);
        assert_eq!(p.total, Some(1000));
    }

    #[test]
    fn weights_steps() {
        let mut parser = GitProgressParser::new(FETCH_STEPS);
        assert_eq!(parser.parse("remote: Compressing objects: 100% (10/10), done."), Some(0.1));
        let v = parser.parse("Receiving objects:  50% (5/10)").unwrap();
        assert!((v - 0.45).abs() < 1e-6);
        assert_eq!(parser.parse("garbage"), None);
    }

    #[test]
    fn checkout_phase_counts_under_both_names() {
        let mut clone = GitProgressParser::new(CLONE_STEPS);
        let v = clone.parse("Updating files:  50% (5/10)").unwrap();
        assert!((v - 0.9).abs() < 1e-6);
        let mut checkout = GitProgressParser::new(CHECKOUT_STEPS);
        assert_eq!(checkout.parse("Updating files:  10% (1/10)"), Some(0.1));
        let mut old = GitProgressParser::new(CHECKOUT_STEPS);
        assert_eq!(old.parse("Checking out files:  50% (5/10)"), Some(0.5));
    }
}
