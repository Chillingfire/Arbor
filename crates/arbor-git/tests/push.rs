mod common;

use arbor_git::{CommitMessage, Mainline, RemoteApproval, Repo, SessionBranch, Worktree};
use common::{Cloned, Local, git, write};
use tempfile::{TempDir, tempdir};

#[test]
fn an_approved_push_sends_only_the_session_branch_to_origin() {
    let cloned = Cloned::new();
    let origin_main = git(&cloned.origin, &["rev-parse", "main"]);
    let repo = Repo::open(&cloned.clone).unwrap();
    repo.fetch().unwrap();
    let mainline = repo.mainline(None).unwrap();
    let place = tempdir().unwrap();
    let branch = SessionBranch::for_feature("ship it").unwrap();
    let worktree = repo
        .create_worktree(&mainline, &branch, &place.path().join("session"))
        .unwrap();
    write(worktree.path(), "feature.txt", "done\n");
    let head = worktree
        .commit(&CommitMessage::new("Add the feature.").unwrap())
        .unwrap()
        .unwrap();

    worktree
        .push(&head, RemoteApproval::granted_by_operator())
        .unwrap();

    assert_eq!(
        git(&cloned.origin, &["rev-parse", "arbor/ship-it"]),
        head.as_str()
    );
    assert_eq!(git(&cloned.origin, &["rev-parse", "main"]), origin_main);
}

#[test]
fn only_a_session_branch_can_be_pushed() {
    let cloned = Cloned::new();
    let origin_main = git(&cloned.origin, &["rev-parse", "main"]);
    common::commit_file(&cloned.clone, "local.txt", "local\n", "Local change");
    let checkout = Worktree::open(&cloned.clone).unwrap();
    let head = checkout.head().unwrap();

    let push_result = checkout.push(&head, RemoteApproval::granted_by_operator());

    assert!(push_result.is_err());
    assert_eq!(git(&cloned.origin, &["rev-parse", "main"]), origin_main);
}

#[test]
fn pushing_without_a_remote_fails() {
    let local = Local::new();
    let repo = Repo::open(local.path()).unwrap();
    let mainline = repo.mainline(None).unwrap();
    let place = tempdir().unwrap();
    let branch = SessionBranch::for_feature("nowhere").unwrap();
    let worktree = repo
        .create_worktree(&mainline, &branch, &place.path().join("session"))
        .unwrap();
    let head = worktree.head().unwrap();
    assert!(
        worktree
            .push(&head, RemoteApproval::granted_by_operator())
            .is_err()
    );
}

struct Session {
    _place: TempDir,
    mainline: Mainline,
    worktree: Worktree,
}

fn session_with_two_commits(cloned: &Cloned) -> Session {
    let repo = Repo::open(&cloned.clone).unwrap();
    repo.fetch().unwrap();
    let mainline = repo.mainline(None).unwrap();
    let place = tempdir().unwrap();
    let branch = SessionBranch::for_feature("ship it").unwrap();
    let worktree = repo
        .create_worktree(&mainline, &branch, &place.path().join("session"))
        .unwrap();
    for (path, subject) in [("one.txt", "Add one."), ("two.txt", "Add two.")] {
        write(worktree.path(), path, "content\n");
        worktree
            .commit(&CommitMessage::new(subject).unwrap())
            .unwrap()
            .unwrap();
    }
    Session {
        _place: place,
        mainline,
        worktree,
    }
}

#[test]
fn a_squashed_push_sends_one_commit_on_the_fork_point_and_keeps_the_local_history() {
    let cloned = Cloned::new();
    let session = session_with_two_commits(&cloned);
    let worktree = &session.worktree;
    let fork_point = worktree.fork_point(&session.mainline).unwrap();
    let message = CommitMessage::new("Ship it.")
        .unwrap()
        .with_description("- Add one\n- Add two");

    let squashed = worktree.squashed(&session.mainline, &message).unwrap();
    worktree
        .push(&squashed, RemoteApproval::granted_by_operator())
        .unwrap();

    assert_eq!(
        git(&cloned.origin, &["rev-parse", "arbor/ship-it"]),
        squashed.as_str()
    );
    assert_eq!(
        git(
            &cloned.origin,
            &["rev-list", "--count", "main..arbor/ship-it"]
        ),
        "1"
    );
    assert_eq!(
        git(worktree.path(), &["rev-parse", &format!("{squashed}^")]),
        fork_point.as_str()
    );
    assert_eq!(
        git(
            worktree.path(),
            &["rev-parse", &format!("{squashed}^{{tree}}")]
        ),
        git(worktree.path(), &["rev-parse", "HEAD^{tree}"])
    );
    assert_eq!(
        git(
            worktree.path(),
            &["log", "-1", "--format=%B", squashed.as_str()]
        ),
        "Ship it.\n\n- Add one\n- Add two"
    );
    assert_eq!(
        git(
            worktree.path(),
            &["rev-list", "--count", "origin/main..HEAD"]
        ),
        "2"
    );
}

#[test]
fn squashing_twice_gives_the_same_commit() {
    let cloned = Cloned::new();
    let session = session_with_two_commits(&cloned);
    let message = CommitMessage::new("Ship it.").unwrap();

    let first = session
        .worktree
        .squashed(&session.mainline, &message)
        .unwrap();
    let second = session
        .worktree
        .squashed(&session.mainline, &message)
        .unwrap();

    assert_eq!(first, second);
}

#[cfg(unix)]
#[test]
fn a_refusing_pre_push_hook_stops_the_push() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let cloned = Cloned::new();
    let session = session_with_two_commits(&cloned);
    let hook = cloned.clone.join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let head = session.worktree.head().unwrap();

    let push_result = session
        .worktree
        .push(&head, RemoteApproval::granted_by_operator());

    assert!(push_result.is_err());
    assert_eq!(git(&cloned.origin, &["branch", "--list", "arbor/*"]), "");
}
