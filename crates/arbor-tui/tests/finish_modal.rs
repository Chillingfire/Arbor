use arbor_config::ClarificationMode;
use arbor_core::LeftoverMarker;
use arbor_session::{Checkpoint, Decision};
use arbor_tui::{KeyOutcome, Modal, SessionView, StatusInfo, UiState, draw};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(ui_state: &mut UiState, code: KeyCode) -> KeyOutcome {
    ui_state.handle_key(KeyEvent::new(code, KeyModifiers::NONE), &SessionView::new())
}

fn screen(ui_state: &UiState) -> String {
    let status = StatusInfo {
        models: ["opus".to_owned(), "sonnet".to_owned(), "haiku".to_owned()],
        clarification_mode: ClarificationMode::Ask,
        branch: None,
        activity: None,
    };
    let mut terminal = Terminal::new(TestBackend::new(110, 40)).unwrap();
    terminal
        .draw(|frame| draw(frame, &SessionView::new(), ui_state, &status))
        .unwrap();
    terminal.backend().to_string()
}

fn finishing(
    can_push: bool,
    gh_installed: bool,
    markers_at_tip: Vec<LeftoverMarker>,
    refusal: Option<&str>,
) -> UiState {
    let mut ui_state = UiState::default();
    ui_state.open_modal(Modal::checkpoint(Checkpoint::Finish {
        branch: "arbor/add-longest-word".to_owned(),
        mainline: "main".to_owned(),
        can_push,
        gh_installed,
        squash_subject: "Add longest_word to wordy".to_owned(),
        markers_at_tip,
        refusal: refusal.map(str::to_owned),
    }));
    ui_state
}

#[test]
fn keeping_the_branch_approves_the_finish_checkpoint() {
    let mut ui_state = finishing(true, true, Vec::new(), None);
    let finish_screen = screen(&ui_state);
    assert!(finish_screen.contains("Finish Checkpoint"));
    assert!(finish_screen.contains("arbor/add-longest-word"));

    assert_eq!(
        press(&mut ui_state, KeyCode::Char('a')),
        KeyOutcome::Decided(Decision::Approve)
    );
}

#[test]
fn merging_squashes_by_default_and_space_switches_to_a_merge_commit() {
    let mut ui_state = finishing(true, true, Vec::new(), None);
    assert!(screen(&ui_state).contains("one commit, \"Add longest_word to wordy\""));
    assert_eq!(
        press(&mut ui_state, KeyCode::Char('m')),
        KeyOutcome::Decided(Decision::MergeIntoMainline { squash: true })
    );

    let mut ui_state = finishing(true, true, Vec::new(), None);
    press(&mut ui_state, KeyCode::Char(' '));
    assert!(screen(&ui_state).contains("merge commit"));
    assert_eq!(
        press(&mut ui_state, KeyCode::Char('m')),
        KeyOutcome::Decided(Decision::MergeIntoMainline { squash: false })
    );
}

#[test]
fn pushing_asks_to_confirm_and_any_other_key_backs_out() {
    let mut ui_state = finishing(true, false, Vec::new(), None);
    assert_eq!(
        press(&mut ui_state, KeyCode::Char('p')),
        KeyOutcome::Handled
    );
    let confirmation_screen = screen(&ui_state);
    assert!(confirmation_screen.contains("Push squashed arbor/add-longest-word to origin?"));
    assert!(confirmation_screen.contains("gh isn't installed"));

    assert_eq!(
        press(&mut ui_state, KeyCode::Char('x')),
        KeyOutcome::Handled
    );
    assert!(!screen(&ui_state).contains("Enter to confirm"));

    press(&mut ui_state, KeyCode::Char('p'));
    assert_eq!(
        press(&mut ui_state, KeyCode::Enter),
        KeyOutcome::Decided(Decision::PushBranch { squash: true })
    );
}

#[test]
fn there_is_no_push_without_a_remote() {
    let mut ui_state = finishing(false, true, Vec::new(), None);
    assert!(screen(&ui_state).contains("nothing to push"));
    assert_eq!(
        press(&mut ui_state, KeyCode::Char('p')),
        KeyOutcome::Handled
    );
    assert!(!screen(&ui_state).contains("Enter to confirm"));
}

#[test]
fn markers_at_the_tip_and_the_last_refusal_are_shown() {
    let marker = LeftoverMarker {
        file: "src/lib.rs".to_owned(),
        line: 12,
        text: "// ARBOR:BEGIN WU-9".to_owned(),
    };
    let ui_state = finishing(
        true,
        true,
        vec![marker],
        Some("1 Marker lines remain in the branch"),
    );
    let finish_screen = screen(&ui_state);
    assert!(finish_screen.contains("src/lib.rs:12"));
    assert!(finish_screen.contains("merge and push are refused"));
    assert!(finish_screen.contains("Refused: 1 Marker lines remain in the branch"));
}

fn asking_for_a_pull_request() -> UiState {
    let mut ui_state = UiState::default();
    ui_state.open_modal(Modal::checkpoint(Checkpoint::OpenPullRequest {
        branch: "arbor/add-longest-word".to_owned(),
        mainline: "main".to_owned(),
        title: "Add longest_word to wordy".to_owned(),
    }));
    ui_state
}

#[test]
fn the_pull_request_is_asked_for_on_its_own_and_only_o_opens_it() {
    let mut ui_state = asking_for_a_pull_request();
    let question_screen = screen(&ui_state);
    assert!(question_screen.contains("Open a pull request for arbor/add-longest-word into main?"));
    assert!(question_screen.contains("Add longest_word to wordy"));

    for key in [
        KeyCode::Enter,
        KeyCode::Char('y'),
        KeyCode::Char('p'),
        KeyCode::Char('a'),
    ] {
        assert_eq!(press(&mut ui_state, key), KeyOutcome::Handled);
    }
    assert_eq!(
        press(&mut ui_state, KeyCode::Char('o')),
        KeyOutcome::Decided(Decision::Approve)
    );
}

#[test]
fn declining_the_pull_request_rejects_it() {
    let mut ui_state = asking_for_a_pull_request();

    assert!(matches!(
        press(&mut ui_state, KeyCode::Char('n')),
        KeyOutcome::Decided(Decision::Reject(_))
    ));
}

#[test]
fn the_push_confirmation_says_a_pull_request_is_asked_about_separately() {
    let mut ui_state = finishing(true, true, Vec::new(), None);
    press(&mut ui_state, KeyCode::Char('p'));

    assert!(screen(&ui_state).contains("asks again before it opens a pull request into main"));
}
