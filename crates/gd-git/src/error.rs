//! Port of dugite's `GitError` detection and Desktop's
//! `getDescriptionForError` from `lib/git/core.ts`.

use regex::Regex;
use std::sync::LazyLock;

/// Known git error conditions, detected by matching git's stderr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GitError {
    SSHKeyAuditUnverified,
    SSHAuthenticationFailed,
    SSHPermissionDenied,
    HTTPSAuthenticationFailed,
    RemoteDisconnection,
    HostDown,
    RebaseConflicts,
    MergeConflicts,
    HTTPSRepositoryNotFound,
    SSHRepositoryNotFound,
    PushNotFastForward,
    BranchDeletionFailed,
    DefaultBranchDeletionFailed,
    RevertConflicts,
    EmptyRebasePatch,
    NoMatchingRemoteBranch,
    NoExistingRemoteBranch,
    NothingToCommit,
    NoSubmoduleMapping,
    SubmoduleRepositoryDoesNotExist,
    InvalidSubmoduleSHA,
    LocalPermissionDenied,
    InvalidMerge,
    InvalidRebase,
    NonFastForwardMergeIntoEmptyHead,
    PatchDoesNotApply,
    BranchAlreadyExists,
    BadRevision,
    NotAGitRepository,
    CannotMergeUnrelatedHistories,
    LFSAttributeDoesNotMatch,
    BranchRenameFailed,
    PathDoesNotExist,
    InvalidObjectName,
    OutsideRepository,
    LockFileAlreadyExists,
    NoMergeToAbort,
    LocalChangesOverwritten,
    UnresolvedConflicts,
    GPGFailedToSignData,
    ConflictModifyDeletedInBranch,
    PushWithFileSizeExceedingLimit,
    HexBranchNameRejected,
    ForcePushRejected,
    InvalidRefLength,
    ProtectedBranchRequiresReview,
    ProtectedBranchForcePush,
    ProtectedBranchDeleteRejected,
    ProtectedBranchRequiredStatus,
    PushWithPrivateEmail,
    ConfigLockFileAlreadyExists,
    RemoteAlreadyExists,
    TagAlreadyExists,
    MergeWithLocalChanges,
    RebaseWithLocalChanges,
    MergeCommitNoMainlineOption,
    UnsafeDirectory,
    PathExistsButNotInRef,
    PushWithSecretDetected,
    BadConfigValue,
}

