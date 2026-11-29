//! Git adapter: mainline, branches, worktrees, commits, and reading GitHub issues.
//!
//! Every operation runs the `git` (or `gh`) executable directly with an argv, never through a
//! shell, so the Human Operator's own identity and configuration apply.
//!
//! Fetching and reading a GitHub issue are the only remote access that needs no approval.
//! Anything that writes to a remote takes a [`RemoteApproval`] (ADR-0006).

mod approval;
mod branch;
mod changes;
mod cleanup;
mod command;
mod commit;
mod github;
mod grep;
mod mainline;
mod merge;
mod repo;
mod worktree;

pub use approval::RemoteApproval;
pub use branch::{SessionBranch, is_session_branch};
pub use command::GitError;
pub use commit::{CommitId, CommitMessage};
pub use github::{
    GhCli, GhOutput, GhRunner, IssueError, PullRequest, PullRequestError, gh_installed,
    github_repository, issue_request, open_pull_request,
};
pub use grep::{LineMatch, TreeSource};
pub use mainline::Mainline;
pub use repo::{Fetch, Repo, SESSIONS_DIR};
pub use worktree::Worktree;
