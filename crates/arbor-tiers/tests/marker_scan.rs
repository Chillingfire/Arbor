use std::fs;
use std::path::Path;
use std::process::Command;

use arbor_git::{CommitId, Repo, SessionBranch, TreeSource, Worktree};
use arbor_tiers::{MarkerLine, allowlist_at, markers_at_commit, scan_markers};
use tempfile::{TempDir, tempdir};

fn git(dir: &Path, args: &[&str]) -> String {
    let finished = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        finished.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&finished.stderr)
    );
    String::from_utf8_lossy(&finished.stdout).trim().to_owned()
}

/// A repository with a clean first commit on `main`.
struct Project {
    dir: TempDir,
}

impl Project {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "--quiet", "-b", "main"]);
        git(root, &["config", "user.name", "Test Operator"]);
        git(root, &["config", "user.email", "operator@example.com"]);
        git(root, &["config", "commit.gpgsign", "false"]);
        git(root, &["config", "core.autocrlf", "false"]);
        let project = Self { dir };
        project.write("src/lib.rs", "pub fn one() -> u32 {\n    1\n}\n");
        project.commit("Start");
        project
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self, subject: &str) {
        git(self.root(), &["add", "--all"]);
        git(self.root(), &["commit", "--quiet", "-m", subject]);
    }

    fn scan(&self, source: TreeSource) -> Vec<String> {
        let repo = Repo::open(self.root()).unwrap();
        scan_markers(&repo, &source, None)
            .unwrap()
            .iter()
            .map(MarkerLine::to_string)
            .collect()
    }
}

const MARKED: &str = "pub fn two() -> u32 {\n    // ARBOR:BEGIN WU-3\n    todo!()\n    // \
                      ARBOR:END WU-3\n}\n";

#[test]
fn a_clean_tree_has_no_markers() {
    let project = Project::new();
    assert_eq!(project.scan(TreeSource::WorkingTree), Vec::<String>::new());
    assert!(project.scan(TreeSource::Staged).is_empty());
    assert!(project.scan(TreeSource::Revision("HEAD".into())).is_empty());
}

#[test]
fn the_working_tree_scan_lists_every_marker_line_as_file_line_text() {
    let project = Project::new();
    project.write("src/two.rs", MARKED);
    git(project.root(), &["add", "src/two.rs"]);
    project.write("src/two.rs", &format!("// moved down\n{MARKED}"));

    assert_eq!(
        project.scan(TreeSource::WorkingTree),
        [
            "src/two.rs:3: // ARBOR:BEGIN WU-3",
            "src/two.rs:5: // ARBOR:END WU-3"
        ]
    );
}

#[test]
fn untracked_files_are_left_out_of_the_working_tree_scan() {
    let project = Project::new();
    project.write("notes.rs", MARKED);
    assert_eq!(project.scan(TreeSource::WorkingTree), Vec::<String>::new());
}

#[test]
fn the_staged_scan_reads_the_index_not_the_disk() {
    let project = Project::new();
    project.write("src/two.rs", MARKED);
    git(project.root(), &["add", "src/two.rs"]);
    project.write("src/two.rs", "pub fn two() -> u32 {\n    2\n}\n");

    assert_eq!(project.scan(TreeSource::Staged).len(), 2);
    assert_eq!(project.scan(TreeSource::WorkingTree), Vec::<String>::new());
}

#[test]
fn the_revision_scan_reads_that_commits_tree() {
    let project = Project::new();
    project.write("src/two.rs", MARKED);
    project.commit("Add two");
    project.write("src/two.rs", "pub fn two() -> u32 {\n    2\n}\n");
    project.commit("Fill two");

    assert!(project.scan(TreeSource::Revision("HEAD".into())).is_empty());
    assert_eq!(
        project.scan(TreeSource::Revision("HEAD~1".into())),
        [
            "src/two.rs:2: // ARBOR:BEGIN WU-3",
            "src/two.rs:4: // ARBOR:END WU-3"
        ]
    );
}

#[test]
fn malformed_markers_count_but_lookalikes_do_not() {
    let project = Project::new();
    project.write(
        "src/odd.rs",
        "// ARBOR:BEGIN\n// ARBOR:END WU-x\n// ARBOR:BEGINNING WU-1\nlet arbor = \"ARBOR:\";\n",
    );
    project.commit("Odd");

    assert_eq!(
        project.scan(TreeSource::Revision("HEAD".into())),
        ["src/odd.rs:2: // ARBOR:END WU-x"]
    );
}

#[test]
fn crlf_lines_are_reported_without_the_carriage_return() {
    let project = Project::new();
    project.write("src/two.rs", "fn two() {\r\n  // ARBOR:BEGIN WU-1\r\n}\r\n");
    project.commit("CRLF");

    assert_eq!(
        project.scan(TreeSource::Revision("main".into())),
        ["src/two.rs:2: // ARBOR:BEGIN WU-1"]
    );
}

#[test]
fn a_revision_that_is_not_a_commit_or_looks_like_an_option_is_refused() {
    let project = Project::new();
    let repo = Repo::open(project.root()).unwrap();
    for revision in ["no-such-branch", "--output=x", ""] {
        let scanned = scan_markers(&repo, &TreeSource::Revision(revision.into()), None);
        assert!(scanned.is_err(), "{revision:?}");
    }
}

