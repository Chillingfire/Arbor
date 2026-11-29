# Arbor architecture

These documents explain how each part of Arbor works, in enough depth to change the code. They are
for contributors. The top-level `README.md` stays short and points here.

Read them in order for a full picture, or jump to the one that matches the area you are working in.
The `docs/adr/` records hold the decisions behind the design; each document below links to the
ADRs it depends on.

## Contents

1. [The three tiers](01-three-tiers.md): Arbor splits every change across three model roles, the
   Planner, the Scaffolder and the Writer. The Planner and Scaffolder are agentic and can call
   tools, while the Writer is a single, non-agentic call that fills one Region using only its
   Context Pack. The design spends expensive-model tokens on reasoning and lets a cheap model write
   the code. This document makes the case for the split and for there being exactly three Tiers.
2. [The Session state machine](02-session-state-machine.md): `arbor-core` holds the domain types
   and the Session state machine and does no I/O. The Session is built only by applying events, and
   each `apply` call returns the `Effect`s the outer crates should carry out. The event log is the
   Session's source of truth, so cost accounting reads off it today and resume and rewind can be
   built on it. This document covers the events, the effects, the phases and the rules the machine
   enforces.
3. [The Autopilot](03-autopilot.md): `arbor-session` holds the `Autopilot`, the one place a Session
   runs end to end. It applies each event, carries out the resulting effect with the real Tiers,
   git and Checks, and repeats until the Session ends. It also owns the checkpoints, the operator
   and the pause at the Budget Cap. This document covers the run loop, the operator, and how a
   Session finishes.
4. [Work Units, Regions and Markers](04-work-units-and-markers.md): a Task is split into Work
   Units, the smallest unit of work, which is one Region in one file with a spec, a Context Pack
   and acceptance criteria. Arbor knows nothing about specific languages, so the Scaffolder
   brackets each Region with Marker comments carrying the Work Unit ID and Arbor splices Writer
   output between them by text matching. This document covers the Marker syntax, the splice, and
   why Regions need room around them.
5. [The Tiers](05-tiers.md): this document covers what each of the three Tiers does. The Planner
   turns a Request into a Plan and only reads. The Scaffolder writes the Skeleton and all the
   tests, submits the Work Units, and reworks failures through Revisions. The Writer makes one call
   per Work Unit and returns either code or a Missing Response.
6. [The agent loop](06-agent-loop.md): the Planner and the Scaffolder both run on one shared loop in
   `arbor-tiers/src/agent.rs`. Each turn is one model call, and the run ends when the model calls a
   submit tool whose arguments Arbor validates. This document covers tools and submission,
   Clarification Mode, and the guardrails that push a run to submit before it wanders.
7. [Tools](07-tools.md): the Planner may only read, and the Scaffolder reads and writes. Every tool
   is confined to the Session worktree, and neither Tier can run arbitrary commands. This document
   lists the tools, explains how Checks run without a shell, and describes the resolver that bounds
   what a model can touch.
8. [The LLM layer](08-llm-layer.md): all model calls go through OpenRouter, from a single API key.
   This document covers the `LlmClient` trait, the model metadata, the request building, prompt
   caching and the error mapping. It also explains how usage and cost are recorded for every call.
9. [Prompts and Conventions](09-prompts-and-conventions.md): this document covers the text each Tier
   sees, which is a per-Tier template plus the project's own guidance documents, called the
   Conventions. It explains the `instructions` and `inputs` blocks, the caching order, and how a
   project overrides a template. It also covers the Conventions loader, its token cap, and the
   token estimator.
10. [Configuration](10-configuration.md): Arbor reads a per-operator user config and the project's
    `arbor.toml`, then merges them. This document covers every setting, the API key resolution, and
    how `arbor init` detects a project type and writes its Checks. It also notes the settings that
    are reserved because the feature is not built.
11. [Git and Sessions](11-git-and-sessions.md): `arbor-git` is the adapter to git and to `gh`. This
    document covers the Session branch and its worktree under `.arbor/sessions`, the commits and
    diffs, and the `RemoteApproval` that gates every push. It also covers how a GitHub issue
    becomes a Request.
12. [Verification and escalation](12-verification-and-escalation.md): Arbor verifies work by running
    the project's Checks and escalates failures up the Tiers. This document covers the Scaffold
    Check, the filtered and full Unit Checks, the Revision limit and the Replan. It also covers the
    checkpoints and the Failure Brief.
13. [Markers and the mainline](13-markers-and-mainline.md): a Marker exists only until its Work Unit
    passes, and it must never reach the mainline or a remote. This document covers the four guards:
    the Marker scan, the `.arbor-markers-allowed` allowlist and its trusted-commit rule, the
    end-of-session check, and the git hooks. It also covers `arbor check-markers` and the
    server-side CI step.
14. [The TUI](14-tui.md): `arbor-tui` draws the screen. This document covers the layout, the Plan
    tree, the detail pane with its Spec, Transcript and Diff tabs, and the modals for each
    checkpoint. It also explains how the view is folded from events and how a Session runs on its
    own thread behind the screen.
15. [CLI and entry points](15-cli-and-entry-points.md): the `arbor` binary is the front door. This
    document lists the subcommands, explains how a run starts from the TUI, a GitHub issue or a
    handover file, and covers `arbor init` and `arbor check-markers`. It also lists the exit codes.
16. [Testing and CI](16-testing-and-ci.md): this document covers how the code is tested, with plain
    unit tests for the pure core, a scripted model fake replaying fixtures for the pipeline, and
    real git and temp directories at the boundaries. It lists the pipeline fixtures and the five
    checks CI runs on three operating systems. It also covers the release workflow.

## The workspace

Arbor is a Cargo workspace. The binary crate `arbor` wires everything together; the other crates
each own one concern. The rule that shapes the whole layout is ADR-0005: `arbor-core` holds the
domain types and the Session state machine and does no I/O at all. The crates around it carry out
the effects it asks for.

What each crate owns:

- `arbor-core`: the domain types (`Request`, `Plan`, `Task`, `WorkUnit`, `Tier`), the `Event` enum,
  the `Effect` enum, and the `Session` state machine. No file, network or process access.
- `arbor-config`: the user config, the project's `arbor.toml`, the API key, project detection and
  the paths they live at.
- `arbor-llm`: the `LlmClient` trait, the OpenRouter client, and a scripted fake for tests.
- `arbor-prompts`: the per-Tier prompt templates and the Conventions loader.
- `arbor-git`: the repository, the mainline, Session branches, worktrees, commits, diffs, the
  Marker scan's git reads, and reading a GitHub issue.
- `arbor-tools`: the agent tools the Planner and Scaffolder call, all confined to the Session
  worktree.
- `arbor-tiers`: the three Tiers, the shared agent loop, the Marker parser, the Scaffold Check and
  the Revision review.
- `arbor-session`: the Autopilot, which applies events to the Session and carries out the effects.
- `arbor-tui`: the terminal UI.
- `arbor` (binary): the CLI, `arbor init`, the git hooks, `arbor check-markers`, and the code that
  runs the TUI and a live Session behind it.
- `xtask`: a `check-core-deps` command that CI runs to keep `arbor-core` free of I/O crates.
