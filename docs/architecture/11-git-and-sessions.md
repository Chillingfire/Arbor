# Git and Sessions

`arbor-git` is the adapter to git and to `gh`, the GitHub CLI. Every operation runs the `git` or
`gh` executable directly with an argument list, never through a shell, so the operator's own
identity and configuration apply.

## The mainline and the Session branch

A Session works on its own branch, named `arbor/<slug>` from the first words of the Request, for
example `arbor/add-oauth-login`. The branch is created from the mainline, which is `origin/<default>`
by default, or the branch set in `arbor.toml`, or the local `main` or `master` when there is no
remote. The branch tracks nothing, so it cannot be pushed onto the mainline by accident.

`Repo::mainline` resolves the name and refuses a mainline that does not exist. When there is no
remote, the `Mainline` type records that, and the operator is told the local branch is used.

## The worktree

Each Session gets a dedicated worktree under `.arbor/sessions/<id>/worktree`, checked out on its
branch. Sessions live inside the project so they are easy to find, and `.arbor/sessions` is added to
the shared `info/exclude` so the worktrees do not show up as untracked files.

The worktree is where the whole Session runs. The operator's own checkout is left alone, and
uncommitted changes in it are left out of the Session unless the operator chose to bring them in.

`Worktree::reset_to` puts the branch back to a recorded commit and discards uncommitted changes and
untracked files, keeping ignored files such as build output. Replan and Resume use it, and a
Rewind uses it to put the worktree back at a Checkpoint's commit.

## Commits

Every accepted state is committed, so `HEAD` is always the state a rejected Revision is discarded
back to. The Skeleton, each passing Work Unit, each accepted Revision, and each operator fix are
commits. A commit uses the operator's git identity and a one-sentence subject. It never mentions
Arbor, Work Unit IDs or models. This is ADR-0009. Which model wrote which code is recorded only in
the Session event log.

`Worktree::commit` stages every change including new and deleted files, and returns `None` without
committing when nothing changed. Commit messages are passed with `--cleanup=whitespace`, so a
description line that starts with `#` is kept.

## Diffs

`Worktree::diff_from` and `committed_diff_from` produce unified diffs. Every option the operator's
diff config could change is pinned, so the same text comes out on every machine. The Task diff, from
the parent of the Task's first commit to the worktree, is what a Revision and a Replan see. The
end-of-session Marker check reads the committed diff from the branch's fork point.

## Remote approval

Arbor never pushes or performs any other remote-writing action without the operator's approval at
that moment, every time. This is ADR-0006. The mechanism is the `RemoteApproval` type: it has a
private field, so it can only be built by `RemoteApproval::granted_by_operator`, and every function
that writes to a remote takes one by value, so it is used up by that one action. A push cannot
happen without one, and one approval cannot cover two pushes. The type's own tests are
`compile_fail` examples that prove this.

Read-only remote calls need no approval, such as `git fetch`, reading a GitHub issue, and the model
calls to OpenRouter.

## Reading a GitHub issue

`arbor --issue <n>` reads an issue as a Request through `gh issue view`. The read runs with
`GH_PROMPT_DISABLED` and `NO_COLOR` set, so `gh` never stops to ask the terminal anything under the
TUI. The issue's title, body and comments become the Request text.

Failures are classified into one error per case: `gh` not installed, not authenticated, no GitHub
remote, issue not found, or some other failure. When `gh` is missing, the error says how to install
it and how to start without GitHub, by writing the Request to a file and using `--handover-file`.
The classification is tested with a fake `gh`, so no network is needed.

## Ending a Session

When every Task is done and the Marker check is settled, the Session waits at the Finish Checkpoint.
It is a Checkpoint of the state machine, so a resumed Session shows it again and Rewind can return
to it. The operator chooses:

- **Keep** (the default, and what an unattended run does): the branch and worktree stay as they are.
- **Merge**: the branch goes into the local mainline branch, created from the start point if it is
  missing. Arbor never fetches or fast-forwards first. If the mainline is checked out and clean, the
  merge happens there; if it has uncommitted changes the merge is refused and they are left alone;
  if it is not checked out, a spare sibling worktree does the merge and is removed afterwards. A
  squash merge lands one commit; otherwise a merge commit keeps the branch's history. Either way the
  message is Arbor's own, with the Plan's goal as subject and the Task titles as description, and
  the operator's hooks run.
- **Push**: the branch, or one squashed commit made on the fork point, is pushed to a same-named
  branch on `origin`. The local branch keeps its history. Once the push has succeeded, a second
  question asks whether to open a pull request into the mainline with `gh pr create`, aimed at the
  GitHub repository `origin` points to (`--repo`) so a fork checkout never opens it against
  `upstream`, and closing the
  issue when the Request came from one. If `gh` is missing the question is skipped, and if `gh`
  fails after the push, or the operator declines, the Session still ends and says to open the pull
  request by hand.

A refused merge or push is shown in the modal with its reason and the operator chooses again. The push
and the pull request are approved separately, each with its own confirmation at the moment it
happens, and each uses up its own `RemoteApproval`. An approval is never remembered, logged or
replayed. The log records the push and the pull request's outcome in one `BranchPushed` event, written
after the second question, so a crash between them replays to the Finish Checkpoint, which asks about
the push again and never opens a pull request unasked (ADR-0006).

## What the operator keeps

The mainline and the operator's checkout are untouched unless the operator merges at the Finish
Checkpoint. The Session branch is kept even when a
run stops early, so the work can be resumed, rewound or inspected in the Session browser. Pruning
an old Session removes its worktree and keeps the branch. Only the operator's Delete removes a
branch, and only a branch under `arbor/`. When a Session ends without finishing,
Arbor warns about the Markers left in the branch; see [Markers and the mainline](13-markers-and-mainline.md).
