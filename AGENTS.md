# Working on browser-state

Help a fallible agent finish real tasks on unfamiliar sites. Look for work
the agent shouldn't have to do. [CREED.md](CREED.md) sets the direction:
one general solution, with task knowledge confined to the evaluation harness.

## Explore freely

Start from the user's goal. Choose the next move yourself. Challenge the
current architecture, including state-first assumptions, when a simpler
alternative might explain the evidence. Say where you disagree and why.

Read a trace, sketch an alternative, build a disposable prototype, or try
deleting a layer locally. Follow a surprising result. You can do all of
this without a ticket, plan entry, report, or PR. Keep scratch work out
of the tracked tree and respect the user's changes.

Pick the cheapest observation that could change the decision. A single
counterexample can settle a universal claim. A performance claim needs a
baseline and repeated measurements. Use Lean when a proof settles a real
design choice. If an idea fails, keep the evidence and drop the machinery.
If it works, follow it through to the user's goal. A report is enough
when the question was the deliverable.

## Protect the user

- Keep engine knowledge separate from delivered observations. Reads use
  stored state. Unknown and incomplete evidence stay explicit.
- Validate the actual target and material context across document and
  connection changes. A lookalike doesn't inherit permission. Dispatch,
  observed effect and task completion are separate. Never retry an
  uncertain side effect blindly.
- Keep private traces, credentials, stand details and handoffs outside
  the public repository. Keep oracles out of the agent's context.
  Preserve failed attempts. Report what you observed and what remains open.

## When an idea earns a place in the repo

Check the [spec](docs/spec-v0.1.ru.md) for contracts and the
[architecture](docs/architecture.md) for boundaries. The spec governs
shipped behavior. Make changes to it explicit. Favor a small interface
and test the failure that motivated the change.

Use [CONTRIBUTING.md](CONTRIBUTING.md) for tracking, verification and
delivery. Group related experiments under one outcome. Update the
[plan](docs/plan.md) when the roadmap or issue map changes.
