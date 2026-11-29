use std::path::{Path, PathBuf};

use crate::command::{Git, GitError, git, git_succeeds};
use crate::commit::{CommitId, CommitMessage};
use crate::mainline::Mainline;
use crate::repo::Repo;
use crate::worktree::Worktree;

const SPARE_CHECKOUT: &str = "mainline-checkout";

impl Worktree {
    pub fn merge_into_mainline(
        &self,
        mainline: &Mainline,
        squash: bool,
        message: &CommitMessage,
    ) -> Result<CommitId, GitError> {
        let repo = Repo::open(self.path())?;
        let mainline_name = mainline.name();
        let mainline_ref = format!("refs/heads/{mainline_name}");
        if !repo.commit_exists(&mainline_ref)? {
            repo.check_branch_name(mainline_name)?;
            git(
                self.path(),
                &[
                    "branch",
                    "--quiet",
                    "--no-track",
                    mainline_name,
                    &mainline.start_point(),
                ],
            )?;
        }
        if git_succeeds(
            self.path(),
            &["merge-base", "--is-ancestor", "HEAD", &mainline_ref],
        )? {
            return Err(GitError::Refused(format!(
                "{} is already merged into {mainline_name}",
                self.branch()
            )));
        }
        match self.checkout_of(&mainline_ref)? {
            Some(checkout) => {
                refuse_if_modified(&checkout)?;
                self.merge_in(&checkout, squash, message)
            }
            None => self.merge_in_spare_checkout(&repo, mainline_name, squash, message),
        }
    }

    fn checkout_of(&self, branch_ref: &str) -> Result<Option<PathBuf>, GitError> {
        let worktree_list = git(self.path(), &["worktree", "list", "--porcelain"])?;
        let branch_line = format!("branch {branch_ref}");
        let checkout = worktree_list
            .replace("\r\n", "\n")
            .split("\n\n")
            .filter(|entry| entry.lines().any(|line| line == branch_line))
            .find_map(|entry| {
                entry
                    .lines()
                    .find_map(|line| line.strip_prefix("worktree "))
                    .map(PathBuf::from)
            });
        Ok(checkout)
    }

    fn merge_in_spare_checkout(
        &self,
        repo: &Repo,
        mainline_name: &str,
        squash: bool,
        message: &CommitMessage,
    ) -> Result<CommitId, GitError> {
        let spare = self.path().with_file_name(SPARE_CHECKOUT);
        repo.remove_worktree(&spare)?;
        let spare_arg = spare
            .to_str()
            .ok_or_else(|| GitError::Refused(format!("{} is not a UTF-8 path", spare.display())))?;
        git(
            self.path(),
            &["worktree", "add", "--quiet", spare_arg, mainline_name],
        )?;
        let merged = self.merge_in(&spare, squash, message);
        let removed = repo.remove_worktree(&spare);
        let commit = merged?;
        removed?;
        Ok(commit)
    }

    fn merge_in(
        &self,
        checkout: &Path,
        squash: bool,
        message: &CommitMessage,
    ) -> Result<CommitId, GitError> {
        let landed = self.land_in(checkout, squash, message);
        if landed.is_err() {
            git(checkout, &["reset", "--merge", "--quiet"])?;
        }
        landed?;
        git(checkout, &["rev-parse", "HEAD"]).map(CommitId::from)
    }

    fn land_in(
        &self,
        checkout: &Path,
        squash: bool,
        message: &CommitMessage,
    ) -> Result<(), GitError> {
        let branch_ref = format!("refs/heads/{}", self.branch());
        let merge_args: &[&str] = if squash {
            &["merge", "--squash", "--quiet", &branch_ref]
        } else {
            &["merge", "--no-ff", "--no-commit", "--quiet", &branch_ref]
        };
        refuse_on_failure(Git::new(checkout, merge_args), "git merge")?;
        if squash && git_succeeds(checkout, &["diff", "--cached", "--quiet"])? {
            return Err(GitError::Refused("nothing to merge".to_owned()));
        }
        let message_text = message.text();
        refuse_on_failure(
            Git::new(
                checkout,
                &["commit", "--quiet", "--cleanup=whitespace", "--file=-"],
            )
            .input(message_text.as_bytes()),
            "git commit",
        )
    }
}

fn refuse_if_modified(checkout: &Path) -> Result<(), GitError> {
    let status = git(checkout, &["status", "--porcelain", "--untracked-files=no"])?;
    if status.is_empty() {
        return Ok(());
    }
    Err(GitError::Refused(format!(
        "commit or stash the changes in {}, then merge again",
        checkout.display()
    )))
}

fn refuse_on_failure(command: Git, command_name: &str) -> Result<(), GitError> {
    let git_output = command.run()?;
    if git_output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&git_output.stderr);
    let stdout = String::from_utf8_lossy(&git_output.stdout);
    let reason = [stderr.trim(), stdout.trim()]
        .into_iter()
        .filter(|reason| !reason.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Err(GitError::Refused(format!(
        "{command_name} failed: {reason}"
    )))
}