static ERROR_PATTERNS: LazyLock<Vec<(Regex, GitError)>> = LazyLock::new(|| {
    use GitError::*;
    let table: &[(&str, GitError)] = &[
        (r"ERROR: ([\s\S]+?)\n+\[EPOLICYKEYAGE\]\n+fatal: Could not read from remote repository\.", SSHKeyAuditUnverified),
        (r"fatal: Authentication failed for 'https://", HTTPSAuthenticationFailed),
        (r"fatal: Authentication failed", SSHAuthenticationFailed),
        (r"fatal: Could not read from remote repository\.", SSHPermissionDenied),
        (r"The requested URL returned error: 403", HTTPSAuthenticationFailed),
        (r"fatal: could not read Username for '.+': terminal prompts disabled", HTTPSAuthenticationFailed),
        (r"fatal: [Tt]he remote end hung up unexpectedly", RemoteDisconnection),
        (r"fatal: unable to access '(.+)': Failed to connect to (.+): Host is down", HostDown),
        (r"fatal: unable to access '(.+)': Could not resolve host: (.+)", HostDown),
        (r"Failed to merge in the changes\.", RebaseConflicts),
        (r"(Merge conflict|Automatic merge failed; fix conflicts and then commit the result\.)", MergeConflicts),
        (r"fatal: repository '(.+)' not found", HTTPSRepositoryNotFound),
        (r"ERROR: Repository not found", SSHRepositoryNotFound),
        (r"\((non-fast-forward|fetch first)\)\nerror: failed to push some refs to '.*'", PushNotFastForward),
        (r"error: unable to delete '(.+)': remote ref does not exist", BranchDeletionFailed),
        (r"\[remote rejected\] (.+) \(deletion of the current branch prohibited\)", DefaultBranchDeletionFailed),
        (r"error: could not revert .*\nhint: after resolving the conflicts, mark the corrected paths", RevertConflicts),
        (r"No changes - did you forget to use 'git add'\?", EmptyRebasePatch),
        (r"There are no candidates for (rebasing|merging) among the refs that you just fetched\.", NoMatchingRemoteBranch),
        (r"Your configuration specifies to merge with the ref '(.+)'\nfrom the remote, but no such ref was fetched\.", NoExistingRemoteBranch),
        (r"nothing to commit", NothingToCommit),
        (r"[Nn]o submodule mapping found in \.gitmodules for path '(.+)'", NoSubmoduleMapping),
        (r"fatal: repository '(.+)' does not exist\nfatal: clone of '.+' into submodule path '(.+)' failed", SubmoduleRepositoryDoesNotExist),
        (r"Fetched in submodule path '(.+)', but it did not contain (.+)\. Direct fetching of that commit failed\.", InvalidSubmoduleSHA),
        (r"fatal: could not create work tree dir '(.+)'.*: Permission denied", LocalPermissionDenied),
        (r"merge: (.+) - not something we can merge", InvalidMerge),
        (r"invalid upstream (.+)", InvalidRebase),
        (r"fatal: Non-fast-forward commit does not make sense into an empty head", NonFastForwardMergeIntoEmptyHead),
        (r"error: (.+): (patch does not apply|already exists in working directory)", PatchDoesNotApply),
        (r"fatal: [Aa] branch named '(.+)' already exists\.?", BranchAlreadyExists),
        (r"fatal: bad revision '(.*)'", BadRevision),
        (r"fatal: [Nn]ot a git repository \(or any of the parent directories\): (.*)", NotAGitRepository),
        (r"fatal: refusing to merge unrelated histories", CannotMergeUnrelatedHistories),
        (r"The .+ attribute should be .+ but is .+", LFSAttributeDoesNotMatch),
        (r"fatal: [Bb]ranch rename failed", BranchRenameFailed),
        (r"fatal: path '(.+)' does not exist .+", PathDoesNotExist),
        (r"fatal: invalid object name '(.+)'\.", InvalidObjectName),
        (r"fatal: .+: '(.+)' is outside repository", OutsideRepository),
        (r"Another git process seems to be running in this repository", LockFileAlreadyExists),
        (r"fatal: There is no merge to abort", NoMergeToAbort),
        (r"error: (?:Your local changes to the following|The following untracked working tree) files would be overwritten by (?:checkout|switch)", LocalChangesOverwritten),
        (r"You must edit all merge conflicts and then\nmark them as resolved using git add|fatal: Exiting because of an unresolved conflict", UnresolvedConflicts),
        (r"error: could not lock config file (.+): File exists", ConfigLockFileAlreadyExists),
        (r"error: remote (.+) already exists\.", RemoteAlreadyExists),
        (r"fatal: tag '(.+)' already exists", TagAlreadyExists),
        (r"error: Your local changes to the following files would be overwritten by merge:\n", MergeWithLocalChanges),
        (r"error: cannot (pull with rebase|rebase): You have unstaged changes\.", RebaseWithLocalChanges),
        (r"error: commit (.+) is a merge but no -m option was given", MergeCommitNoMainlineOption),
        (r"error: gpg failed to sign the data", GPGFailedToSignData),
        (r"CONFLICT \(modify/delete\): (.+) deleted in (.+) and modified in (.+)", ConflictModifyDeletedInBranch),
        (r"fatal: detected dubious ownership in repository at '(.+)'", UnsafeDirectory),
        (r"fatal: path '(.+)' exists on disk, but not in '(.+)'", PathExistsButNotInRef),
        (r"fatal: bad config (?:value|line)", BadConfigValue),
        // Server-side push rejections (remote hooks)
        (r"error: GH006: Protected branch update failed for (.+)\nremote: error: At least one approved review is required", ProtectedBranchRequiresReview),
        (r"error: GH006: Protected branch update failed for (.+)\nremote: error: Cannot force-push to (?:a protected branch|this branch)", ProtectedBranchForcePush),
        (r"error: GH006: Protected branch update failed for (.+)\nremote: error: Cannot delete (?:a protected branch|this branch)", ProtectedBranchDeleteRejected),
        (r"error: GH006: Protected branch update failed for (.+)\.\nremote: error: Required status check", ProtectedBranchRequiredStatus),
        (r"error: GH007: Your push would publish a private email address\.", PushWithPrivateEmail),
        (r"error: GH001: ", PushWithFileSizeExceedingLimit),
        (r"error: GH002: ", HexBranchNameRejected),
        (r"error: GH003: Sorry, force-pushing to (.+) is not allowed\.", ForcePushRejected),
        (r"error: GH005: Sorry, refs longer than (.+) bytes are not allowed", InvalidRefLength),
        (r"GH009: Secrets detected!", PushWithSecretDetected),
    ];
    table
        .iter()
        .map(|(re, e)| (Regex::new(re).expect("valid git error regex"), *e))
        .collect()
});

