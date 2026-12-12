//! Application core for git-desktop-rs: state, persistence, background
//! workers and integrations. Port of GitHub Desktop's `app/src/lib/stores`
//! and the action surface of `app/src/ui/dispatcher`.

pub mod integrations;
pub mod persist;
pub mod repo_state;
pub mod store;
pub mod templates;
pub mod updater;
pub mod watcher;
pub mod worker;

pub use repo_state::*;
pub use store::{AppStore, CloningRepository, CreateRepositoryOptions, DeferredCheckout, Notice, RetryAction, Toast, UpdateStatus};
