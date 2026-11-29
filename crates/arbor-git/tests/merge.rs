mod common;

use std::fs;

use arbor_git::{CommitMessage, Mainline, Repo, SessionBranch, Worktree};
use common::{Local, commit_file, git, write};
use tempfile::{TempDir, tempdir};

struct Session {
    place: TempDir,
    worktree: Worktree,
    mainline: Mainline,
}

fn session_with_two_commits(local: &Local) -> Session {
    let session = empty_session(local);
    for (path, subject) in [("one.txt", "Add one."), ("two.txt", "Add two.")] {
        write(session.worktree.path(), path, "content\n");
        session
            .worktree
            .commit(&CommitMessage::new(subject).unwrap())
            .unwrap()
            .unwrap();
    }
    session
}

fn empty_session(local: &Local) -> Session {
    let repo = Repo::open(local.path()).unwrap();
    let mainline = repo.mainline(None).unwrap();
    let place = tempdir().unwrap();
    let branch = SessionBranch::for_feature("land it").unwrap();
    let worktree = repo
        .create_worktree(&mainline, &branch, &place.path().join("session"))
        .unwrap();
    Session {
        place,
        worktree,
        mainline,
    }
}

fn landing_message() -> CommitMessage {
    CommitMessage::new("Land the feature.")
        .unwrap()
        .with_description("- Add one\n- Add two")
}

#[test]
fn a_squash_merge_lands_the_branch_as_one_commit_on_a_checked_out_clean_mainline() {
    let local = Local::new();
    let session = session_with_two_commits(&local);

    let landed = session
        .worktree
        .merge_into_mainline(&session.mainline, true, &landing_message())
        .unwrap();

    assert_eq!(git(local.path(), &["rev-parse", "main"]), landed.as_str());
    assert_eq!(git(local.path(), &["rev-list", "--count", "main"]), "2");
    assert_eq!(
        git(local.path(), &["log", "-1", "--format=%B", "main"]),
        "Land the feature.\n\n- Add one\n- Add two"
    );
    assert!(local.path().join("one.txt").exists());
    assert!(local.path().join("two.txt").exists());
    assert_eq!(
        git(
            local.path(),
            &["rev-list", "--count", "main..arbor/land-it"]
        ),
        "2"
    );
}

#[test]
fn a_merge_commit_keeps_the_branch_history_and_uses_the_given_message() {
    let local = Local::new();
    let session = session_with_two_commits(&local);

    let landed = session
        .worktree
        .merge_into_mainline(&session.mainline, false, &landing_message())
        .unwrap();

    assert_eq!(git(local.path(), &["rev-parse", "main"]), landed.as_str());
    let parents = git(local.path(), &["log", "-1", "--format=%P", "main"]);
    assert_eq!(parents.split_whitespace().count(), 2);
    assert_eq!(git(local.path(), &["rev-list", "--count", "main"]), "4");
    assert_eq!(
        git(local.path(), &["log", "-1", "--format=%B", "main"]),
        "Land the feature.\n\n- Add one\n- Add two"
    );
}

#[test]
fn merging_while_the_mainline_checkout_has_uncommitted_changes_is_refused_and_leaves_them() {
    let local = Local::new();
    let session = session_with_two_commits(&local);
    let main_before = git(local.path(), &["rev-parse", "main"]);
    write(local.path(), "README.md", "edited by the operator\n");

    let merge_error = session
        .worktree
        .merge_into_mainline(&session.mainline, true, &landing_message())
        .unwrap_err();

    assert!(merge_error.to_string().contains("commit or stash"));
    assert_eq!(git(local.path(), &["rev-parse", "main"]), main_before);
    assert_eq!(
        fs::read_to_string(local.path().join("README.md")).unwrap(),
        "edited by the operator\n"
    );
}

#[test]
fn a_checkout_on_another_branch_with_changes_is_left_untouched_by_a_merge() {
    let local = Local::new();
    let session = session_with_two_commits(&local);
    git(local.path(), &["switch", "--quiet", "-c", "elsewhere"]);
    write(local.path(), "README.md", "edited by the operator\n");
    write(local.path(), "scratch.txt", "untracked\n");
    let head_before = git(local.path(), &["rev-parse", "HEAD"]);
    let status_before = git(local.path(), &["status", "--porcelain"]);

    let landed = session
        .worktree
        .merge_into_mainline(&session.mainline, true, &landing_message())
        .unwrap();

    assert_eq!(git(local.path(), &["rev-parse", "main"]), landed.as_str());
    assert_eq!(git(local.path(), &["rev-parse", "HEAD"]), head_before);
    assert_eq!(git(local.path(), &["status", "--porcelain"]), status_before);
    assert_eq!(
        fs::read_to_string(local.path().join("README.md")).unwrap(),
        "edited by the operator\n"
    );
    assert!(!local.path().join("one.txt").exists());
    assert!(!session.place.path().join("mainline-checkout").exists());
    assert!(!git(local.path(), &["worktree", "list"]).contains("mainline-checkout"));
}

#[test]
fn a_conflicting_merge_is_refused_and_leaves_the_mainline_where_it_was() {
    let local = Local::new();
    let session = empty_session(&local);
    write(session.worktree.path(), "README.md", "from the session\n");
    session
        .worktree
        .commit(&CommitMessage::new("Edit the readme.").unwrap())
        .unwrap()
        .unwrap();
    commit_file(local.path(), "README.md", "from main\n", "Edit on main");
    let main_before = git(local.path(), &["rev-parse", "main"]);

    let merge_error = session
        .worktree
        .merge_into_mainline(&session.mainline, false, &landing_message())
        .unwrap_err();

    assert!(
        merge_error.to_string().contains("CONFLICT"),
        "{merge_error}"
    );
    assert_eq!(git(local.path(), &["rev-parse", "main"]), main_before);
    assert_eq!(git(local.path(), &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(local.path().join("README.md")).unwrap(),
        "from main\n"
    );
}

#[cfg(unix)]
#[test]
fn a_refusing_pre_commit_hook_stops_the_merge() {
    use std::os::unix::fs::PermissionsExt;

    let local = Local::new();
    let session = session_with_two_commits(&local);
    let hook = local.path().join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\necho 'no commits today' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let main_before = git(local.path(), &["rev-parse", "main"]);

    let merge_error = session
        .worktree
        .merge_into_mainline(&session.mainline, true, &landing_message())
        .unwrap_err();

    assert!(
        merge_error.to_string().contains("no commits today"),
        "{merge_error}"
    );
    assert_eq!(git(local.path(), &["rev-parse", "main"]), main_before);
    assert_eq!(git(local.path(), &["status", "--porcelain"]), "");
}

#[test]
fn merging_an_already_merged_branch_is_refused() {
    let local = Local::new();
    let session = empty_session(&local);

    let merge_error = session
        .worktree
        .merge_into_mainline(&session.mainline, true, &landing_message())
        .unwrap_err();

    assert!(
        merge_error.to_string().contains("already merged into main"),
        "{merge_error}"
    );
}
