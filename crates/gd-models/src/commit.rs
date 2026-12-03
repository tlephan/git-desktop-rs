//! Port of `app/src/models/commit.ts`, `commit-identity.ts`, `git-author.ts`
//! and the trailer helpers from `lib/git/interpret-trailers.ts`.

use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use regex::Regex;
use std::sync::LazyLock;

pub fn shorten_sha(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// A git identity with a timestamp, e.g. an author or committer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitIdentity {
    pub name: String,
    pub email: String,
    /// Seconds since the Unix epoch.
    pub timestamp: i64,
    /// Offset from UTC in minutes (positive east of UTC).
    pub tz_offset_minutes: i32,
}

static IDENTITY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*?) <(.*?)> (\d+) ([+-])?(\d{2})(\d{2})").unwrap());

impl CommitIdentity {
    /// Parse a `GIT_AUTHOR_IDENT`-style string: `name <email> 1234567890 +0200`.
    pub fn parse(identity: &str) -> Option<Self> {
        let m = IDENTITY_RE.captures(identity)?;
        let name = m.get(1)?.as_str().to_string();
        let email = m.get(2)?.as_str().to_string();
        let timestamp: i64 = m.get(3)?.as_str().parse().ok()?;
        let sign = if m.get(4).map(|s| s.as_str()) == Some("-") {
            -1
        } else {
            1
        };
        let hh: i32 = m.get(5)?.as_str().parse().ok()?;
        let mm: i32 = m.get(6)?.as_str().parse().ok()?;
        Some(Self {
            name,
            email,
            timestamp,
            tz_offset_minutes: sign * (hh * 60 + mm),
        })
    }

    pub fn date_utc(&self) -> DateTime<Utc> {
        Utc.timestamp_opt(self.timestamp, 0)
            .single()
            .unwrap_or_else(Utc::now)
    }

    pub fn date_with_offset(&self) -> DateTime<FixedOffset> {
        let offset = FixedOffset::east_opt(self.tz_offset_minutes * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
        self.date_utc().with_timezone(&offset)
    }
}

impl std::fmt::Display for CommitIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} <{}>", self.name, self.email)
    }
}

/// A git author (name + email), as used in co-author trailers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GitAuthor {
    pub name: String,
    pub email: String,
}

static AUTHOR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)\s+<(.+?)>$").unwrap());

impl GitAuthor {
    pub fn parse(value: &str) -> Option<Self> {
        let m = AUTHOR_RE.captures(value.trim())?;
        Some(Self {
            name: m[1].to_string(),
            email: m[2].to_string(),
        })
    }
}

impl std::fmt::Display for GitAuthor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} <{}>", self.name, self.email)
    }
}

/// A commit message trailer, e.g. `Co-authored-by: Name <email>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Trailer {
    pub token: String,
    pub value: String,
}

impl Trailer {
    pub fn is_co_authored_by(&self) -> bool {
        self.token.eq_ignore_ascii_case("co-authored-by")
    }
}

/// Parse trailers produced by `%(trailers:unfold,only)`.
pub fn parse_raw_unfolded_trailers(trailers: &str, separators: &str) -> Vec<Trailer> {
    trailers
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            let idx = line.find(|c| separators.contains(c))?;
            let token = line[..idx].trim().to_string();
            let value = line[idx + 1..].trim().to_string();
            if token.is_empty() {
                None
            } else {
                Some(Trailer { token, value })
            }
        })
        .collect()
}

/// A summary/description pair representing a commit message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CommitMessage {
    pub summary: String,
    pub description: Option<String>,
}

/// Context for creating a commit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitContext {
    pub summary: String,
    pub description: Option<String>,
    pub amend: bool,
    pub trailers: Vec<Trailer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommitOneLine {
    pub sha: String,
    pub summary: String,
}

