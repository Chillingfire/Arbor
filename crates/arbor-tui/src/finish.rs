use arbor_core::LeftoverMarker;
use arbor_session::{Checkpoint, Decision};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::style::Style;
use ratatui::text::Line;

use crate::modal::{CheckpointModal, ModalOutcome, labelled, marker_list_lines};
use crate::ui::{MUTED, YELLOW};

struct Choices<'a> {
    branch: &'a str,
    mainline: &'a str,
    can_push: bool,
    gh_installed: bool,
    squash_subject: &'a str,
    markers_at_tip: &'a [LeftoverMarker],
    refusal: Option<&'a str>,
}

impl<'a> Choices<'a> {
    fn of(checkpoint: &'a Checkpoint) -> Option<Self> {
        let Checkpoint::Finish {
            branch,
            mainline,
            can_push,
            gh_installed,
            squash_subject,
            markers_at_tip,
            refusal,
        } = checkpoint
        else {
            return None;
        };
        Some(Self {
            branch,
            mainline,
            can_push: *can_push,
            gh_installed: *gh_installed,
            squash_subject,
            markers_at_tip,
            refusal: refusal.as_deref(),
        })
    }
}

impl CheckpointModal {
    pub(crate) fn finish_key(&mut self, key: KeyEvent) -> Option<ModalOutcome> {
        let can_push = Choices::of(&self.checkpoint)?.can_push;
        if let Some(confirmed) = self.confirming.take() {
            let confirms = matches!(key.code, KeyCode::Enter | KeyCode::Char('y'));
            return confirms.then_some(ModalOutcome::Decided(confirmed));
        }
        let decision = match key.code {
            KeyCode::Esc => return Some(ModalOutcome::Hide),
            KeyCode::Char('a' | 'k') => Decision::Approve,
            KeyCode::Char(' ') => {
                self.squash = !self.squash;
                return None;
            }
            KeyCode::Char('m') => Decision::MergeIntoMainline {
                squash: self.squash,
            },
            KeyCode::Char('p') if can_push => {
                self.confirming = Some(Decision::PushBranch {
                    squash: self.squash,
                });
                return None;
            }
            KeyCode::Char('f') => Decision::Fixed,
            KeyCode::Char('s') => Decision::Stop,
            _ => return None,
        };
        Some(ModalOutcome::Decided(decision))
    }
}

pub(crate) fn finish_hints(
    checkpoint_modal: &CheckpointModal,
) -> Vec<(&'static str, &'static str)> {
    if checkpoint_modal.confirming.is_some() {
        return vec![("Enter", "confirm"), ("any key", "cancel")];
    }
    let can_push =
        Choices::of(&checkpoint_modal.checkpoint).is_some_and(|choices| choices.can_push);
    let mut hints = vec![("a", "keep"), ("m", "merge")];
    if can_push {
        hints.push(("p", "push"));
    }
    hints.extend([
        ("Space", "squash"),
        ("f", "I removed Markers"),
        ("s", "stop"),
        ("Esc", "look around"),
    ]);
    hints
}

pub(crate) fn finish_lines(checkpoint_modal: &CheckpointModal) -> Vec<Line<'static>> {
    let Some(choices) = Choices::of(&checkpoint_modal.checkpoint) else {
        return Vec::new();
    };
    let mut lines = vec![
        labelled("Branch", choices.branch),
        labelled("Mainline", choices.mainline),
        Line::default(),
    ];
    lines.push(Line::raw(if checkpoint_modal.squash {
        format!("Squash: one commit, \"{}\"", choices.squash_subject)
    } else {
        "No squash: the branch's commits are kept under a merge commit".to_owned()
    }));
    if !choices.markers_at_tip.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(
            "Markers remain at the branch tip, so merge and push are refused:",
            Style::new().fg(YELLOW),
        ));
        lines.extend(marker_list_lines(choices.markers_at_tip));
    }
    if let Some(refusal) = choices.refusal {
        lines.push(Line::default());
        lines.push(Line::styled(
            format!("Refused: {refusal}"),
            Style::new().fg(YELLOW),
        ));
    }
    lines.push(Line::default());
    if let Some(confirming) = &checkpoint_modal.confirming {
        lines.extend(confirmation_lines(confirming, &choices));
    } else {
        lines.extend(option_lines(&choices));
    }
    lines
}

