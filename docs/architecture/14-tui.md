# The TUI

`arbor-tui` draws the screen. It shows the Session as the Autopilot runs it, and opens a modal
whenever the Session waits on the operator.

## The layout

The screen has a header, a main area split into the Plan tree and a detail pane, an event log, a
prompt, and a status bar.

```mermaid
flowchart TB
    header["Header: goal, branch, spinner, progress"]
    tree["Plan tree<br/>(Tasks and Work Units)"]
    detail["Detail pane<br/>Spec / Transcript / Diff"]
    log["Event log"]
    prompt["Prompt"]
    status["Status bar: per-Tier cost, phase, models"]
    header --> tree
    tree --- detail
    detail --> log
    log --> prompt
    prompt --> status
```

- Plan tree: the Plan, its Tasks and each Task's Work Units, with a status icon per row. Tasks can
  be collapsed, and the tree follows the Session as it runs.
- Detail pane: the Request, the Plan, a Task, or a Work Unit. A Work Unit has three tabs: Spec (its
  spec, acceptance criteria and Context Pack), Transcript (each Writer reply and its outcome) and
  Diff (the committed code as a unified diff).
- Event log: one line per event, with the Tier and a tone, following new events unless scrolled
  back.
- Prompt: where the operator types the Request.
- Status bar: the cost and token counts per Tier, the total against the Budget Cap, the phase, the
  Clarification Mode and the models.

Keys move focus with Tab, scroll with the arrows, fold Tasks with left and right, and quit with `q`.
`b` opens the Session browser and `m` switches the Clarification Mode.
On the Tree pane, left and right fold and unfold a Task; on the Detail pane, they switch its Spec,
Transcript and Diff tabs (`arbor-tui/src/input.rs`). The key hints for the focused pane sit under
the prompt.

## The view is folded from events

The Session state machine keeps only the current Task's Work Units, so the tree's history is built
separately. `SessionView` applies each event to its own copy of the Session and updates the tree and
the log to match. This is ADR-0004 again: the view is another replay of the event log, so building it
from the same events always gives the same result.

The program running the TUI records each Writer reply as it comes, so the transcript shows attempts
that were not final events. Replaying a log only has the failed attempts, so those are filled in
from the failure record.

## The modals

When the Session waits on the operator, a modal opens. There is one for a checkpoint and one for a
Tier's questions.

- Plan and Replan modals list the Tasks, each kept or dropped, and let the operator reorder them.
- Scaffold and Revision modals show each Work Unit's spec, with assumptions highlighted, so the
  operator can check them before approving.
- The Plan modal also takes `e`, which edits the Plan by hand. See Plan editing below.
- The Escalation modal offers `f` (I fixed it), `h` (hint), `m` (stronger model), `p` (replan), `k`
  (skip), `x` (abort) and `s` (stop). Each is shown only when it applies. A skip or an abort asks for
  Enter or `y` first, and any other key cancels. A hint opens a text box, and Tab picks which Tier
  gets it.
- Marker and Budget modals each offer their own set of choices.
- The Finish Checkpoint modal shows the branch, the mainline and any Markers at the tip. `a` keeps the
  branch, `m` merges, Space switches between a squash and a merge commit, and `p` (only with a remote)
  asks to confirm a push only; any key but Enter or `y` backs out. A refusal is shown above the options.
  After a push succeeds, a second Pull Request modal asks "Open a pull request for the branch into the
  mainline?" with its own keys: `o` opens it and `n` leaves it. Enter and `y` do nothing there, so the
  key that confirmed the push cannot also approve the pull request.
- The Questions modal shows the Tier's questions and takes the operator's answers.

Esc hides a modal so the operator can look around the Session, and `c` brings it back. The confirm
keys differ from the keys that ask, so a stray or doubled key press cannot stop a Session.

## The Clarification Mode switch

`m` outside the prompt switches the Clarification Mode between Ask and Assume, and the status bar
shows the current mode. A running Session uses the new mode from its next Planner or Scaffolder
run, which is also when the switch is recorded as an event, and otherwise the next Session starts
with it. A resumed Session runs in the mode its event log recorded, and the status bar shows it.

## Plan editing

`e` at the Plan Checkpoint edits the Plan as TOML in the operator's own editor, taken from
`$VISUAL`, then `$EDITOR`, then `notepad` on Windows or `vi` elsewhere. The TUI steps aside until the
editor exits. An edit that parses and passes the Plan checks goes back to the Plan Checkpoint, which
shows it again. An edit that changed nothing, or that cannot be used, leaves the modal open, with
the reason noted in the TUI log. The editor opens on the Plan as the modal has it, with any Tasks
already dropped or moved.

## The Session browser

`b` opens the Session browser, a list of every stored Session, newest first. Each row shows the
status, how long ago the last event was, the time until startup pruning removes it, the cost, the
Markers left at the branch tip and the branch. At startup Arbor prunes the Sessions past
`retention_days` and notes how many Sessions can be resumed.

- Up and down, or `k` and `j`, move the selection. `Esc`, `b` or `q` closes the browser.
- Enter inspects the Session: its tree and event log are shown without running it.
- `r` resumes a Session. Resuming redoes its unfinished step from the last commit, so when its
  worktree has uncommitted changes Arbor asks first, and Ctrl+R discards them and resumes. A
  running Session, or one whose log cannot be replayed, can be neither resumed nor rewound. A
  Session that finished, finished with skipped Tasks, was aborted or stopped at the Budget Cap can
  only be rewound.
- `w` lists the Checkpoints a Session can be rewound to. Up and down and Enter pick one, and Ctrl+R
  rewinds the worktree to it and resumes. The work done since is discarded, and the event log keeps
  its transcript.
- `d` deletes a Session and its branch after a Ctrl+D confirmation. A running Session cannot be
  deleted.

## The Session behind the screen

A Session runs on its own thread with the Autopilot, and streams updates to the screen over a
channel. The `ScreenOperator` sends each checkpoint and question to the screen and waits for the
reply, so the Session pauses in the right place rather than guessing.

Cancelling a Session drops the run future, which kills a running Check through `kill_on_drop`. If
the cancelled step had written files that no event records yet, such as a Writer's code still in its
Check, Arbor puts the worktree back to its last commit, so the kept worktree matches the event log.

## Leaving

When the operator quits with a Session unfinished, or a Session that ended without finishing,
Arbor warns about the Markers left in the branch and how many Regions still hold Placeholders. The
warning is shown once the terminal is back to normal, so it is not lost with the screen. A finished
Session with no Markers left needs no warning.