/// A git commit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Commit {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub body: String,
    pub author: CommitIdentity,
    pub committer: CommitIdentity,
    pub parent_shas: Vec<String>,
    pub trailers: Vec<Trailer>,
    pub tags: Vec<String>,
    pub co_authors: Vec<GitAuthor>,
    pub body_no_co_authors: String,
    pub authored_by_committer: bool,
    pub is_merge_commit: bool,
}

impl Commit {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sha: String,
        short_sha: String,
        summary: String,
        body: String,
        author: CommitIdentity,
        committer: CommitIdentity,
        parent_shas: Vec<String>,
        trailers: Vec<Trailer>,
        tags: Vec<String>,
    ) -> Self {
        let co_authors = trailers
            .iter()
            .filter(|t| t.is_co_authored_by())
            .filter_map(|t| GitAuthor::parse(&t.value))
            .collect();
        let mut body_no_co_authors = body.clone();
        for t in trailers.iter().filter(|t| t.is_co_authored_by()) {
            body_no_co_authors = body_no_co_authors.replacen(&format!("{}: {}", t.token, t.value), "", 1);
        }
        let body_no_co_authors = body_no_co_authors.trim_end().to_string();
        let authored_by_committer = author.name == committer.name && author.email == committer.email;
        let is_merge_commit = parent_shas.len() > 1;
        Self {
            sha,
            short_sha,
            summary,
            body,
            author,
            committer,
            parent_shas,
            trailers,
            tags,
            co_authors,
            body_no_co_authors,
            authored_by_committer,
            is_merge_commit,
        }
    }

    pub fn one_line(&self) -> CommitOneLine {
        CommitOneLine {
            sha: self.sha.clone(),
            summary: self.summary.clone(),
        }
    }
}

/// Port of `lib/format-commit-message.ts`: join summary, description and
/// trailers into a commit message.
pub fn format_commit_message(context: &CommitContext) -> String {
    let mut message = context.summary.trim().to_string();
    if let Some(desc) = &context.description {
        let desc = desc.trim_end();
        if !desc.is_empty() {
            message.push_str("\n\n");
            message.push_str(desc);
        }
    }
    if !context.trailers.is_empty() {
        message.push_str("\n\n");
        let lines: Vec<String> = context
            .trailers
            .iter()
            .map(|t| format!("{}: {}", t.token, t.value))
            .collect();
        message.push_str(&lines.join("\n"));
    }
    message.push('\n');
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_identity() {
        let id = CommitIdentity::parse("Jane Doe <jane@example.com> 1700000000 -0130").unwrap();
        assert_eq!(id.name, "Jane Doe");
        assert_eq!(id.email, "jane@example.com");
        assert_eq!(id.timestamp, 1_700_000_000);
        assert_eq!(id.tz_offset_minutes, -90);
    }

    #[test]
    fn extracts_co_authors() {
        let author = CommitIdentity::parse("A <a@x> 1 +0000").unwrap();
        let trailers = parse_raw_unfolded_trailers("Co-authored-by: Bob <bob@x>\nSigned-off-by: A <a@x>", ":");
        let c = Commit::new(
            "abc".into(),
            "abc".into(),
            "s".into(),
            "body\n\nCo-authored-by: Bob <bob@x>".into(),
            author.clone(),
            author,
            vec![],
            trailers,
            vec![],
        );
        assert_eq!(c.co_authors.len(), 1);
        assert_eq!(c.co_authors[0].name, "Bob");
        assert_eq!(c.body_no_co_authors, "body");
    }

    #[test]
    fn formats_message() {
        let ctx = CommitContext {
            summary: "Fix bug".into(),
            description: Some("Details".into()),
            amend: false,
            trailers: vec![Trailer {
                token: "Co-authored-by".into(),
                value: "Bob <bob@x>".into(),
            }],
        };
        assert_eq!(
            format_commit_message(&ctx),
            "Fix bug\n\nDetails\n\nCo-authored-by: Bob <bob@x>\n"
        );
    }
}
