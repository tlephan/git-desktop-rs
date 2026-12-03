//! Domain models shared by every crate of git-desktop-rs.
//!
//! This crate is a port of `app/src/models` from GitHub Desktop. The models are
//! plain data with a handful of helper methods, so that the git layer, the
//! stores and the UI can all speak the same language.
//!
//! GitHub.com / GitHub Enterprise specific models (accounts, API repositories,
//! pull requests, check runs) are intentionally out of scope.

pub mod branch;
pub mod commit;
pub mod diff;
pub mod multi_commit;
pub mod preferences;
pub mod progress;
pub mod remote;
pub mod repository;
pub mod stash;
pub mod status;
pub mod tip;

pub use branch::*;
pub use commit::*;
pub use diff::*;
pub use multi_commit::*;
pub use preferences::*;
pub use progress::*;
pub use remote::*;
pub use repository::*;
pub use stash::*;
pub use status::*;
pub use tip::*;

/// Compare two filesystem paths the way the OS does: separators and trailing
/// slashes are ignored, and on Windows the comparison is case-insensitive.
pub fn paths_equal(a: &std::path::Path, b: &std::path::Path) -> bool {
    fn norm(p: &std::path::Path) -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    }
    norm(a) == norm(b)
}
