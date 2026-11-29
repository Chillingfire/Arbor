use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::rc::Rc;

use arbor_git::{GhOutput, GhRunner};

use super::sample_repo::git;
use super::*;

#[derive(Clone, Default)]
struct RecordingGh {
    calls: Rc<RefCell<Vec<Vec<String>>>>,
}

impl GhRunner for RecordingGh {
    fn run(&self, _dir: &Path, gh_args: &[&str]) -> io::Result<GhOutput> {
        self.calls
            .borrow_mut()
            .push(gh_args.iter().map(|gh_arg| (*gh_arg).to_owned()).collect());
        Ok(GhOutput {
            code: Some(0),
            stdout: "gh version 2".to_owned(),
            stderr: String::new(),
        })
    }
}

fn finish_checkpoints(shown: &[Checkpoint]) -> Vec<&Checkpoint> {
    shown
        .iter()
        .filter(|checkpoint| matches!(checkpoint, Checkpoint::Finish { .. }))
        .collect()
}

#[tokio::test]
async fn a_finished_session_squash_merged_lands_on_main_as_one_commit() {
    let sample = SampleRepo::new(FEATURE);
    let client = FixtureClient::new("happy_path");
    let operator = ScriptedOperator::new(|checkpoint| match checkpoint {
        Checkpoint::Finish { .. } => Decision::MergeIntoMainline { squash: true },
        _ => Decision::Approve,
    });
    let shown = operator.shown.clone();
    let (pipeline, end) = run_with_operator(&sample, &client, Some(operator)).await;

    client.finish();
    assert_eq!(end, SessionEnd::Finished);
    assert_replays(&pipeline);
    let shown = shown.borrow();
    let [Checkpoint::Finish { squash_subject, .. }] = finish_checkpoints(&shown).as_slice() else {
        panic!("expected one Finish Checkpoint, got {shown:?}");
    };
    let merged = pipeline
        .events()
        .iter()
        .find_map(|event| match event {
            Event::MergedIntoMainline {
                mainline,
                commit,
                squashed,
            } => Some((mainline.clone(), commit.clone(), *squashed)),
            _ => None,
        })
        .expect("the merge is recorded");
    assert_eq!(merged.0, "main");
    assert!(merged.2);
    assert!(!pipeline.events().contains(&Event::BranchKept));
    let main_subjects = git(&sample.checkout, &["log", "--format=%s", "main"]);
    assert_eq!(
        main_subjects.lines().collect::<Vec<_>>(),
        [squash_subject.as_str(), "Start wordy"]
    );
    assert_eq!(git(&sample.checkout, &["rev-parse", "main"]), merged.1);
    let main_library = git(&sample.checkout, &["show", "main:src/lib.rs"]);
    assert!(main_library.contains(IMPLEMENTATION), "{main_library}");
    assert_eq!(git(&sample.checkout, &["status", "--porcelain"]), "");
    assert_eq!(
        sample.session_commit_subjects(),
        [SKELETON_COMMIT, WRITER_COMMIT]
    );
}

#[tokio::test]
async fn markers_approved_at_the_marker_checkpoint_still_block_the_merge_and_the_push() {
    let sample = SampleRepo::new(FEATURE);
    let client = FixtureClient::new("escalation");
    let gh = RecordingGh::default();
    let mut finish_attempts = 0;
    let operator = ScriptedOperator::new(|checkpoint| match checkpoint {
        Checkpoint::Escalation { .. } => {
            let library = sample.read("src/lib.rs");
            sample.write(
                "src/lib.rs",
                &library.replace(SKELETON_REGION, STRAY_MARKERS_AND_BODY),
            );
            Decision::Fixed
        }
        Checkpoint::Finish { .. } => {
            finish_attempts += 1;
            match finish_attempts {
                1 => Decision::MergeIntoMainline { squash: true },
                2 => Decision::PushBranch { squash: true },
                _ => Decision::Approve,
            }
        }
        _ => Decision::Approve,
    });
    let shown = operator.shown.clone();
    let config = Config::load(None, sample.path()).unwrap();
    let mut pipeline = Autopilot::new(&sample.worktree, &sample.mainline, &client, config)
        .unwrap()
        .with_operator(operator)
        .with_gh(gh.clone());
    let request = Request {
        text: REQUEST.to_owned(),
        issue: None,
    };
    let end = pipeline.run(request).await.unwrap();

    client.finish();
    assert_eq!(end, SessionEnd::Finished);
    assert_replays(&pipeline);
    assert!(pipeline.events().contains(&Event::MarkersApproved));
    assert!(pipeline.events().contains(&Event::BranchKept));
    let shown = shown.borrow();
    let refusals: Vec<Option<String>> = finish_checkpoints(&shown)
        .into_iter()
        .map(|checkpoint| match checkpoint {
            Checkpoint::Finish { refusal, .. } => refusal.clone(),
            _ => unreachable!(),
        })
        .collect();
    let [None, Some(merge_refusal), Some(push_refusal)] = refusals.as_slice() else {
        panic!("expected a refusal after the merge and after the push, got {refusals:?}");
    };
    assert!(
        merge_refusal.contains("2 Marker lines remain"),
        "{merge_refusal}"
    );
    assert!(
        push_refusal.contains("2 Marker lines remain"),
        "{push_refusal}"
    );
    assert!(
        gh.calls
            .borrow()
            .iter()
            .all(|gh_args| gh_args.first().map(String::as_str) != Some("pr"))
    );
    assert_eq!(git(&sample.checkout, &["rev-parse", "main"]), sample.start);
}