#[test]
fn only_a_begin_marker_opens_a_region() {
    let project = Project::new();
    project.write("src/two.rs", MARKED);
    let repo = Repo::open(project.root()).unwrap();
    let marker_lines = scan_markers(&repo, &TreeSource::WorkingTree, None).unwrap();
    assert!(marker_lines.is_empty());
    git(project.root(), &["add", "src/two.rs"]);
    let marker_lines = scan_markers(&repo, &TreeSource::WorkingTree, None).unwrap();
    let opening: Vec<bool> = marker_lines.iter().map(MarkerLine::opens_region).collect();
    assert_eq!(opening, [true, false]);
}

#[test]
fn the_allowlist_is_read_from_the_named_commit_not_from_the_scanned_tree() {
    let project = Project::new();
    project.write("tests/fixture.rs", MARKED);
    project.write(
        ".arbor-markers-allowed",
        "# Fixtures hold Markers.\ntests/\n",
    );
    project.commit("Allow the fixtures");
    project.write("src/two.rs", MARKED);
    project.write(".arbor-markers-allowed", "tests/\nsrc/two.rs\n");
    project.commit("Add two and allow it");
    let repo = Repo::open(project.root()).unwrap();
    let scan_head = |allowlist_commit| {
        let source = TreeSource::Revision("HEAD".into());
        scan_markers(&repo, &source, allowlist_commit)
            .unwrap()
            .len()
    };

    assert_eq!(scan_head(None), 4);
    assert_eq!(scan_head(Some("HEAD~1")), 2);
    assert_eq!(scan_head(Some("HEAD")), 0);
}

#[test]
fn a_commit_without_an_allowlist_allows_nothing() {
    let project = Project::new();
    let repo = Repo::open(project.root()).unwrap();
    let allowlist = allowlist_at(&repo, "HEAD").unwrap();
    assert!(!allowlist.allows("tests/fixture.rs"));
}

#[test]
fn an_allowlist_that_allows_everything_fails_the_scan() {
    let project = Project::new();
    project.write(".arbor-markers-allowed", "**\n");
    project.commit("Allow everything");
    let repo = Repo::open(project.root()).unwrap();

    let refused = scan_markers(&repo, &TreeSource::WorkingTree, Some("HEAD")).unwrap_err();

    assert!(
        refused
            .to_string()
            .starts_with(".arbor-markers-allowed line 1: `**` would allow"),
        "{refused}"
    );
}

fn session_branch_from(project: &Project) -> (Worktree, arbor_git::Mainline, TempDir) {
    let repo = Repo::open(project.root()).unwrap();
    let mainline = repo.mainline(None).unwrap();
    let session_dir = tempdir().unwrap();
    let worktree = repo
        .create_worktree(
            &mainline,
            &SessionBranch::for_feature("work").unwrap(),
            &session_dir.path().join("session"),
        )
        .unwrap();
    git(worktree.path(), &["config", "user.name", "Test Operator"]);
    git(
        worktree.path(),
        &["config", "user.email", "operator@example.com"],
    );
    git(worktree.path(), &["config", "commit.gpgsign", "false"]);
    (worktree, mainline, session_dir)
}

fn commit_on_branch(worktree: &Worktree, files: &[(&str, &str)]) -> CommitId {
    for (path, text) in files {
        let path = worktree.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(worktree.path(), &["add", "--all"]);
    git(worktree.path(), &["commit", "--quiet", "-m", "Work"]);
    worktree.head().unwrap()
}

#[test]
fn a_marker_at_the_branch_tip_is_found() {
    let project = Project::new();
    let (worktree, mainline, _session_dir) = session_branch_from(&project);
    let tip = commit_on_branch(&worktree, &[("src/two.rs", MARKED)]);

    let marker_lines = markers_at_commit(&worktree, &tip, &mainline).unwrap();

    let found: Vec<String> = marker_lines.iter().map(MarkerLine::to_string).collect();
    assert_eq!(
        found,
        [
            "src/two.rs:2: // ARBOR:BEGIN WU-3",
            "src/two.rs:4: // ARBOR:END WU-3"
        ]
    );
}

#[test]
fn the_mainlines_allowlist_lets_a_marker_through() {
    let project = Project::new();
    project.write(
        ".arbor-markers-allowed",
        "tests/
",
    );
    project.commit("Allow the fixtures");
    let (worktree, mainline, _session_dir) = session_branch_from(&project);
    let tip = commit_on_branch(&worktree, &[("tests/fixture.rs", MARKED)]);

    assert!(
        markers_at_commit(&worktree, &tip, &mainline)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_allowlist_added_only_on_the_branch_does_not() {
    let project = Project::new();
    let (worktree, mainline, _session_dir) = session_branch_from(&project);
    let tip = commit_on_branch(
        &worktree,
        &[
            (
                ".arbor-markers-allowed",
                "tests/
",
            ),
            ("tests/fixture.rs", MARKED),
        ],
    );

    assert_eq!(
        markers_at_commit(&worktree, &tip, &mainline).unwrap().len(),
        2
    );
}
