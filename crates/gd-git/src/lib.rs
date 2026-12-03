//! The git layer of git-desktop-rs: a port of GitHub Desktop's
//! `app/src/lib/git/*` plus the status/diff parsers and patch formatter.
//!
//! Every operation shells out to the `git` executable (like Desktop does via
//! dugite), so user configuration such as hooks, credential helpers, LFS and
//! commit signing keeps working.

pub mod askpass;
pub mod config;
pub mod core;
pub mod diff;
pub mod error;
pub mod log;
pub mod misc;
pub mod multi;
pub mod network;
pub mod patch;
pub mod progress;
pub mod refs;
pub mod repo;
pub mod stage;
pub mod stash;
pub mod status;
pub mod submodule;

pub use crate::core::{git, git_with, CancelToken, Credentials, Error, GitOptions, GitOutput, Result};
pub use crate::error::GitError;
pub use crate::repo::{get_repository_type, Repo, RepositoryType};