fn confirmation_lines(confirming: &Decision, choices: &Choices) -> Vec<Line<'static>> {
    let squashed = matches!(confirming, Decision::PushBranch { squash: true });
    let mut lines = vec![Line::styled(
        format!(
            "Push {}{} to origin?",
            if squashed { "squashed " } else { "" },
            choices.branch
        ),
        Style::new().fg(YELLOW).bold(),
    )];
    lines.push(Line::styled(
        if choices.gh_installed {
            format!(
                "Arbor asks again before it opens a pull request into {}.",
                choices.mainline
            )
        } else {
            "gh isn't installed; open the pull request yourself after the push.".to_owned()
        },
        Style::new().fg(YELLOW),
    ));
    lines.push(Line::styled(
        "Enter to confirm, any other key to go back.",
        Style::new().fg(MUTED),
    ));
    lines
}

fn option_lines(choices: &Choices) -> Vec<Line<'static>> {
    let mut options = vec![
        "a  Keep the branch and worktree as they are.".to_owned(),
        format!("m  Merge the branch into your local {}.", choices.mainline),
    ];
    options.push(if choices.can_push {
        format!(
            "p  Push the branch to origin after you confirm; a separate question then asks about a pull request into {}.",
            choices.mainline
        )
    } else {
        "   The repository has no remote, so there is nothing to push.".to_owned()
    });
    options.extend([
        "Space  Switch between a squashed commit and a merge commit.".to_owned(),
        "f  Remove Markers yourself in the worktree; Arbor commits that and checks again."
            .to_owned(),
        "s  Stop here, keeping the branch and worktree.".to_owned(),
    ]);
    options
        .into_iter()
        .map(|option| Line::styled(option, Style::new().fg(MUTED)))
        .collect()
}

pub(crate) const PULL_REQUEST_DECLINED: &str = "the operator chose not to open a pull request";

pub(crate) fn pull_request_key(key: KeyEvent) -> Option<ModalOutcome> {
    match key.code {
        KeyCode::Esc => Some(ModalOutcome::Hide),
        KeyCode::Char('o') => Some(ModalOutcome::Decided(Decision::Approve)),
        KeyCode::Char('n') => Some(ModalOutcome::Decided(Decision::Reject(
            PULL_REQUEST_DECLINED.to_owned(),
        ))),
        _ => None,
    }
}

pub(crate) const PULL_REQUEST_HINTS: &[(&str, &str)] = &[
    ("o", "open the pull request"),
    ("n", "don't open one"),
    ("Esc", "look around"),
];

pub(crate) fn pull_request_lines(checkpoint: &Checkpoint) -> Vec<Line<'static>> {
    let Checkpoint::OpenPullRequest {
        branch,
        mainline,
        title,
    } = checkpoint
    else {
        return Vec::new();
    };
    vec![
        Line::styled(
            format!("The branch {branch} is pushed to origin."),
            Style::new().fg(MUTED),
        ),
        Line::default(),
        Line::styled(
            format!("Open a pull request for {branch} into {mainline}?"),
            Style::new().fg(YELLOW).bold(),
        ),
        labelled("Title", title),
        Line::default(),
        Line::styled(
            "o  Open it with gh. This is a separate approval from the push.",
            Style::new().fg(MUTED),
        ),
        Line::styled(
            "n  Leave the branch pushed and open the pull request yourself, or not at all.",
            Style::new().fg(MUTED),
        ),
    ]
}
