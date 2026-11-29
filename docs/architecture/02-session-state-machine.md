# The Session state machine

`arbor-core` holds the domain types and the Session state machine. It does no I/O. The rule is
ADR-0005: events in, effects out. Everything with a side effect, the model client, git, the tools
and the TUI, lives in another crate.

## Events in, effects out

The Session is built only by applying events. `Session::apply` takes one `Event` and returns the
`Effect`s that should follow it.

```rust
pub fn apply(&mut self, event: &Event) -> Result<Vec<Effect>, ApplyError>
```

`Event` is an enum of everything that can happen in a Session: `SessionStarted`, `PlanSubmitted`,
`PlanApproved`, `WorkUnitsSubmitted`, `WorkUnitPassed`, `WorkUnitFailed`, `WorkUnitCommitted`,
`TaskChecksPassed`, `RevisionSubmitted`, `ReplanSubmitted`, `MarkersChecked`, `UsageRecorded`,
`BudgetCapSet` and the rest. It lives in `arbor-core/src/event.rs`.

`Effect` is an enum of the things the outer crates should do next: `RunPlanner`,
`ShowPlanCheckpoint`, `RunScaffolder`, `RunScaffoldChecks`, `RunWriter`, `CommitWorkUnit`,
`RunTaskChecks`, `RunRevision`, `RunReplan`, `CheckMarkers`, `ShowBudgetCheckpoint`, `EndSession`
and the rest. It lives in `arbor-core/src/session.rs`.

An event that does not fit the current state is an `ApplyError` and leaves the state unchanged. That
is what makes an out-of-order or duplicated event safe.

## The event log is the source of truth

Each Session writes an append-only `events.jsonl`, one JSON event per line, flushed before the event
is shown. This is ADR-0004. Every state change is an event, so several features can be built from
one mechanism:

- Cost accounting: sum the `UsageRecorded` events.
- Resume: replay the log to rebuild the Session, then carry on. A `RunEnded` event records why the
  last run stopped, and a resumed run adds to the same log.
- Rewind: replay up to an earlier Checkpoint. A `Rewound` event records it, and the events after
  that Checkpoint stay in the log as the abandoned transcript.
- The Session browser: every Session's status, phase and cost are derived from its log.

`Session::replay` rebuilds a Session from a list of events, and resume, rewind and the Session
browser all call it. `rewind_points` in `arbor-core/src/rewind.rs` lists the Checkpoints a Session
can be rewound to. `arbor-core/src/log.rs` reads and writes the log. A torn final line, written by a crash before it was flushed, is dropped on read,
because its event was never shown.

The trade is that every new state change must be modelled as an event. Adding a feature usually
means adding an `Event` variant and the transition that consumes it.

## Phases

The Session tracks where it is with a `Phase`. The phases run from `NotStarted` through planning,
scaffolding, writing, committing and the checkpoints, to `Done` or `Stopped`. The full set is in
`arbor-core/src/session.rs`.

Solid arrows are the happy path. Dashed arrows are the failure path, taken when a Work Unit or a
Task Check fails.

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 22, "rankSpacing": 28}, "themeVariables": {"fontSize": "13px"}}}%%
flowchart TD
    started(["SessionStarted"]) --> planning["Planning"]
    planning --> planCheckpoint{"Plan Checkpoint"}
    planCheckpoint -->|rejected| planning
    planCheckpoint -->|approved| scaffolding["Scaffolding<br/>(skeleton, tests, Work Units)"]
    scaffolding --> scaffoldCheckpoint{"Scaffold Checkpoint"}
    scaffoldCheckpoint -->|rejected| scaffolding
    scaffoldCheckpoint -->|approved| commitSkeleton["Commit Skeleton"]
    commitSkeleton --> writing["Write each Work Unit<br/>(splice, check, commit)"]
    writing --> taskChecking["Task Check"]
    taskChecking -->|passed, more Tasks| scaffolding
    taskChecking -->|passed, last Task| checkMarkers["Check Markers"]
    checkMarkers -->|none left| finishCheckpoint{"Finish Checkpoint"}
    checkMarkers -->|Markers remain| markerCheckpoint{"Marker Checkpoint"}
    markerCheckpoint -->|fixed| checkMarkers
    markerCheckpoint -->|approved| finishCheckpoint
    finishCheckpoint -->|keep, merge or push| done(["Done"])

    writing -.->|failed| revising["Revising<br/>(Scaffolder reworks the failed work)"]
    taskChecking -.->|failed| revising
    revising -.->|accepted| writing
    revising -.->|Revisions used up, or a shared change| escalation{"Escalation Checkpoint"}
    escalation -.->|fix a Work Unit by hand| writing
    escalation -.->|fix a Task Check by hand| taskChecking
    escalation -.->|send to the Planner| replanning["Replanning"]
    replanning -.->|submits| replanCheckpoint{"Replan Checkpoint"}
    replanCheckpoint -.->|rejected| replanning
    replanCheckpoint -.->|approved| resetting["ResettingTask"]
    resetting -.->|"scaffold the new Tasks"| scaffolding
```

A few phases are folded into the shapes rather than drawn. `ScaffoldChecking` sits between
`Scaffolding` and the Scaffold Checkpoint, and `Committing`, `CommittingRevision` and
`DiscardingRevision` are the commit and discard steps after a Work Unit or a Revision. `Stopped` is
reachable only from the Budget Checkpoint, which can open in any live phase; it is not a path from
`NotStarted`.

## How a Task moves through the phases

The state machine drives one Task at a time. For each Task it scaffolds, runs the Scaffold Check,
waits at the Scaffold Checkpoint, commits the Skeleton, then writes each Work Unit in turn, commits
it, and finally runs the Task's full Unit Check. When every Task is done it checks the branch for
leftover Markers, then waits at the Finish Checkpoint, where the operator keeps the branch, merges
it into the mainline, or pushes it. After a push the Autopilot asks separately whether to open a
pull request. That second question is not a Phase: the event log records the push and the pull
request's outcome together, in `BranchPushed`, so a Session that dies between the two replays to the
Finish Checkpoint and asks about the push again.

The `write_queue` field is the list of Work Unit IDs the current pass writes. On a fresh Task it is
every Work Unit. After a Revision it is only the rewritten ones, so passing Work Units are not
written twice.

## Rules and limits

- One Replan per Task. The state machine enforces this. At the Escalation Checkpoint a second
  `ReplanRequested` for the same Task is refused with `ApplyError::ReplanUsed`, and the only move
  left is the operator.
- One Missing Response per Work Unit. The state machine does not refuse a second one; it only tracks
  which Work Units have used theirs (`may_send_missing_response`). The Writer rejects a second
  `missing` reply (`ReplyError::MissingResponseUsed`), and that rejection costs a Writer attempt like
  any other bad reply, so the retry counts against the three-attempt limit.

## The budget checkpoint

The Budget Cap is checked on every `apply`. While the Session is live and its total cost has reached
the cap, `apply` refuses every event except `BudgetCapSet`, `SessionStopped` and `UsageRecorded`.
That freezes the Session at the Budget Checkpoint until the operator raises the cap or stops. The
ordering rule matters: the runner records a call's outcome events before that call's
`UsageRecorded`, so the call that reaches the cap still lands its result, and the checkpoint opens
right after it. See [The Autopilot](03-autopilot.md) for how the pause is handled between calls.
