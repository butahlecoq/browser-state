# Creed

This is the primary rule of `browser-state`. Code, tests, benchmarks, and
issues are judged against it.

## One general solution for any site

We build one browser-state tool that works on any site. It must not contain site
names, selectors, routes, dates, hotel fields, or task branches. A rule that
only works for one page is a bug in the general model, not a feature.

Task-specific knowledge belongs in an external harness or benchmark. The product
in `crates/` never imports it.

## Better through state, not through more tools

We should be at least slightly better than other browser-agent solutions because
of algorithmic, deliberate work with state:

- canonical state with epochs, coverage, freshness, and explicit unknown;
- stable opaque refs and `state_id` / `observation_id`;
- bounded, goal-independent observations;
- material validation before dispatch;
- dispatch status and effect status as separate axes;
- no blind retry after a side effect;
- live geometry for actions, not captured guesses.

More tools alone are not an advantage. A new tool must earn its place by making
the state model more useful, safer, or cheaper.

## The layers are not the same

World → browser state → observation → decision context. A correct state can be
rendered badly; a good context cannot invent evidence the state never captured.
Unknown is not false, zero, empty, or fresh. Reads never observe or mutate the
browser.

## The bridge is harness-agnostic

The product has no agent, prompt, planner, or model call. It exposes state and
validated actions to any harness: OpenCode, Claude Code, a custom agent, a test
runner, or a human.

## Fix the primitive, not the task

When a task fails, find the general capability that is missing. Do not add a
site rule, a task-shaped gate, or a special prompt to make the run pass.

Every capability must be testable on at least two unrelated tasks. Benchmarks
are probes; they never define the contract.

## Design for fallible agents

Reduce how much the agent must remember, infer and repair. Treat familiar
tool names as hypotheses about user expectations, not evidence that a
model understands the contract. Measure first choices, recovery and task
completion across models; keep failed attempts and report variation.

## Evidence over claims

Success, wall time, tokens, and safety are measured. A single run is an
anecdote. Keep raw results, name the commit, and say what is not proven.

## Safety is part of the product

No payment, card entry, or real personal data in benchmarks. Stop at the
payment page. A login, 2FA, or payment handoff is explicit, never simulated.
