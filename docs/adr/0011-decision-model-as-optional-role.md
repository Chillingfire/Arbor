# The Decision Model is an optional role, not a Tier

Some hand-offs between Tiers depend on reading text that a fixed rule can't read, such as check errors or a Request, yet calling the Planner or Scaffolder just to answer them would cost too much. A Decision Model answers these Decision Points with a typed label and a confidence value. It is a fourth configured role (`models.decision`), any OpenRouter model that supports structured outputs, with no default model: Arbor asks for one on first run, and declining stores `"off"`. It never replaces a Checkpoint and never adds work: a decision can shorten a path, label a choice, or flag a risk at a Checkpoint, and today's limits (3 retries, 2 Revisions, 1 Replan, 1 Missing Response) stay hard ceilings.

`arbor-core` has a single path whether the model is on or off. Every Decision Point emits a `Decide` effect carrying its Fallback Rule and waits for a `DecisionMade` event. With no model, a rule decider answers with the Fallback Rule. With a model, the runner calls it and falls back on low confidence (below 0.7 by default, set per Decision Point), an out-of-set label, a failed call, or input over the 4k-token cap. Failed calls are never retried. Decisions are events, so resume and Rewind replay them without calling the model again.

The first Decision Points are failure sorting, Triage, Context Pack trimming, and risk flags at Checkpoints.

## Considered Options

- **Make it a Tier**: rejected. It doesn't plan or write anything, and the Escalation chain stays Writer → Scaffolder → Planner → operator.
- **Have the existing Tiers emit the labels**: rejected for these Decision Points, because failure sorting and trimming happen between Tier calls, where calling an agentic Tier would cost more than the call it saves.
- **Branch on whether the model is configured**: rejected. Two code paths in the state machine would drift apart. Putting the Fallback Rule behind the same effect keeps one path, tested once.
- **Require Jev (`typesafe/jev-1.13`)**: rejected. As of 2026-11-30 it isn't on OpenRouter's public model list, and the role shouldn't depend on one vendor's early-access program.
