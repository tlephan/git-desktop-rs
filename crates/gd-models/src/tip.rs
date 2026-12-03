//! Port of `app/src/models/tip.ts`.

use crate::branch::Branch;

/// What HEAD currently points at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Tip {
    #[default]
    Unknown,
    /// HEAD points at a branch with no commits yet.
    Unborn { ref_name: String },
    /// HEAD points directly at a commit.
    Detached { current_sha: String },
    /// HEAD points at a valid branch.
    Valid { branch: Branch },
}

impl Tip {
    pub fn branch(&self) -> Option<&Branch> {
        match self {
            Tip::Valid { branch } => Some(branch),
            _ => None,
        }
    }

    pub fn sha(&self) -> Option<&str> {
        match self {
            Tip::Valid { branch } => Some(&branch.tip_sha),
            Tip::Detached { current_sha } => Some(current_sha),
            _ => None,
        }
    }

    /// The name shown in the branch toolbar button.
    pub fn display_name(&self) -> String {
        match self {
            Tip::Unknown => "Unknown".into(),
            Tip::Unborn { ref_name } => ref_name.clone(),
            Tip::Detached { current_sha } => {
                format!("{} (detached)", &current_sha[..current_sha.len().min(7)])
            }
            Tip::Valid { branch } => branch.name.clone(),
        }
    }
}