/// Try to parse a known error out of git's stderr.
pub fn parse_error(stderr: &str) -> Option<GitError> {
    ERROR_PATTERNS
        .iter()
        .find(|(re, _)| re.is_match(stderr))
        .map(|(_, e)| *e)
}

/// A human-readable description of a git error, matching Desktop's wording.
pub fn description_for_error(error: GitError, stderr: &str) -> String {
    use GitError::*;
    match error {
        SSHAuthenticationFailed | SSHPermissionDenied | HTTPSAuthenticationFailed => {
            "Authentication failed. Some common reasons include:\n\n\
             - You are not logged in to your account or your credentials expired.\n\
             - You may need to log out and log back in to refresh your token.\n\
             - You do not have permission to access this repository.\n\
             - The repository is archived on the remote and cannot be pushed to.\n\
             - Your SSH key is not authorized for the remote host."
                .into()
        }
        BadConfigValue => "Unsupported git configuration value.".into(),
        SSHKeyAuditUnverified => "The SSH key is unverified.".into(),
        RemoteDisconnection => {
            "The remote disconnected. Check your Internet connection and try again.".into()
        }
        HostDown => "The host is down. Check your Internet connection and try again.".into(),
        RebaseConflicts => "We found some conflicts while trying to rebase. Please resolve the conflicts before continuing.".into(),
        MergeConflicts => "We found some conflicts while trying to merge. Please resolve the conflicts and commit the changes.".into(),
        HTTPSRepositoryNotFound | SSHRepositoryNotFound => "The repository does not seem to exist anymore. You may not have access, or it may have been deleted or renamed.".into(),
        PushNotFastForward => "The repository has been updated since you last pulled. Try pulling before pushing.".into(),
        BranchDeletionFailed => "Could not delete the branch. It was probably already deleted.".into(),
        DefaultBranchDeletionFailed => "The branch is the repository's default branch and cannot be deleted.".into(),
        RevertConflicts => "To finish reverting, please merge and commit the changes.".into(),
        EmptyRebasePatch => "There aren’t any changes left to apply.".into(),
        NoMatchingRemoteBranch => "There aren’t any remote branches that match the current branch.".into(),
        NothingToCommit => "There are no changes to commit.".into(),
        NoSubmoduleMapping => "A submodule was removed from .gitmodules, but the folder still exists in the repository. Delete the folder, commit the change, then try again.".into(),
        SubmoduleRepositoryDoesNotExist => "A submodule points to a location which does not exist.".into(),
        InvalidSubmoduleSHA => "A submodule points to a commit which does not exist.".into(),
        LocalPermissionDenied => "Permission denied.".into(),
        InvalidMerge => "This is not something we can merge.".into(),
        InvalidRebase => "This is not something we can rebase.".into(),
        NonFastForwardMergeIntoEmptyHead => "The merge you attempted is not a fast-forward, so it cannot be performed on an empty branch.".into(),
        PatchDoesNotApply => "The requested changes conflict with one or more files in the repository.".into(),
        BranchAlreadyExists => "A branch with that name already exists.".into(),
        BadRevision => "Bad revision.".into(),
        NotAGitRepository => "This is not a git repository.".into(),
        ProtectedBranchForcePush => "This branch is protected from force-push operations.".into(),
        ProtectedBranchRequiresReview => "This branch is protected and any changes requires an approved review. Open a pull request with changes targeting this branch instead.".into(),
        PushWithFileSizeExceedingLimit => "The push operation includes a file which exceeds the remote's file size limit. Remove the file from history and try again.".into(),
        HexBranchNameRejected => "The branch name cannot be a 40-character string of hexadecimal characters, as this is the format that Git uses for representing objects.".into(),
        ForcePushRejected => "The force push has been rejected for the current branch.".into(),
        InvalidRefLength => "A ref cannot be longer than 255 characters.".into(),
        CannotMergeUnrelatedHistories => "Unable to merge unrelated histories in this repository.".into(),
        PushWithPrivateEmail => "Cannot push these commits as they contain an email address marked as private on the remote.".into(),
        LFSAttributeDoesNotMatch => "Git LFS attribute found in global Git configuration does not match expected value.".into(),
        ProtectedBranchDeleteRejected => "This branch cannot be deleted from the remote repository because it is marked as protected.".into(),
        ProtectedBranchRequiredStatus => "The push was rejected by the remote server because a required status check has not been satisfied.".into(),
        BranchRenameFailed => "The branch could not be renamed.".into(),
        PathDoesNotExist => "The path does not exist on disk.".into(),
        InvalidObjectName => "The object was not found in the Git repository.".into(),
        OutsideRepository => "This path is not a valid path inside the repository.".into(),
        LockFileAlreadyExists => "A lock file already exists in the repository, which blocks this operation from completing.".into(),
        NoMergeToAbort => "There is no merge in progress, so there is nothing to abort.".into(),
        NoExistingRemoteBranch => "The remote branch does not exist.".into(),
        LocalChangesOverwritten => "Unable to switch branches as there are working directory changes which would be overwritten. Please commit or stash your changes.".into(),
        UnresolvedConflicts => "There are unresolved conflicts in the working directory.".into(),
        ConfigLockFileAlreadyExists => {
            let re = Regex::new(r"error: could not lock config file (.+): File exists").unwrap();
            match re.captures(stderr) {
                Some(m) => format!("Failed to update the Git configuration because a lock file already exists at {}. Remove it and try again.", &m[1]),
                None => "Failed to update the Git configuration because a lock file already exists.".into(),
            }
        }
        RemoteAlreadyExists => "A remote with that name already exists.".into(),
        TagAlreadyExists => "A tag with that name already exists".into(),
        MergeWithLocalChanges | RebaseWithLocalChanges => "There are uncommitted changes in the working directory that would be overwritten. Commit or stash them first.".into(),
        GPGFailedToSignData => "Git failed to sign the commit with GPG. Check your signing configuration.".into(),
        ConflictModifyDeletedInBranch => "A file was modified on one side and deleted on the other.".into(),
        MergeCommitNoMainlineOption => "The commit is a merge commit and cannot be applied without choosing a parent.".into(),
        UnsafeDirectory => "The repository is owned by another user. Add it to git's safe.directory list to continue.".into(),
        PathExistsButNotInRef => "The path exists on disk but not in the given revision.".into(),
        PushWithSecretDetected => "The push was rejected by the remote because it contains secrets.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_errors() {
        assert_eq!(
            parse_error("fatal: A branch named 'foo' already exists."),
            Some(GitError::BranchAlreadyExists)
        );
        assert_eq!(
            parse_error("fatal: not a git repository (or any of the parent directories): .git"),
            Some(GitError::NotAGitRepository)
        );
        assert_eq!(
            parse_error(" ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs to 'x'"),
            Some(GitError::PushNotFastForward)
        );
        assert_eq!(parse_error("something odd"), None);
    }
}
