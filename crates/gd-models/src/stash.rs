//! Port of `app/src/models/stash-entry.ts`.

use crate::status::CommittedFileChange;

/// The marker Desktop puts in stash messages it creates.
pub const DESKTOP_STASH_ENTRY_MARKER: &str = "!!GitHub_Desktop";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StashedFileChanges {
    NotLoaded,
    Loading,
    Loaded(Vec<CommittedFileChange>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    /// The fully qualified name of the entry, e.g. `stash@{0}`.
    pub name: String,
    /// The branch name the stash was created on (Desktop entries only).
    pub branch_name: String,
    /// The SHA of the stash entry.
    pub stash_sha: String,
    /// The SHA of the tree of the stash commit.
    pub tree: String,
    /// The parent SHAs of the stash commit.
    pub parents: Vec<String>,
    /// The raw message of the stash entry.
    pub message: String,
}

/// Build the message Desktop uses when creating a stash.
pub fn create_desktop_stash_message(branch_name: &str) -> String {
    format!("{DESKTOP_STASH_ENTRY_MARKER}<{branch_name}>")
}

/// Extract the branch name from a Desktop stash message.
pub fn extract_branch_from_message(message: &str) -> Option<String> {
    let start = message.find("!!GitHub_Desktop<")? + "!!GitHub_Desktop<".len();
    let rest = &message[start..];
    let end = rest.rfind('>')?;
    if end + 1 != rest.len() {
        return None;
    }
    let name = &rest[..end];
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_message() {
        let msg = create_desktop_stash_message("feature/x");
        assert_eq!(extract_branch_from_message(&format!("On feature/x: {msg}")).as_deref(), Some("feature/x"));
        assert_eq!(extract_branch_from_message("WIP on main: abc"), None);
    }
}
